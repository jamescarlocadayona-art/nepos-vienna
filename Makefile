LIMINE_DIR ?=
KERNEL := target/x86_64-unknown-none/release/nepos-kernel
INITRAMFS := build/nepos-initramfs.cpio
ISO_ROOT := build/iso

.PHONY: build test initramfs iso clean

build:
	cargo build --release --target x86_64-unknown-none

test:
	cargo test --lib --target x86_64-unknown-linux-gnu
	python3 tools/mkinitramfs.py --source initramfs --output build/initramfs-test-a.cpio
	python3 tools/mkinitramfs.py --source initramfs --output build/initramfs-test-b.cpio
	cmp build/initramfs-test-a.cpio build/initramfs-test-b.cpio

initramfs:
	python3 tools/mkinitramfs.py --source initramfs --output "$(INITRAMFS)"

iso: build initramfs
	test -n "$(LIMINE_DIR)" || (echo "Set LIMINE_DIR to an installed Limine binary directory"; exit 1)
	command -v xorriso >/dev/null || (echo "xorriso is required to build the ISO"; exit 1)
	mkdir -p "$(ISO_ROOT)/boot"
	cp "$(KERNEL)" "$(ISO_ROOT)/boot/nepos.elf"
	cp "$(INITRAMFS)" "$(ISO_ROOT)/boot/nepos-initramfs.cpio"
	cp limine.conf "$(ISO_ROOT)/limine.conf"
	cp "$(LIMINE_DIR)/limine-bios.sys" "$(LIMINE_DIR)/limine-bios-cd.bin" "$(LIMINE_DIR)/limine-uefi-cd.bin" "$(ISO_ROOT)/"
	xorriso -as mkisofs -R -r -J -b limine-bios-cd.bin -no-emul-boot -boot-load-size 4 -boot-info-table --efi-boot limine-uefi-cd.bin -efi-boot-part --efi-boot-image --protective-msdos-label "$(ISO_ROOT)" -o build/nepos.iso
	"$(LIMINE_DIR)/limine" bios-install build/nepos.iso

clean:
	cargo clean
	rm -rf build
