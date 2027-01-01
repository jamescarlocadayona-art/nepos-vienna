#!/usr/bin/env python3
import argparse
from pathlib import Path


SECTOR_SIZE = 512
DISK_SECTORS = 10_240
PARTITION_START = 2_048
PARTITION_SECTORS = 8_192
FAT_SECTORS = 64


def build_image(path: Path) -> None:
    image = bytearray(DISK_SECTORS * SECTOR_SIZE)
    mbr = memoryview(image)[:SECTOR_SIZE]
    entry = 446
    mbr[entry + 4] = 0x0C
    mbr[entry + 8 : entry + 12] = PARTITION_START.to_bytes(4, "little")
    mbr[entry + 12 : entry + 16] = PARTITION_SECTORS.to_bytes(4, "little")
    mbr[510:512] = b"\x55\xaa"

    volume_start = PARTITION_START * SECTOR_SIZE
    boot = memoryview(image)[volume_start : volume_start + SECTOR_SIZE]
    boot[0:3] = b"\xeb\x58\x90"
    boot[3:11] = b"NEPOS   "
    boot[11:13] = SECTOR_SIZE.to_bytes(2, "little")
    boot[13] = 1
    boot[14:16] = (1).to_bytes(2, "little")
    boot[16] = 2
    boot[21] = 0xF8
    boot[24:26] = (63).to_bytes(2, "little")
    boot[26:28] = (255).to_bytes(2, "little")
    boot[28:32] = PARTITION_START.to_bytes(4, "little")
    boot[32:36] = PARTITION_SECTORS.to_bytes(4, "little")
    boot[36:40] = FAT_SECTORS.to_bytes(4, "little")
    boot[44:48] = (2).to_bytes(4, "little")
    boot[48:50] = (1).to_bytes(2, "little")
    boot[50:52] = (6).to_bytes(2, "little")
    boot[64] = 0x80
    boot[66] = 0x29
    boot[67:71] = (0x2301).to_bytes(4, "little")
    boot[71:82] = b"NEPOS TEST "
    boot[82:90] = b"FAT32   "
    boot[510:512] = b"\x55\xaa"

    fat_start = volume_start + SECTOR_SIZE
    fat_entries = (
        0x0FFFFFF8.to_bytes(4, "little")
        + 0x0FFFFFFF.to_bytes(4, "little")
        + 0x0FFFFFFF.to_bytes(4, "little")
    )
    for copy_index in range(2):
        offset = fat_start + copy_index * FAT_SECTORS * SECTOR_SIZE
        image[offset : offset + len(fat_entries)] = fat_entries

    with path.open("xb") as output:
        output.write(image)


def main() -> None:
    parser = argparse.ArgumentParser(description="Create a disposable VirtIO FAT32 test disk.")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    build_image(args.output)
    print(f"wrote {DISK_SECTORS} sectors to {args.output}")


if __name__ == "__main__":
    main()
