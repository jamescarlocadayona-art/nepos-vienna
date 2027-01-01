#!/usr/bin/env python3
import os
import shutil
import subprocess
import tempfile
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
LIMINE_DIR = os.environ.get("LIMINE_DIR")
QEMU = os.environ.get("QEMU", "qemu-system-x86_64")


def run(command: list[str], *, timeout: int = 120) -> None:
    subprocess.run(command, cwd=ROOT, check=True, timeout=timeout)


def main() -> None:
    if not LIMINE_DIR:
        raise SystemExit("Set LIMINE_DIR to an installed Limine binary directory.")
    limine = Path(LIMINE_DIR)
    required = [
        limine / "limine",
        limine / "limine-bios.sys",
        limine / "limine-bios-cd.bin",
        limine / "limine-uefi-cd.bin",
    ]
    if not all(path.is_file() for path in required):
        raise SystemExit(f"LIMINE_DIR is missing required files: {limine}")
    if not shutil.which(QEMU):
        raise SystemExit(f"QEMU executable not found: {QEMU}")

    run(["make", "build"])
    with tempfile.TemporaryDirectory(prefix="nepos-virtio-test-") as temp_name:
        temp = Path(temp_name)
        source = temp / "initramfs"
        shutil.copytree(ROOT / "initramfs", source)
        config = source / "etc/nepos/storage-test.conf"
        disk = temp / "virtio-fat32.img"
        subprocess.run(
            ["python3", str(ROOT / "tools/mk-virtio-test-disk.py"), str(disk)],
            cwd=ROOT,
            check=True,
        )

        iso_root = temp / "iso"
        (iso_root / "boot").mkdir(parents=True)
        shutil.copy2(
            ROOT / "target/x86_64-unknown-none/release/nepos-kernel",
            iso_root / "boot/nepos.elf",
        )
        shutil.copy2(ROOT / "limine.conf", iso_root / "limine.conf")
        for name in ("limine-bios.sys", "limine-bios-cd.bin", "limine-uefi-cd.bin"):
            shutil.copy2(limine / name, iso_root / name)
        iso = temp / "nepos-virtio-test.iso"

        for mode in ("write", "verify"):
            config.write_text(f"mode={mode}\n", encoding="ascii")
            initramfs = temp / f"initramfs-{mode}.cpio"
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
            serial_log = temp / f"serial-{mode}.log"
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
                "-no-reboot",
                "-drive",
                f"if=none,id=vdisk,file={disk},format=raw",
                "-device",
                "virtio-blk-pci,drive=vdisk,disable-legacy=on",
                "-device",
                "isa-debug-exit",
            ]
            process = subprocess.Popen(command, cwd=ROOT)
            deadline = time.monotonic() + 45
            try:
                while process.poll() is None and time.monotonic() < deadline:
                    output = (
                        serial_log.read_text(encoding="utf-8", errors="replace")
                        if serial_log.exists()
                        else ""
                    )
                    if f"VirtIO test: {mode.title()} phase passed" in output:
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
                time.monotonic() >= deadline
                or result_code not in (0, 33, -15)
                or f"VirtIO test: {mode.title()} phase passed" not in output
            ):
                print(output)
                raise SystemExit(
                    f"VirtIO {mode} boot failed: QEMU exit {result_code}"
                )
            for line in output.splitlines():
                if (
                    "VirtIO Block initialized:" in line
                    or "VirtIO test:" in line
                    or "storage:" in line
                ):
                    print(line)
            print(f"VirtIO {mode} and complete-QEMU-restart persistence check passed")


if __name__ == "__main__":
    main()
