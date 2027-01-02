#!/usr/bin/env python3
import os
import shutil
import subprocess
import tempfile
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
BASE_ISO = Path(os.environ.get("NEPOS_BASE_ISO", "build/nepos.iso"))
QEMU = os.environ.get("QEMU", "qemu-system-x86_64")
OVMF_CODE = Path(os.environ.get("OVMF_CODE", "/usr/share/OVMF/OVMF_CODE_4M.fd"))
OVMF_VARS = Path(os.environ.get("OVMF_VARS", "/usr/share/OVMF/OVMF_VARS_4M.fd"))
QEMU_TIMEOUT = int(os.environ.get("QEMU_TIMEOUT", "90"))


def run(command: list[str], *, timeout: int = 120) -> None:
    subprocess.run(command, cwd=ROOT, check=True, timeout=timeout)


def build_iso(iso: Path, kernel: Path, initramfs: Path) -> None:
    run(
        [
            "xorriso",
            "-return_with",
            "SORRY",
            "0",
            "-indev",
            str(BASE_ISO),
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


def run_phase(iso: Path, disk: Path, temp: Path, firmware: str, mode: str) -> None:
    serial_log = temp / f"serial-{firmware}-{mode}.log"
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
        "-drive",
        f"if=none,id=nvmedisk,file={disk},format=raw",
        "-device",
        "nvme,drive=nvmedisk,serial=nepos-phase26",
        "-device",
        "isa-debug-exit",
    ]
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

    process = subprocess.Popen(command, cwd=ROOT)
    deadline = time.monotonic() + QEMU_TIMEOUT
    mode_label = "NvmeWrite" if mode == "nvme-write" else "NvmeVerify"
    marker = f"NVMe test: {mode_label} phase passed"
    failure_marker = f"NVMe test: {mode_label} phase failed"
    try:
        while process.poll() is None and time.monotonic() < deadline:
            if serial_log.exists():
                output = serial_log.read_text(encoding="utf-8", errors="replace")
                if marker in output or failure_marker in output:
                    break
            time.sleep(0.1)
        try:
            exit_code = process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.terminate()
            exit_code = process.wait(timeout=5)
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=5)

    output = serial_log.read_text(encoding="utf-8", errors="replace")
    if marker not in output or exit_code not in (0, 33, -15):
        print(output)
        raise SystemExit(
            f"NVMe {firmware} {mode} failed with QEMU exit {exit_code}"
        )
    for line in output.splitlines():
        if "NVMe controller initialized:" in line or "NVMe namespace initialized:" in line:
            print(line)
        elif "NVMe test:" in line:
            print(line)
    print(f"NVMe {firmware} {mode}: passed")


def main() -> None:
    if not BASE_ISO.is_file():
        raise SystemExit("Set NEPOS_BASE_ISO to an existing NepOS Limine ISO.")
    if not shutil.which(QEMU) or not shutil.which("xorriso"):
        raise SystemExit("QEMU and xorriso are required.")
    if not OVMF_CODE.is_file() or not OVMF_VARS.is_file():
        raise SystemExit("OVMF_CODE and OVMF_VARS firmware images are required.")

    run(["make", "build"])
    kernel = ROOT / "target/x86_64-unknown-none/release/nepos-kernel"
    with tempfile.TemporaryDirectory(prefix="nepos-nvme-test-") as temp_name:
        temp = Path(temp_name)
        source = temp / "initramfs"
        shutil.copytree(ROOT / "initramfs", source)
        config = source / "etc/nepos/storage-test.conf"
        disk = temp / "nvme-disposable.raw"
        with disk.open("wb") as image:
            image.truncate(64 * 1024 * 1024)

        for firmware, mode in (
            ("bios", "nvme-write"),
            ("bios", "nvme-verify"),
            ("uefi", "nvme-write"),
            ("uefi", "nvme-verify"),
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
            build_iso(iso, kernel, initramfs)
            run_phase(iso, disk, temp, firmware, mode)


if __name__ == "__main__":
    main()
