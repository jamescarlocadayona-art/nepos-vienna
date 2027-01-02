#!/usr/bin/env python3
import json
import os
import shutil
import socket
import subprocess
import tempfile
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
LIMINE_DIR = os.environ.get("LIMINE_DIR")
BASE_ISO = os.environ.get("NEPOS_BASE_ISO")
QEMU = os.environ.get("QEMU", "qemu-system-x86_64")
OVMF_CODE = Path(os.environ.get("OVMF_CODE", "/usr/share/OVMF/OVMF_CODE_4M.fd"))
OVMF_VARS = Path(os.environ.get("OVMF_VARS", "/usr/share/OVMF/OVMF_VARS_4M.fd"))
QEMU_TIMEOUT = int(os.environ.get("QEMU_TIMEOUT", "90"))
TRACE_EVENTS = (
    "usb_xhci_doorbell_write",
    "usb_xhci_fetch_trb",
    "usb_xhci_ep_kick",
    "usb_xhci_ep_state",
    "usb_xhci_xfer_start",
    "usb_xhci_xfer_success",
    "usb_xhci_xfer_error",
    "usb_packet_state_change",
)


def run(command: list[str], *, timeout: int = 120) -> None:
    subprocess.run(command, cwd=ROOT, check=True, timeout=timeout)


def create_system_disk(path: Path) -> None:
    sector_size = 512
    disk_sectors = 131072
    partition_start = 2048
    partition_sectors = disk_sectors - partition_start
    reserved_sectors = 32
    fat_count = 2
    fat_sectors = 1
    while True:
        clusters = partition_sectors - reserved_sectors - fat_count * fat_sectors
        required_fat_sectors = ((clusters + 2) * 4 + sector_size - 1) // sector_size
        if required_fat_sectors == fat_sectors:
            break
        fat_sectors = required_fat_sectors
    data_clusters = (
        partition_sectors - reserved_sectors - fat_count * fat_sectors
    )
    with path.open("wb") as image:
        image.truncate(disk_sectors * sector_size)
        mbr = bytearray(sector_size)
        entry = 446
        mbr[entry] = 0
        mbr[entry + 4] = 0x0C
        mbr[entry + 8 : entry + 12] = partition_start.to_bytes(4, "little")
        mbr[entry + 12 : entry + 16] = partition_sectors.to_bytes(4, "little")
        mbr[510:512] = b"\x55\xaa"
        image.seek(0)
        image.write(mbr)

        boot = bytearray(sector_size)
        boot[0:3] = b"\xeb\x58\x90"
        boot[3:11] = b"MSWIN4.1"
        boot[11:13] = sector_size.to_bytes(2, "little")
        boot[13] = 1
        boot[14:16] = reserved_sectors.to_bytes(2, "little")
        boot[16] = fat_count
        boot[21] = 0xF8
        boot[24:26] = (63).to_bytes(2, "little")
        boot[26:28] = (255).to_bytes(2, "little")
        boot[28:32] = partition_start.to_bytes(4, "little")
        boot[32:36] = partition_sectors.to_bytes(4, "little")
        boot[36:40] = fat_sectors.to_bytes(4, "little")
        boot[44:48] = (2).to_bytes(4, "little")
        boot[48:50] = (1).to_bytes(2, "little")
        boot[50:52] = (6).to_bytes(2, "little")
        boot[64] = 0x80
        boot[66] = 0x29
        boot[67:71] = (0x4E45504F).to_bytes(4, "little")
        boot[71:82] = b"NEPOS SYS  "
        boot[82:90] = b"FAT32   "
        boot[510:512] = b"\x55\xaa"
        partition_byte = partition_start * sector_size
        image.seek(partition_byte)
        image.write(boot)
        image.seek(partition_byte + sector_size)
        fsinfo = bytearray(sector_size)
        fsinfo[0:4] = b"\x52\x52\x61\x41"
        fsinfo[484:488] = b"\x72\x72\x41\x61"
        fsinfo[488:492] = (data_clusters - 1).to_bytes(4, "little")
        fsinfo[492:496] = (3).to_bytes(4, "little")
        fsinfo[510:512] = b"\x55\xaa"
        image.write(fsinfo)
        image.seek(partition_byte + 6 * sector_size)
        image.write(boot)
        image.seek(partition_byte + 7 * sector_size)
        image.write(fsinfo)
        fat = bytearray(sector_size * fat_sectors)
        fat[0:4] = (0x0FFFFFF8).to_bytes(4, "little")
        fat[4:8] = (0xFFFFFFFF).to_bytes(4, "little")
        fat[8:12] = (0x0FFFFFFF).to_bytes(4, "little")
        image.seek(partition_byte + reserved_sectors * sector_size)
        image.write(fat)
        image.write(fat)


def qmp_execute(socket_path: Path, command: str, arguments: dict | None = None) -> None:
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.settimeout(10)
        client.connect(str(socket_path))
        with client.makefile("rwb") as stream:
            greeting = json.loads(stream.readline())
            if "QMP" not in greeting:
                raise RuntimeError("QEMU did not send a QMP greeting")

            def execute(name: str, args: dict | None = None) -> dict:
                request = {"execute": name}
                if args is not None:
                    request["arguments"] = args
                stream.write(json.dumps(request).encode("ascii") + b"\r\n")
                stream.flush()
                while line := stream.readline():
                    response = json.loads(line)
                    if "error" in response:
                        raise RuntimeError(f"QMP {name} failed: {response['error']}")
                    if "return" in response:
                        return response["return"]
                raise RuntimeError(f"QMP connection closed during {name}")

            execute("qmp_capabilities")
            execute(command, arguments)


def build_iso(
    iso: Path,
    iso_root: Path,
    kernel: Path,
    initramfs: Path,
    limine: Path | None,
) -> None:
    if limine:
        shutil.copy2(initramfs, iso_root / "boot/nepos-initramfs.cpio")
        run(
            [
                "xorriso",
                "-as",
                "mkisofs",
                "-R",
                "-r",
                "-J",
                "-b",
                "limine-bios-cd.bin",
                "-no-emul-boot",
                "-boot-load-size",
                "4",
                "-boot-info-table",
                "--efi-boot",
                "limine-uefi-cd.bin",
                "-efi-boot-part",
                "--efi-boot-image",
                "--protective-msdos-label",
                str(iso_root),
                "-o",
                str(iso),
            ]
        )
        run([str(limine / "limine"), "bios-install", str(iso)])
    else:
        run(
            [
                "xorriso",
                "-return_with",
                "SORRY",
                "0",
                "-indev",
                BASE_ISO,
                "-outdev",
                str(iso),
                "-map",
                str(kernel),
                "/boot/nepos.elf",
                "-map",
                str(initramfs),
                "/boot/nepos-initramfs.cpio",
                "-boot_image",
                "any",
                "replay",
                "-commit",
                "-end",
            ]
        )


def run_phase(
    iso: Path,
    disk: Path,
    temp: Path,
    firmware: str,
    mode: str,
) -> None:
    serial_log = temp / f"serial-{firmware}-{mode}.log"
    trace_log = temp / f"trace-{firmware}-{mode}.log"
    qmp_socket = temp / f"qmp-{firmware}-{mode}.sock"
    command = [
        QEMU,
        "-machine",
        "q35",
        "-m",
        "256M",
        "-cdrom",
        str(iso),
        "-boot",
        "d",
        "-display",
        "none",
        "-serial",
        f"file:{serial_log}",
        "-monitor",
        "none",
        "-no-reboot",
        "-device",
        "qemu-xhci,id=xhci",
        "-drive",
        f"if=none,id=usbdrive,file={disk},format=raw",
        "-device",
        "usb-storage,id=usb-storage,bus=xhci.0,drive=usbdrive,removable=on",
        "-device",
        "isa-debug-exit",
    ]
    if mode == "disconnect":
        command.extend(["-qmp", f"unix:{qmp_socket},server=on,wait=off"])
    if firmware == "uefi":
        vars_copy = temp / f"OVMF_VARS-{mode}.fd"
        shutil.copy2(OVMF_VARS, vars_copy)
        command.extend(
            [
                "-drive",
                f"if=pflash,format=raw,readonly=on,file={OVMF_CODE}",
                "-drive",
                f"if=pflash,format=raw,file={vars_copy}",
            ]
        )
    if os.environ.get("QEMU_TRACE"):
        event_list = temp / f"trace-events-{firmware}-{mode}.txt"
        event_list.write_text("\n".join(TRACE_EVENTS) + "\n", encoding="ascii")
        command.extend(["-trace", f"events={event_list}", "-D", str(trace_log)])

    process = subprocess.Popen(command, cwd=ROOT)
    deadline = time.monotonic() + QEMU_TIMEOUT
    marker = (
        f"Phase 7 test: {mode} passed"
        if mode.startswith("state-")
        else f"Root VFS test: {mode.removeprefix('vfs-')} passed"
        if mode.startswith("vfs-")
        else f"USB test: {mode.title()} phase passed"
    )
    marker_seen = False
    disconnect_requested = False
    try:
        while process.poll() is None and time.monotonic() < deadline:
            output = (
                serial_log.read_text(encoding="utf-8", errors="replace")
                if serial_log.exists()
                else ""
            )
            if (
                mode == "disconnect"
                and not disconnect_requested
                and "USB test: awaiting QEMU device disconnect" in output
            ):
                qmp_execute(
                    qmp_socket,
                    "device_del",
                    {"id": "usb-storage"},
                )
                disconnect_requested = True
            if marker in output:
                marker_seen = True
                process.terminate()
                break
            time.sleep(0.1)
        try:
            result_code = process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.terminate()
            result_code = process.wait(timeout=5)
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=5)

    output = serial_log.read_text(encoding="utf-8", errors="replace")
    if (
        not marker_seen
        or result_code not in (0, 33, -15)
        or marker not in output
    ):
        print(output)
        if trace_log.is_file():
            print(trace_log.read_text(encoding="utf-8", errors="replace")[-12000:])
        raise SystemExit(
            f"USB {firmware} {mode} phase failed: QEMU exit {result_code}"
        )
    for line in output.splitlines():
        if (
            "USB Mass Storage initialized:" in line
            or "USB test:" in line
            or "Root VFS test:" in line
            or "Phase 7 test:" in line
        ):
            print(line)
    print(f"USB {firmware} {mode}: passed")


def run_desktop_smoke(iso: Path, disk: Path, temp: Path, firmware: str) -> None:
    serial_log = temp / f"serial-{firmware}-desktop.log"
    command = [
        QEMU,
        "-machine",
        "q35",
        "-m",
        "256M",
        "-cdrom",
        str(iso),
        "-boot",
        "d",
        "-display",
        "none",
        "-serial",
        f"file:{serial_log}",
        "-monitor",
        "none",
        "-no-reboot",
        "-device",
        "qemu-xhci,id=xhci",
        "-drive",
        f"if=none,id=usbdrive,file={disk},format=raw",
        "-device",
        "usb-storage,bus=xhci.0,drive=usbdrive,removable=on",
    ]
    if firmware == "uefi":
        vars_copy = temp / "OVMF_VARS-desktop.fd"
        shutil.copy2(OVMF_VARS, vars_copy)
        command.extend(
            [
                "-drive",
                f"if=pflash,format=raw,readonly=on,file={OVMF_CODE}",
                "-drive",
                f"if=pflash,format=raw,file={vars_copy}",
            ]
        )

    process = subprocess.Popen(command, cwd=ROOT)
    deadline = time.monotonic() + QEMU_TIMEOUT
    markers = (
        "USB Mass Storage initialized:",
        "storage: persistent FAT32 root mounted at / before service startup",
        "desktop: NepOS Vienna Aero started",
    )
    markers_seen: set[str] = set()
    try:
        while process.poll() is None and time.monotonic() < deadline:
            output = (
                serial_log.read_text(encoding="utf-8", errors="replace")
                if serial_log.exists()
                else ""
            )
            markers_seen.update(marker for marker in markers if marker in output)
            if len(markers_seen) == len(markers):
                process.terminate()
                break
            time.sleep(0.1)
        try:
            result_code = process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.terminate()
            result_code = process.wait(timeout=5)
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=5)

    output = serial_log.read_text(encoding="utf-8", errors="replace")
    if len(markers_seen) != len(markers) or result_code not in (0, -15):
        print(output)
        raise SystemExit(f"USB {firmware} desktop smoke test failed")
    for line in output.splitlines():
        if any(marker in line for marker in markers):
            print(line)
    print(f"USB {firmware} desktop startup: passed")


def main() -> None:
    if not LIMINE_DIR and not BASE_ISO:
        raise SystemExit("Set LIMINE_DIR to an installed Limine binary directory.")
    limine = Path(LIMINE_DIR) if LIMINE_DIR else None
    if limine:
        required = [
            limine / "limine",
            limine / "limine-bios.sys",
            limine / "limine-bios-cd.bin",
            limine / "limine-uefi-cd.bin",
        ]
        if not all(path.is_file() for path in required):
            raise SystemExit(f"LIMINE_DIR is missing required files: {limine}")
    elif not Path(BASE_ISO).is_file():
        raise SystemExit(f"NEPOS_BASE_ISO does not exist: {BASE_ISO}")
    if not shutil.which(QEMU):
        raise SystemExit(f"QEMU executable not found: {QEMU}")
    if not OVMF_CODE.is_file() or not OVMF_VARS.is_file():
        raise SystemExit("OVMF_CODE and OVMF_VARS firmware images are required.")

    run(["make", "build"])
    with tempfile.TemporaryDirectory(prefix="nepos-usb-test-") as temp_name:
        temp = Path(temp_name)
        source = temp / "initramfs"
        shutil.copytree(ROOT / "initramfs", source)
        config = source / "etc/nepos/storage-test.conf"
        disk = temp / "usb-mass-storage.img"
        create_system_disk(disk)

        iso_root = temp / "iso"
        kernel = ROOT / "target/x86_64-unknown-none/release/nepos-kernel"
        if limine:
            (iso_root / "boot").mkdir(parents=True)
            shutil.copy2(kernel, iso_root / "boot/nepos.elf")
            shutil.copy2(ROOT / "limine.conf", iso_root / "limine.conf")
            for name in (
                "limine-bios.sys",
                "limine-bios-cd.bin",
                "limine-uefi-cd.bin",
            ):
                shutil.copy2(limine / name, iso_root / name)

        smoke_initramfs = temp / "initramfs-smoke.cpio"
        run(
            [
                "python3",
                "tools/mkinitramfs.py",
                "--source",
                str(source),
                "--output",
                str(smoke_initramfs),
            ]
        )
        smoke_iso = temp / "nepos-smoke.iso"
        build_iso(smoke_iso, iso_root, kernel, smoke_initramfs, limine)
        for firmware in ("bios", "uefi"):
            run_desktop_smoke(smoke_iso, disk, temp, firmware)

        for firmware in ("bios", "uefi"):
            for mode in ("write", "verify"):
                config.write_text(f"mode={mode}\n", encoding="ascii")
                initramfs = temp / f"initramfs-{firmware}-{mode}.cpio"
                run(
                    [
                        "python3",
                        "tools/mkinitramfs.py",
                        "--source",
                        str(source),
                        "--output",
                        str(initramfs),
                    ]
                )
                iso = temp / f"nepos-{firmware}-{mode}.iso"
                build_iso(iso, iso_root, kernel, initramfs, limine)
                run_phase(iso, disk, temp, firmware, mode)

        for firmware, mode in (
            ("bios", "state-write"),
            ("bios", "state-verify"),
            ("uefi", "state-verify"),
            ("bios", "vfs-write"),
            ("bios", "vfs-verify"),
            ("uefi", "vfs-verify"),
        ):
            config.write_text(f"mode={mode}\n", encoding="ascii")
            initramfs = temp / f"initramfs-{firmware}-{mode}.cpio"
            run(
                [
                    "python3",
                    "tools/mkinitramfs.py",
                    "--source",
                    str(source),
                    "--output",
                    str(initramfs),
                ]
            )
            iso = temp / f"nepos-{firmware}-{mode}.iso"
            build_iso(iso, iso_root, kernel, initramfs, limine)
            run_phase(iso, disk, temp, firmware, mode)

        mode = "disconnect"
        config.write_text("mode=disconnect\n", encoding="ascii")
        initramfs = temp / "initramfs-bios-disconnect.cpio"
        run(
            [
                "python3",
                "tools/mkinitramfs.py",
                "--source",
                str(source),
                "--output",
                str(initramfs),
            ]
        )
        iso = temp / "nepos-bios-disconnect.iso"
        build_iso(iso, iso_root, kernel, initramfs, limine)
        run_phase(iso, disk, temp, "bios", mode)


if __name__ == "__main__":
    main()
