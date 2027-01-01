# NepOS Vienna 0.1.0 Beta 2

This experimental x86_64 pre-release provides a Limine-based live desktop
preview. It is not production-ready and does not include an installer.

## Included

- BIOS and UEFI boot entries with the existing NepOS Vienna desktop.
- A reproducibly generated, read-only CPIO-newc initramfs. The kernel validates
  the Limine module memory range and archive before continuing startup.
- PCI display-adapter inventory with vendor/device IDs and controller class.
  QEMU VGA is identified in the tested virtual machine.
- Existing CPU software rendering remains the active rendering path. GPU
  detection does not mean a hardware graphics driver is present.

## Verification

- 188 unit tests passed.
- Release kernel built with Beta channel metadata for `0.1.0-beta.2`.
- QEMU with SeaBIOS and OVMF UEFI booted the ISO, validated the initramfs,
  detected QEMU VGA (`1234:1111`), and reached desktop startup at 1280x800.
- These are virtual-machine tests only. Physical hardware and interactive
  gameplay were not tested.

## Known limitations

- No NepOS Intel, AMD, NVIDIA, or virtual GPU driver is implemented. Hardware
  acceleration, GPU memory management, 3D rendering, and graphics API
  compatibility (Vulkan, OpenGL, DirectX) are unavailable.
- No functional AHCI/SATA, NVMe, or USB mass-storage I/O or persistent root
  filesystem is available.
- Installation, partitioning, first-boot setup, and persistent user data are
  not implemented. Do not use this ISO to install NepOS or modify disks.
- Physical hardware compatibility has not been established.

## Artifact integrity

ISO: `nepos-vienna-0.1.0-beta.2.iso`

SHA-256: `3a0ccac296ff4005e1e1b6420dbe1fa5293b4b053751e24d218b5d5268f72696`

The attached `SHA256SUMS.txt` provides the same checksum in standard
`sha256sum` format.
