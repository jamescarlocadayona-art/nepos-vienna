use crate::{boot::BootInfo, kprintln};
use nepos_kernel::{
    acpi::{self, PhysicalReader},
    devices::{BlockDevice, DeviceError, StorageInfo},
    graphics::{
        color::Color,
        display::DisplayManager,
        drawing::{self, Rect, TextAlign},
        font::BasicFont,
        framebuffer::FramebufferSurface,
        gpu::GpuInventory,
        text::draw_text,
    },
    hal::Resource,
    hardware::{FramebufferInfo, MemorySummary},
    network::HardwareCompatibilityRegistry,
    pci,
    storage::{
        BlockDeviceRegistry, Fat32Error, Fat32VfsFilesystem, Fat32Volume, MountKind, MountTable,
        PartitionKind, PartitionTable, PersistentFileStore, PersistentStoreError,
        StorageController, StorageControllerKind, UsbHostControllerKind, VfsFilesystem,
    },
};

use crate::drivers::xhci::XhciUsbStorage;
use crate::drivers::{
    ahci::AhciBlockDevice, nvme::NvmeBlockDevice, virtio_block::VirtioBlockDevice,
};

const STORAGE_DEVICE_LIMIT: usize = 8;
const STORAGE_TEST_FILE: &[u8] = b"etc/nepos/storage-test.conf";
const STORAGE_TEST_PAYLOAD: &[u8] =
    b"VirtIO Block persistence verified across a full QEMU restart.";
static mut STORAGE_REGISTRY: BlockDeviceRegistry<STORAGE_DEVICE_LIMIT> = BlockDeviceRegistry::new();
static mut VIRTIO_BLOCK_SLOTS: [core::mem::MaybeUninit<VirtioBlockDevice>; STORAGE_DEVICE_LIMIT] =
    [const { core::mem::MaybeUninit::uninit() }; STORAGE_DEVICE_LIMIT];
static mut VIRTIO_BLOCK_SLOT_COUNT: usize = 0;
static mut AHCI_BLOCK_SLOTS: [core::mem::MaybeUninit<AhciBlockDevice>; STORAGE_DEVICE_LIMIT] =
    [const { core::mem::MaybeUninit::uninit() }; STORAGE_DEVICE_LIMIT];
static mut AHCI_BLOCK_SLOT_COUNT: usize = 0;
static mut NVME_BLOCK_SLOTS: [core::mem::MaybeUninit<NvmeBlockDevice>; STORAGE_DEVICE_LIMIT] =
    [const { core::mem::MaybeUninit::uninit() }; STORAGE_DEVICE_LIMIT];
static mut NVME_BLOCK_SLOT_COUNT: usize = 0;
static mut XHCI_BLOCK_SLOTS: [core::mem::MaybeUninit<XhciUsbStorage>; STORAGE_DEVICE_LIMIT] =
    [const { core::mem::MaybeUninit::uninit() }; STORAGE_DEVICE_LIMIT];
static mut XHCI_BLOCK_SLOT_COUNT: usize = 0;
#[derive(Clone, Copy)]
struct SystemVolume {
    device_id: u32,
    partition_lba: u64,
    partition_sectors: u64,
}
static mut SYSTEM_VOLUME: Option<SystemVolume> = None;
static mut STORAGE_TEST_MODE_ACTIVE: Option<StorageTestMode> = None;
static mut ROOT_VFS_TABLE: MountTable = MountTable::new();
static mut ROOT_VFS_ADAPTER: core::mem::MaybeUninit<RegisteredBlockAdapter> =
    core::mem::MaybeUninit::uninit();
static mut ROOT_VFS_FILESYSTEM: core::mem::MaybeUninit<Fat32VfsFilesystem<'static>> =
    core::mem::MaybeUninit::uninit();
static mut ROOT_VFS_MOUNTED: bool = false;

struct MappedAcpiReader;

impl PhysicalReader for MappedAcpiReader {
    fn read_physical(&self, physical_address: u64, length: usize) -> Option<&[u8]> {
        if length == 0 {
            return None;
        }
        let pointer =
            crate::arch::x86_64::paging::map_mmio(physical_address, length).ok()? as *const u8;
        // SAFETY: map_mmio mapped exactly this physical range as a unique volatile window.
        Some(unsafe { core::slice::from_raw_parts(pointer, length) })
    }
}

pub fn report(boot_info: &BootInfo<'_>) {
    report_memory(boot_info);
    report_framebuffer(boot_info);
    report_acpi(boot_info);
    report_pci(boot_info);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StorageTestMode {
    Write,
    Verify,
    Recovery,
    Disconnect,
    NvmeWrite,
    NvmeVerify,
    PersistentWrite,
    PersistentVerify,
    VfsWrite,
    VfsVerify,
}

fn parse_storage_test_mode(boot_info: &BootInfo<'_>) -> Result<Option<StorageTestMode>, ()> {
    let Some(entry) = boot_info
        .initramfs
        .find(core::str::from_utf8(STORAGE_TEST_FILE).map_err(|_| ())?)
    else {
        return Ok(None);
    };
    if entry.kind != nepos_kernel::initramfs::EntryKind::File || !entry.data.is_ascii() {
        return Err(());
    }
    match entry.data {
        b"mode=write\n" => Ok(Some(StorageTestMode::Write)),
        b"mode=verify\n" => Ok(Some(StorageTestMode::Verify)),
        b"mode=recovery\n" => Ok(Some(StorageTestMode::Recovery)),
        b"mode=disconnect\n" => Ok(Some(StorageTestMode::Disconnect)),
        b"mode=nvme-write\n" => Ok(Some(StorageTestMode::NvmeWrite)),
        b"mode=nvme-verify\n" => Ok(Some(StorageTestMode::NvmeVerify)),
        b"mode=state-write\n" => Ok(Some(StorageTestMode::PersistentWrite)),
        b"mode=state-verify\n" => Ok(Some(StorageTestMode::PersistentVerify)),
        b"mode=vfs-write\n" => Ok(Some(StorageTestMode::VfsWrite)),
        b"mode=vfs-verify\n" => Ok(Some(StorageTestMode::VfsVerify)),
        _ => Err(()),
    }
}

fn run_virtio_storage_test(
    device: &mut VirtioBlockDevice,
    mode: StorageTestMode,
    info: StorageInfo,
) -> Result<(), &'static str> {
    if device.is_read_only() || !device.flush_supported() || info.block_count < 2 {
        return Err("test requires a writable disk with flush and at least two sectors");
    }
    let mut invalid_sector = [0u8; 512];
    if !matches!(
        device.read_blocks(info.block_count, &mut invalid_sector),
        Err(DeviceError::OutOfRange)
    ) {
        return Err("out-of-range sector read was not rejected");
    }
    if !matches!(
        device.read_blocks(0, &mut [0u8; 511]),
        Err(DeviceError::InvalidBuffer)
    ) {
        return Err("invalid transfer length was not rejected");
    }
    let sector_lba = info.block_count - 1;
    let mut expected_sector = [0u8; 512];
    for (index, byte) in expected_sector.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(37).wrapping_add(0xa5);
    }
    let mut actual_sector = [0u8; 512];
    match mode {
        StorageTestMode::Write => {
            kprintln!("VirtIO test: writing sector {}", sector_lba);
            device
                .write_blocks(sector_lba, &expected_sector)
                .map_err(|_| "sector write failed")?;
            device.flush().map_err(|_| "sector flush failed")?;
            kprintln!("VirtIO test: sector write and flush completed");
            device
                .read_blocks(sector_lba, &mut actual_sector)
                .map_err(|_| "sector readback failed")?;
            if actual_sector != expected_sector {
                return Err("sector readback did not match the written pattern");
            }
        }
        StorageTestMode::Verify => {
            device
                .read_blocks(sector_lba, &mut actual_sector)
                .map_err(|_| "sector persistence read failed")?;
            if actual_sector != expected_sector {
                return Err("sector pattern did not persist across restart");
            }
        }
        StorageTestMode::Recovery => return Err("recovery mode is AHCI-only"),
        StorageTestMode::Disconnect => return Err("disconnect mode is USB-only"),
        StorageTestMode::NvmeWrite | StorageTestMode::NvmeVerify => {
            return Err("NVMe test mode is controller-specific")
        }
        StorageTestMode::PersistentWrite | StorageTestMode::PersistentVerify => {
            return Err("persistent-state mode is kernel-managed")
        }
        StorageTestMode::VfsWrite | StorageTestMode::VfsVerify => {
            return Err("root VFS mode is kernel-managed")
        }
    }

    let mut mbr = [0u8; 512];
    device
        .read_blocks(0, &mut mbr)
        .map_err(|_| "partition-table read failed")?;
    let table = PartitionTable::parse_mbr_bounded(&mbr, info.block_count)
        .map_err(|_| "test image has no valid bounded MBR")?;
    let partition_lba = table
        .partitions()
        .find_map(|partition| match partition.kind {
            PartitionKind::Mbr(0x0b | 0x0c) => Some(partition.start_lba),
            _ => None,
        })
        .ok_or("test image has no FAT32 MBR partition")?;
    let mut volume =
        Fat32Volume::mount(device, partition_lba, false).map_err(|_| "FAT32 mount failed")?;
    kprintln!("VirtIO test: FAT32 mounted at LBA {}", partition_lba);
    match mode {
        StorageTestMode::Write => {
            volume
                .create_file("/PHASE23.TXT", STORAGE_TEST_PAYLOAD)
                .map_err(|_| "FAT32 file create or flush failed")?;
            let mut file_data = [0u8; 128];
            let length = volume
                .read_file("/PHASE23.TXT", &mut file_data)
                .map_err(|_| "FAT32 file readback failed")?;
            if &file_data[..length] != STORAGE_TEST_PAYLOAD {
                return Err("FAT32 file content did not match");
            }
        }
        StorageTestMode::Verify => {
            let mut file_data = [0u8; 128];
            let length = volume
                .read_file("/PHASE23.TXT", &mut file_data)
                .map_err(|_| "persisted FAT32 file read failed")?;
            if &file_data[..length] != STORAGE_TEST_PAYLOAD {
                return Err("FAT32 file did not persist across restart");
            }
            volume
                .delete_file("/PHASE23.TXT")
                .map_err(|_| "FAT32 file deletion or flush failed")?;
            if !matches!(
                volume.read_file("/PHASE23.TXT", &mut file_data),
                Err(Fat32Error::NotFound)
            ) {
                return Err("deleted FAT32 file remained visible");
            }
        }
        StorageTestMode::Recovery => return Err("recovery mode is AHCI-only"),
        StorageTestMode::Disconnect => return Err("disconnect mode is USB-only"),
        StorageTestMode::NvmeWrite | StorageTestMode::NvmeVerify => {
            return Err("NVMe test mode is controller-specific")
        }
        StorageTestMode::PersistentWrite | StorageTestMode::PersistentVerify => {
            return Err("persistent-state mode is kernel-managed")
        }
        StorageTestMode::VfsWrite | StorageTestMode::VfsVerify => {
            return Err("root VFS mode is kernel-managed")
        }
    }
    Ok(())
}

fn run_ahci_storage_test(
    device: &mut AhciBlockDevice,
    mode: StorageTestMode,
    info: StorageInfo,
) -> Result<(), &'static str> {
    if info.block_count < 2 {
        return Err("AHCI test requires at least two sectors");
    }
    let submitted_before_invalid = device.submitted_commands();
    let mut invalid_sector = [0u8; 512];
    if !matches!(
        device.read_blocks(info.block_count, &mut invalid_sector),
        Err(DeviceError::OutOfRange)
    ) || !matches!(
        device.write_blocks(info.block_count, &invalid_sector),
        Err(DeviceError::OutOfRange)
    ) || !matches!(
        device.read_blocks(0, &mut []),
        Err(DeviceError::InvalidBuffer)
    ) || !matches!(
        device.write_blocks(0, &[0u8; 511]),
        Err(DeviceError::InvalidBuffer)
    ) {
        return Err("invalid AHCI requests were not rejected");
    }
    if device.submitted_commands() != submitted_before_invalid {
        return Err("invalid AHCI requests reached command submission");
    }
    if mode == StorageTestMode::Recovery {
        device
            .inject_completion_timeout()
            .map_err(|_| "injected AHCI completion timeout did not recover")?;
        kprintln!("AHCI test: injected completion timeout recovered");
    }
    let sector_lba = info.block_count - 1;
    let mut expected = [0u8; 512];
    for (index, byte) in expected.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(29).wrapping_add(0x6d);
    }
    let mut actual = [0u8; 512];
    match mode {
        StorageTestMode::Write | StorageTestMode::Recovery => {
            device
                .write_blocks(sector_lba, &expected)
                .map_err(|_| "AHCI sector write failed")?;
            device.flush().map_err(|_| "AHCI flush failed")?;
            device
                .read_blocks(sector_lba, &mut actual)
                .map_err(|_| "AHCI sector readback failed")?;
            if actual != expected {
                return Err("AHCI sector readback mismatch");
            }
        }
        StorageTestMode::Verify => {
            device
                .read_blocks(sector_lba, &mut actual)
                .map_err(|_| "AHCI persisted sector read failed")?;
            if actual != expected {
                return Err("AHCI sector did not persist across restart");
            }
        }
        StorageTestMode::Disconnect => return Err("disconnect mode is USB-only"),
        StorageTestMode::NvmeWrite | StorageTestMode::NvmeVerify => {
            return Err("NVMe test mode is controller-specific")
        }
        StorageTestMode::PersistentWrite | StorageTestMode::PersistentVerify => {
            return Err("persistent-state mode is kernel-managed")
        }
        StorageTestMode::VfsWrite | StorageTestMode::VfsVerify => {
            return Err("root VFS mode is kernel-managed")
        }
    }
    kprintln!("AHCI test: sector and flush operations passed");
    let mut mbr = [0u8; 512];
    device
        .read_blocks(0, &mut mbr)
        .map_err(|_| "AHCI MBR read failed")?;
    let table = PartitionTable::parse_mbr_bounded(&mbr, info.block_count)
        .map_err(|_| "AHCI test image has no valid MBR")?;
    let partition_lba = table
        .partitions()
        .find_map(|partition| match partition.kind {
            PartitionKind::Mbr(0x0b | 0x0c) => Some(partition.start_lba),
            _ => None,
        })
        .ok_or("AHCI test image has no FAT32 MBR partition")?;
    let mut volume =
        Fat32Volume::mount(device, partition_lba, false).map_err(|_| "AHCI FAT32 mount failed")?;
    match mode {
        StorageTestMode::Write => {
            volume
                .create_file("/PHASE25.TXT", STORAGE_TEST_PAYLOAD)
                .map_err(|_| "AHCI FAT32 create or flush failed")?;
            let mut data = [0u8; 128];
            let length = volume
                .read_file("/PHASE25.TXT", &mut data)
                .map_err(|_| "AHCI FAT32 readback failed")?;
            if &data[..length] != STORAGE_TEST_PAYLOAD {
                return Err("AHCI FAT32 content mismatch");
            }
        }
        StorageTestMode::Recovery | StorageTestMode::Verify => {
            let mut data = [0u8; 128];
            let length = volume
                .read_file("/PHASE25.TXT", &mut data)
                .map_err(|_| "AHCI FAT32 persisted file read failed")?;
            if &data[..length] != STORAGE_TEST_PAYLOAD {
                return Err("AHCI FAT32 did not persist across restart");
            }
        }
        StorageTestMode::Disconnect => return Err("disconnect mode is USB-only"),
        StorageTestMode::NvmeWrite | StorageTestMode::NvmeVerify => {
            return Err("NVMe test mode is controller-specific")
        }
        StorageTestMode::PersistentWrite | StorageTestMode::PersistentVerify => {
            return Err("persistent-state mode is kernel-managed")
        }
        StorageTestMode::VfsWrite | StorageTestMode::VfsVerify => {
            return Err("root VFS mode is kernel-managed")
        }
    }
    kprintln!("AHCI test: FAT32 operations passed");
    Ok(())
}

fn run_xhci_storage_test(
    device: &mut XhciUsbStorage,
    mode: StorageTestMode,
    info: StorageInfo,
) -> Result<(), &'static str> {
    if info.block_count < 2 || info.block_size != 512 {
        return Err("USB test requires at least two 512-byte sectors");
    }
    if mode == StorageTestMode::Recovery {
        return Err("recovery mode is not supported for USB mass storage");
    }
    if mode == StorageTestMode::Disconnect {
        kprintln!("USB test: awaiting QEMU device disconnect");
        let mut probe = [0u8; 512];
        for _ in 0..30_000_000 {
            if device.identify().is_err() {
                if device.read_blocks(0, &mut probe).is_err() {
                    kprintln!("USB test: disconnected device I/O rejected");
                    return Ok(());
                }
                return Err("USB read succeeded after disconnect");
            }
            core::hint::spin_loop();
        }
        return Err("USB device disconnect was not observed");
    }
    let lba = info.block_count - 1;
    let mut expected = [0u8; 512];
    for (index, byte) in expected.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(43).wrapping_add(0x39);
    }
    let mut actual = [0u8; 512];
    if mode == StorageTestMode::Write {
        device
            .write_blocks(lba, &expected)
            .map_err(|_| "USB sector write failed")?;
        device.flush().map_err(|_| "USB cache flush failed")?;
        device
            .read_blocks(lba, &mut actual)
            .map_err(|_| "USB sector readback failed")?;
        if actual != expected {
            return Err("USB sector readback mismatch");
        }
        kprintln!("USB test: SCSI WRITE(10), SYNCHRONIZE CACHE, READ(10) verified");
    } else {
        device
            .read_blocks(lba, &mut actual)
            .map_err(|_| "USB persisted sector read failed")?;
        if actual != expected {
            return Err("USB test pattern did not persist across restart");
        }
        kprintln!("USB test: persisted sector matched after restart");
    }
    Ok(())
}

fn run_nvme_storage_test(
    device: &mut NvmeBlockDevice,
    mode: StorageTestMode,
    info: StorageInfo,
) -> Result<(), &'static str> {
    if info.block_count < 2 || info.block_size != 512 {
        return Err("NVMe test requires at least two 512-byte logical blocks");
    }
    let lba = info.block_count - 1;
    let mut expected = [0u8; 512];
    for (index, byte) in expected.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(53).wrapping_add(0x27);
    }
    let mut actual = [0u8; 512];
    match mode {
        StorageTestMode::NvmeWrite => {
            if let Err(error) = device.write_blocks(lba, &expected) {
                kprintln!("NVMe test: write returned {:?}", error);
                return Err("NVMe block write failed");
            }
            if let Err(error) = device.flush() {
                kprintln!("NVMe test: flush returned {:?}", error);
                return Err("NVMe namespace flush failed");
            }
            if let Err(error) = device.read_blocks(lba, &mut actual) {
                kprintln!("NVMe test: read-after-write returned {:?}", error);
                return Err("NVMe read-after-write failed");
            }
            if actual != expected {
                return Err("NVMe read-after-write data mismatch");
            }
            kprintln!("NVMe test: write, flush, and read-after-write verified");
        }
        StorageTestMode::NvmeVerify => {
            if let Err(error) = device.read_blocks(lba, &mut actual) {
                kprintln!("NVMe test: persistence read returned {:?}", error);
                return Err("NVMe persisted block read failed");
            }
            if actual != expected {
                return Err("NVMe data did not persist across QEMU restart");
            }
            kprintln!("NVMe test: persisted block matched after restart");
        }
        _ => return Err("not an NVMe storage test mode"),
    }
    Ok(())
}

fn finish_storage_test(success: bool) -> ! {
    let exit_code = if success { 0x10 } else { 0x11 };
    // SAFETY: This port is used only by the explicit test mode with QEMU's isa-debug-exit device.
    unsafe { crate::arch::x86_64::port::outb(0xf4, exit_code) };
    crate::arch::x86_64::port::halt()
}

fn report_memory(boot_info: &BootInfo<'_>) {
    match MemorySummary::from_limine(boot_info.memory_map) {
        Ok(summary) => {
            let Some(reserved) = summary.reserved_bytes() else {
                kprintln!("hardware: invalid memory-map totals");
                return;
            };
            kprintln!(
                "RAM map: {} MiB usable, {} MiB reserved across {} entries",
                summary.usable_bytes / (1024 * 1024),
                reserved / (1024 * 1024),
                summary.entry_count
            );
            kprintln!(
                "reserved: {} MiB ACPI-reclaimable, {} MiB ACPI-NVS, {} MiB bootloader, {} MiB framebuffer, {} MiB bad",
                summary.acpi_reclaimable_bytes / (1024 * 1024),
                summary.acpi_nvs_bytes / (1024 * 1024),
                summary.bootloader_reclaimable_bytes / (1024 * 1024),
                summary.framebuffer_bytes / (1024 * 1024),
                summary.bad_bytes / (1024 * 1024)
            );
        }
        Err(error) => kprintln!("hardware: memory-map summary failed: {:?}", error),
    }
}

fn report_framebuffer(boot_info: &BootInfo<'_>) {
    let Some(response) = boot_info.framebuffer else {
        kprintln!("framebuffer: unavailable from bootloader");
        return;
    };
    let Some(framebuffer) = response.framebuffers().next() else {
        kprintln!("framebuffer: bootloader returned no framebuffer");
        return;
    };
    match FramebufferInfo::from_limine(&framebuffer) {
        Ok(info) => {
            kprintln!(
                "framebuffer: {}x{} pitch={} bpp={} RGB masks R({},{}) G({},{}) B({},{}) address=0x{:x}, {} bytes",
                info.width,
                info.height,
                info.pitch,
                info.bits_per_pixel,
                info.red_mask_size,
                info.red_mask_shift,
                info.green_mask_size,
                info.green_mask_shift,
                info.blue_mask_size,
                info.blue_mask_shift,
                info.address,
                info.byte_len
            );
            initialize_graphics(info);
        }
        Err(error) => kprintln!("framebuffer: rejected invalid metadata: {:?}", error),
    }
}

fn initialize_graphics(info: FramebufferInfo) {
    // SAFETY: Limine supplied the framebuffer mapping; this kernel startup path is its only
    // renderer, and the surface lifetime ends before returning from this reporting call.
    let framebuffer = match unsafe { FramebufferSurface::from_boot_info(info) } {
        Ok(framebuffer) => framebuffer,
        Err(error) => {
            kprintln!("graphics: framebuffer initialization rejected: {:?}", error);
            return;
        }
    };
    let mut display = DisplayManager::new(framebuffer);
    let display_info = display.primary_info();
    let target = display.primary_mut();
    if let Err(error) = drawing::clear(target, Color::rgb(18, 30, 52)) {
        kprintln!("graphics: clear failed: {:?}", error);
        return;
    }
    if let Err(error) = draw_text(
        target,
        &BasicFont,
        "NEPOS VIENNA",
        20,
        20,
        Color::rgb(220, 232, 248),
        TextAlign::Left,
    ) {
        kprintln!("graphics: text rendering failed: {:?}", error);
        return;
    }
    let last_y = i32::try_from(display_info.height.saturating_sub(1)).unwrap_or(i32::MAX);
    let accent_y = 38i32.min(last_y);
    if let Err(error) = drawing::fill_rect(
        target,
        Rect::new(20, accent_y, 96, 3),
        Color::rgb(64, 170, 240),
    ) {
        kprintln!("graphics: accent rendering failed: {:?}", error);
        return;
    }
    display.present();
    kprintln!(
        "graphics: software framebuffer active, {}x{}, {:?}; mode changes unsupported",
        display_info.width,
        display_info.height,
        display_info.pixel_format
    );
}

fn report_acpi(boot_info: &BootInfo<'_>) {
    let Some(response) = boot_info.rsdp else {
        kprintln!("ACPI: no RSDP response from Limine");
        return;
    };
    let hhdm_offset = boot_info.hhdm.offset();
    let rsdp_virtual = response.address() as u64;
    let rsdp_physical = if rsdp_virtual >= hhdm_offset {
        rsdp_virtual - hhdm_offset
    } else {
        rsdp_virtual
    };
    let reader = MappedAcpiReader;
    match acpi::discover(rsdp_physical, &reader) {
        Ok(tables) => {
            kprintln!(
                "ACPI: RSDP revision {}, root {:?}, {} root entries",
                tables.revision(),
                tables.root_signature(),
                tables.root_entry_count()
            );
            for signature in [*b"APIC", *b"FACP", *b"MCFG"] {
                match acpi::find_table(&tables, &reader, signature) {
                    Ok(Some(table)) => {
                        kprintln!(
                            "ACPI: {:?} validated at 0x{:x}, {} bytes",
                            table.signature(),
                            table.physical_address(),
                            table.length()
                        );
                        if signature == *b"APIC" {
                            match acpi::parse_madt(&table) {
                                Ok(madt) => kprintln!(
                                    "ACPI MADT: LAPIC=0x{:x}, processors={} x2APIC={} IOAPIC={} overrides={} flags=0x{:x}",
                                    madt.local_apic_address,
                                    madt.enabled_processors,
                                    madt.x2apic_processors,
                                    madt.io_apics,
                                    madt.interrupt_overrides,
                                    madt.flags
                                ),
                                Err(error) => {
                                    kprintln!("ACPI MADT: parse failed: {:?}", error)
                                }
                            }
                        } else if signature == *b"FACP" {
                            match acpi::parse_fadt(&table) {
                                Ok(fadt) => kprintln!(
                                    "ACPI FADT: SCI={}, PM timer port=0x{:x} length={}, DSDT=0x{:x} X_DSDT={:?}",
                                    fadt.sci_interrupt,
                                    fadt.pm_timer_block,
                                    fadt.pm_timer_length,
                                    fadt.dsdt,
                                    fadt.x_dsdt
                                ),
                                Err(error) => {
                                    kprintln!("ACPI FADT: parse failed: {:?}", error)
                                }
                            }
                        } else if signature == *b"MCFG" {
                            let result = acpi::for_each_mcfg_region(&table, |region| {
                                let resource = Resource::new(
                                    nepos_kernel::hal::ResourceKind::Mmio,
                                    region.base_address,
                                    (region.end_bus as u64 - region.start_bus as u64 + 1)
                                        * 1024
                                        * 1024,
                                );
                                match resource {
                                    Ok(resource) => kprintln!(
                                        "PCIe ECAM: segment {} buses {}-{} base=0x{:x} length=0x{:x}; access not enabled",
                                        region.segment,
                                        region.start_bus,
                                        region.end_bus,
                                        resource.start(),
                                        resource.length()
                                    ),
                                    Err(error) => {
                                        kprintln!("PCIe ECAM: invalid resource: {:?}", error)
                                    }
                                }
                            });
                            if let Err(error) = result {
                                kprintln!("ACPI: MCFG entries rejected: {:?}", error);
                            }
                        }
                    }
                    Ok(None) => kprintln!("ACPI: {:?} not present", signature),
                    Err(error) => {
                        kprintln!("ACPI: {:?} table rejected: {:?}", signature, error)
                    }
                }
            }
        }
        Err(error) => kprintln!("ACPI: discovery failed: {:?}", error),
    }
}

fn report_pci(boot_info: &BootInfo<'_>) {
    let storage_test_mode = match parse_storage_test_mode(boot_info) {
        Ok(mode) => mode,
        Err(()) => {
            kprintln!("Storage test: invalid storage-test.conf");
            finish_storage_test(false);
        }
    };
    // SAFETY: Test selection is initialized once during hardware startup.
    unsafe {
        *core::ptr::addr_of_mut!(STORAGE_TEST_MODE_ACTIVE) = storage_test_mode;
    }
    if let Some(mode) = storage_test_mode {
        kprintln!("Storage test: explicit {:?} mode enabled", mode);
    }
    let mut access = crate::arch::x86_64::pci::LegacyConfigAccess::new();
    let mut network_registry = HardwareCompatibilityRegistry::<32>::new();
    let mut gpu_inventory = GpuInventory::<32>::new();
    let mut gpu_inventory_full = false;
    let mut storage_devices = [None; 32];
    let mut storage_count = 0usize;
    let mut storage_inventory_full = false;
    match pci::enumerate(&mut access, |device| {
        kprintln!(
            "PCI {:02x}:{:02x}.{} {:04x}:{:04x} class={:02x}:{:02x}:{:02x}",
            device.address.bus,
            device.address.device,
            device.address.function,
            device.vendor_id,
            device.device_id,
            device.class_code,
            device.subclass,
            device.programming_interface
        );
        if let Some(identity) = network_registry.register_pci(&device) {
            kprintln!(
                "network hardware: {:?} PCI {:04x}:{:04x}, status={:?}; no register-level driver loaded",
                identity.kind,
                identity.vendor_id,
                identity.device_id,
                identity.status
            );
        }
        match gpu_inventory.register_pci(&device) {
            Ok(Some(adapter)) => kprintln!(
                "GPU: {} {:04x}:{:04x}, {} controller at PCI {:02x}:{:02x}.{}; VRAM and outputs not reported by PCI class data",
                adapter.vendor.name(),
                adapter.vendor_id,
                adapter.device_id,
                adapter.controller.name(),
                adapter.bus,
                adapter.device,
                adapter.function
            ),
            Ok(None) => {}
            Err(error) => {
                gpu_inventory_full = true;
                kprintln!("GPU: adapter inventory limit reached: {:?}", error);
            }
        }
        if let Some(controller) = StorageController::from_pci(&device) {
            kprintln!(
                "storage PCI inventory: {:?} PCI {:02x}:{:02x}.{} {:04x}:{:04x}, framework status={:?}",
                controller.kind,
                controller.bus,
                controller.device,
                controller.function,
                controller.vendor_id,
                controller.device_id,
                controller.status
            );
            if storage_count < storage_devices.len() {
                storage_devices[storage_count] = Some(device);
                storage_count += 1;
            } else {
                storage_inventory_full = true;
            }
        }
    }) {
        Ok(count) => kprintln!(
            "PCI: {} functions enumerated using legacy config space (segment 0, 256-byte registers)",
            count
        ),
        Err(error) => kprintln!("PCI: enumeration failed: {:?}", error),
    }
    for device in storage_devices[..storage_count].iter().flatten().copied() {
        let Some(controller) = StorageController::from_pci(&device) else {
            continue;
        };
        let bar_index = match controller.kind {
            StorageControllerKind::IdeCompatible => 4,
            StorageControllerKind::Ahci => 5,
            StorageControllerKind::Nvme
            | StorageControllerKind::VirtioBlock
            | StorageControllerKind::UsbHost(_)
            | StorageControllerKind::OtherStorageController => 0,
        };
        let bar = pci::read_bar(&mut access, &device, bar_index);
        let capabilities = pci::read_capabilities(&mut access, &device);
        match (bar, capabilities) {
            (Ok(bar), Ok(capabilities)) => kprintln!(
                "storage config: PCI {:02x}:{:02x}.{} BAR{}={:?}, bus-master-enabled={}, IRQ line={:?} pin={:?} MSI={} MSI-X={}; driver-specific sizing/mapping may follow",
                device.address.bus,
                device.address.device,
                device.address.function,
                bar_index,
                bar,
                capabilities.bus_master_enabled,
                capabilities.interrupt_line,
                capabilities.interrupt_pin,
                capabilities.msi,
                capabilities.msix
            ),
            (Err(error), _) => kprintln!(
                "storage config: PCI {:02x}:{:02x}.{} BAR{} read failed: {:?}",
                device.address.bus,
                device.address.device,
                device.address.function,
                bar_index,
                error
            ),
            (_, Err(error)) => kprintln!(
                "storage config: PCI {:02x}:{:02x}.{} interrupt/capability scan failed: {:?}",
                device.address.bus,
                device.address.device,
                device.address.function,
                error
            ),
        }
        if controller.kind == StorageControllerKind::VirtioBlock {
            match pci::read_virtio_pci_capabilities(&mut access, &device) {
                Ok(Some(regions)) => {
                    kprintln!(
                        "VirtIO PCI regions: common={:?}, notify={:?}, ISR={:?}, device={:?}, PCI-config={:?}; driver initialization follows",
                        regions.common,
                        regions.notify,
                        regions.isr,
                        regions.device,
                        regions.pci_config
                    );
                }
                Ok(None) => kprintln!(
                    "VirtIO PCI: no modern vendor capabilities found; no transport initialized"
                ),
                Err(error) => {
                    kprintln!("VirtIO PCI capability discovery failed: {:?}", error);
                    report_raw_virtio_capabilities(&mut access, &device);
                }
            }
            match VirtioBlockDevice::initialize(&mut access, &device) {
                Ok(mut block_device) => match block_device.identify() {
                    Ok(info) => {
                        kprintln!(
                                "VirtIO Block initialized: {} sectors, {} bytes/sector, read-only={}, flush={}, interrupt={:?}, queue={:?}",
                                info.block_count,
                                info.block_size,
                                block_device.is_read_only(),
                                block_device.flush_supported(),
                                block_device.interrupt_mode(),
                                block_device.queue_status()
                            );
                        if let Some(mode) = storage_test_mode.filter(|mode| {
                            matches!(mode, StorageTestMode::Write | StorageTestMode::Verify)
                        }) {
                            match run_virtio_storage_test(&mut block_device, mode, info) {
                                Ok(()) => {
                                    kprintln!("VirtIO test: {:?} phase passed", mode);
                                    finish_storage_test(true);
                                }
                                Err(error) => {
                                    kprintln!("VirtIO test: {:?} phase failed: {}", mode, error);
                                    finish_storage_test(false);
                                }
                            }
                        }
                        let mut sector0 = [0u8; 512];
                        match block_device.read_blocks(0, &mut sector0) {
                            Ok(()) => {
                                kprintln!("VirtIO Block: sector 0 read completed");
                                report_partitions(info, &sector0);
                            }
                            Err(error) => {
                                kprintln!("VirtIO Block: sector 0 read failed: {:?}", error);
                            }
                        }
                        if register_virtio_block(block_device).is_err() {
                            kprintln!("VirtIO Block: device registry rejected the device");
                        }
                    }
                    Err(error) => kprintln!("VirtIO Block identify failed: {:?}", error),
                },
                Err(error) => kprintln!("VirtIO Block initialization failed: {:?}", error),
            }
        }
        if controller.kind == StorageControllerKind::Ahci {
            match AhciBlockDevice::initialize(&mut access, &device) {
                Ok(mut block_device) => match block_device.identify() {
                    Ok(info) => {
                        kprintln!(
                            "AHCI Block initialized: port={}, {} sectors, {} bytes/sector",
                            block_device.port_number(),
                            info.block_count,
                            info.block_size
                        );
                        if let Some(mode) = storage_test_mode.filter(|mode| {
                            matches!(
                                mode,
                                StorageTestMode::Write
                                    | StorageTestMode::Verify
                                    | StorageTestMode::Recovery
                            )
                        }) {
                            match run_ahci_storage_test(&mut block_device, mode, info) {
                                Ok(()) => {
                                    kprintln!("AHCI test: {:?} phase passed", mode);
                                    finish_storage_test(true);
                                }
                                Err(error) => {
                                    kprintln!("AHCI test: {:?} phase failed: {}", mode, error);
                                    finish_storage_test(false);
                                }
                            }
                        }
                        if register_ahci_block(block_device).is_err() {
                            kprintln!("AHCI Block: device registry rejected the device");
                        }
                    }
                    Err(error) => kprintln!("AHCI Block identify failed: {:?}", error),
                },
                Err(error) => kprintln!("AHCI Block initialization failed: {:?}", error),
            }
        }
        if controller.kind == StorageControllerKind::Nvme {
            match NvmeBlockDevice::initialize(&mut access, &device) {
                Ok(mut block_device) => match block_device.identify() {
                    Ok(info) => {
                        let (serial, model) = block_device.identity();
                        kprintln!(
                            "NVMe namespace initialized: PCI {:02x}:{:02x}.{}, NSID={}, model={:?}, serial={:?}, {} blocks x {} bytes, capacity={} bytes, completion=polling",
                            device.address.bus,
                            device.address.device,
                            device.address.function,
                            block_device.namespace_id(),
                            model,
                            serial,
                            info.block_count,
                            info.block_size,
                            info.capacity_bytes().unwrap_or(0)
                        );
                        if let Some(mode) = storage_test_mode.filter(|mode| {
                            matches!(
                                mode,
                                StorageTestMode::NvmeWrite | StorageTestMode::NvmeVerify
                            )
                        }) {
                            match run_nvme_storage_test(&mut block_device, mode, info) {
                                Ok(()) => {
                                    kprintln!("NVMe test: {:?} phase passed", mode);
                                    finish_storage_test(true);
                                }
                                Err(error) => {
                                    kprintln!("NVMe test: {:?} phase failed: {}", mode, error);
                                    finish_storage_test(false);
                                }
                            }
                        }
                        if register_nvme_block(block_device).is_err() {
                            kprintln!("NVMe: block registry rejected the namespace");
                        }
                    }
                    Err(error) => kprintln!("NVMe namespace identify failed: {:?}", error),
                },
                Err(error) => kprintln!("NVMe controller initialization failed: {:?}", error),
            }
        }
        if controller.kind == StorageControllerKind::UsbHost(UsbHostControllerKind::Xhci) {
            match XhciUsbStorage::initialize(&mut access, &device) {
                Ok(mut block_device) => match block_device.identify() {
                    Ok(info) => {
                        let (vendor, product) = block_device.usb_identity();
                        let (inquiry_vendor, inquiry_product) = block_device.inquiry_identity();
                        kprintln!(
                            "USB Mass Storage initialized: VID:PID={:04x}:{:04x}, SCSI={:?} {:?}, port={}, {} blocks x {} bytes",
                            vendor,
                            product,
                            core::str::from_utf8(inquiry_vendor).unwrap_or(""),
                            core::str::from_utf8(inquiry_product).unwrap_or(""),
                            block_device.root_port(),
                            info.block_count,
                            info.block_size
                        );
                        if let Some(mode) = storage_test_mode.filter(|mode| {
                            matches!(
                                mode,
                                StorageTestMode::Write
                                    | StorageTestMode::Verify
                                    | StorageTestMode::Recovery
                                    | StorageTestMode::Disconnect
                            )
                        }) {
                            match run_xhci_storage_test(&mut block_device, mode, info) {
                                Ok(()) => {
                                    kprintln!("USB test: {:?} phase passed", mode);
                                    finish_storage_test(true);
                                }
                                Err(error) => {
                                    kprintln!("USB test: {:?} phase failed: {}", mode, error);
                                    finish_storage_test(false);
                                }
                            }
                        }
                        if register_xhci_block(block_device).is_err() {
                            kprintln!("USB Mass Storage: block registry rejected the device");
                        }
                    }
                    Err(error) => kprintln!("USB Mass Storage identify failed: {:?}", error),
                },
                Err(error) => kprintln!("xHCI mass-storage initialization failed: {:?}", error),
            }
        }
    }
    if storage_test_mode.is_some_and(|mode| {
        !matches!(
            mode,
            StorageTestMode::PersistentWrite
                | StorageTestMode::PersistentVerify
                | StorageTestMode::VfsWrite
                | StorageTestMode::VfsVerify
        )
    }) {
        kprintln!("Storage test: no usable device for the selected mode");
        finish_storage_test(false);
    }

    fn report_partitions(info: StorageInfo, mbr: &[u8; 512]) {
        match PartitionTable::parse_mbr_bounded(mbr, info.block_count) {
            Ok(table) => {
                for partition in table.partitions() {
                    kprintln!(
                        "VirtIO partition {}: {:?}, LBA {}..{}, read-only discovery",
                        partition.index,
                        partition.kind,
                        partition.start_lba,
                        partition.start_lba + partition.lba_count
                    );
                }
            }
            Err(error) => kprintln!("VirtIO partition table unavailable: {:?}", error),
        }
    }

    fn register_virtio_block(device: VirtioBlockDevice) -> Result<(), ()> {
        // SAFETY: Hardware discovery runs once during single-CPU startup, before desktop access.
        unsafe {
            let count = &mut *core::ptr::addr_of_mut!(VIRTIO_BLOCK_SLOT_COUNT);
            if *count == STORAGE_DEVICE_LIMIT {
                return Err(());
            }
            let slots = core::ptr::addr_of_mut!(VIRTIO_BLOCK_SLOTS)
                .cast::<core::mem::MaybeUninit<VirtioBlockDevice>>();
            let slot = slots.add(*count);
            (*slot).write(device);
            let driver = &mut *(*slot).as_mut_ptr();
            let read_only = driver.is_read_only();
            let registry = &mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY);
            let id = (*count as u32) + 1;
            registry
                .register_with_mode(id, driver, read_only)
                .map_err(|_| ())?;
            *count += 1;
        }
        Ok(())
    }

    fn report_raw_virtio_capabilities(
        access: &mut impl pci::ConfigAccess,
        device: &pci::PciDevice,
    ) {
        let Ok(mut pointer) = access
            .read_u32(device.address, 0x34)
            .map(|value| value as u8)
        else {
            return;
        };
        for _ in 0..48 {
            if pointer == 0 || !(0x40..=0xfc).contains(&pointer) || pointer % 4 != 0 {
                break;
            }
            let Ok(header) = access.read_u32(device.address, pointer as u16) else {
                break;
            };
            if header as u8 == 0x09 {
                let dword1 = access.read_u32(device.address, pointer as u16 + 4);
                let dword2 = access.read_u32(device.address, pointer as u16 + 8);
                let dword3 = access.read_u32(device.address, pointer as u16 + 12);
                kprintln!(
                    "VirtIO PCI cap @{:02x}: header={:08x}, region={:?}/{:?}/{:?}",
                    pointer,
                    header,
                    dword1,
                    dword2,
                    dword3
                );
            }
            pointer = (header >> 8) as u8;
        }
    }

    fn register_ahci_block(device: AhciBlockDevice) -> Result<(), ()> {
        // SAFETY: Hardware discovery runs once during single-CPU startup.
        unsafe {
            let count = &mut *core::ptr::addr_of_mut!(AHCI_BLOCK_SLOT_COUNT);
            if *count == STORAGE_DEVICE_LIMIT {
                return Err(());
            }
            let slots = core::ptr::addr_of_mut!(AHCI_BLOCK_SLOTS)
                .cast::<core::mem::MaybeUninit<AhciBlockDevice>>();
            (*slots.add(*count)).write(device);
            let driver = &mut *(*slots.add(*count)).as_mut_ptr();
            let registry = &mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY);
            let id = (*count as u32) + 101;
            registry.register(id, driver).map_err(|_| ())?;
            *count += 1;
        }
        Ok(())
    }
    fn register_nvme_block(device: NvmeBlockDevice) -> Result<(), ()> {
        // SAFETY: Hardware discovery runs once during single-CPU startup.
        unsafe {
            let count = &mut *core::ptr::addr_of_mut!(NVME_BLOCK_SLOT_COUNT);
            if *count == STORAGE_DEVICE_LIMIT {
                return Err(());
            }
            let slots = core::ptr::addr_of_mut!(NVME_BLOCK_SLOTS)
                .cast::<core::mem::MaybeUninit<NvmeBlockDevice>>();
            (*slots.add(*count)).write(device);
            let driver = &mut *(*slots.add(*count)).as_mut_ptr();
            let registry = &mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY);
            let id = (*count as u32) + 301;
            registry.register(id, driver).map_err(|_| ())?;
            *count += 1;
        }
        Ok(())
    }
    fn register_xhci_block(device: XhciUsbStorage) -> Result<(), ()> {
        // SAFETY: Hardware discovery runs once during single-CPU startup.
        unsafe {
            let count = &mut *core::ptr::addr_of_mut!(XHCI_BLOCK_SLOT_COUNT);
            if *count == STORAGE_DEVICE_LIMIT {
                return Err(());
            }
            let slots = core::ptr::addr_of_mut!(XHCI_BLOCK_SLOTS)
                .cast::<core::mem::MaybeUninit<XhciUsbStorage>>();
            (*slots.add(*count)).write(device);
            let driver = &mut *(*slots.add(*count)).as_mut_ptr();
            let registry = &mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY);
            let id = (*count as u32) + 201;
            registry.register(id, driver).map_err(|_| ())?;
            *count += 1;
        }
        Ok(())
    }
    if storage_inventory_full {
        kprintln!("storage: controller inventory is full; additional devices may not be listed");
    }
    if gpu_inventory.count() == 0 {
        kprintln!("GPU: no PCI display-class adapters detected");
    } else {
        kprintln!(
            "GPU: {} display adapter(s) enumerated; no NepOS hardware GPU driver is loaded, software rendering remains active",
            gpu_inventory.count()
        );
    }
    if gpu_inventory_full {
        kprintln!("GPU: inventory is incomplete; additional adapters may not be listed");
    }
    let system_volume_found = discover_system_volume();
    if storage_test_mode.is_some_and(|mode| {
        matches!(
            mode,
            StorageTestMode::PersistentWrite
                | StorageTestMode::PersistentVerify
                | StorageTestMode::VfsWrite
                | StorageTestMode::VfsVerify
        )
    }) && !system_volume_found
    {
        kprintln!("Storage test: labelled system volume unavailable");
        finish_storage_test(false);
    }
    if let Some(mode @ (StorageTestMode::VfsWrite | StorageTestMode::VfsVerify)) = storage_test_mode
    {
        let success = run_root_vfs_test(matches!(mode, StorageTestMode::VfsWrite));
        kprintln!(
            "Root VFS test: {} {}",
            if matches!(mode, StorageTestMode::VfsWrite) {
                "write"
            } else {
                "verify"
            },
            if success { "passed" } else { "failed" }
        );
        finish_storage_test(success);
    }
}

fn run_root_vfs_test(write: bool) -> bool {
    use nepos_kernel::storage::{Fat32VfsFilesystem, VfsFilesystem};
    const PAYLOAD: &[u8] = b"Phase 28 root VFS persisted across QEMU processes.";
    let Some(volume) = (unsafe { *core::ptr::addr_of!(SYSTEM_VOLUME) }) else {
        return false;
    };
    let mut device = RegisteredBlockAdapter {
        id: volume.device_id,
    };
    let mut filesystem = Fat32VfsFilesystem::new_bounded(
        &mut device,
        volume.device_id,
        volume.partition_lba,
        volume.partition_sectors,
    );
    if filesystem.mount(volume.device_id, false).is_err() {
        return false;
    }
    let path = "/Persistent long-name UTF-16 test 日本語.txt";
    if write {
        if filesystem.metadata(path).is_ok() && filesystem.remove(path).is_err() {
            return false;
        }
        if filesystem.create(path, None, false).is_err() {
            return false;
        }
        let Ok((handle, _)) = filesystem.open(path, true) else {
            return false;
        };
        let written = filesystem.write(handle, 0, PAYLOAD);
        let closed = filesystem.close(handle);
        if written != Ok(PAYLOAD.len()) || closed.is_err() || filesystem.flush().is_err() {
            return false;
        }
        true
    } else {
        let Ok((handle, metadata)) = filesystem.open(path, false) else {
            return false;
        };
        let mut output = [0u8; 128];
        let result = filesystem.read(handle, 0, &mut output);
        let close = filesystem.close(handle);
        result == Ok(PAYLOAD.len())
            && output[..PAYLOAD.len()] == *PAYLOAD
            && metadata.size == PAYLOAD.len() as u64
            && close.is_ok()
    }
}

const SYSTEM_VOLUME_LABEL: &[u8; 11] = b"NEPOS SYS  ";

struct RegisteredBlockAdapter {
    id: u32,
}

impl BlockDevice for RegisteredBlockAdapter {
    fn identify(&mut self) -> Result<StorageInfo, DeviceError> {
        // SAFETY: Persistent filesystem access is serialized on the BSP outside interrupt context.
        unsafe {
            (&*core::ptr::addr_of!(STORAGE_REGISTRY))
                .device(self.id)
                .filter(|device| device.status == nepos_kernel::storage::BlockDeviceStatus::Present)
                .map(|device| device.info)
                .ok_or(DeviceError::NotInitialized)
        }
    }

    fn read_blocks(&mut self, lba: u64, output: &mut [u8]) -> Result<(), DeviceError> {
        // SAFETY: Persistent filesystem access is serialized on the BSP outside interrupt context.
        unsafe {
            (&mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY))
                .read(self.id, lba, output)
                .map_err(map_registry_error)
        }
    }

    fn write_blocks(&mut self, lba: u64, input: &[u8]) -> Result<(), DeviceError> {
        // SAFETY: Persistent filesystem access is serialized on the BSP outside interrupt context.
        unsafe {
            (&mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY))
                .write(self.id, lba, input)
                .map_err(map_registry_error)
        }
    }

    fn flush(&mut self) -> Result<(), DeviceError> {
        // SAFETY: Persistent filesystem access is serialized on the BSP outside interrupt context.
        unsafe {
            (&mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY))
                .flush(self.id)
                .map_err(map_registry_error)
        }
    }
}

fn map_registry_error(error: nepos_kernel::storage::BlockRegistryError) -> DeviceError {
    use nepos_kernel::storage::BlockRegistryError;
    match error {
        BlockRegistryError::DeviceError(error) => error,
        BlockRegistryError::OutOfRange => DeviceError::OutOfRange,
        BlockRegistryError::InvalidBuffer => DeviceError::InvalidBuffer,
        BlockRegistryError::ReadOnly => DeviceError::IoFailure,
        BlockRegistryError::InvalidId
        | BlockRegistryError::DuplicateId
        | BlockRegistryError::CapacityReached
        | BlockRegistryError::NotFound => DeviceError::NotInitialized,
    }
}

fn discover_system_volume() -> bool {
    let devices = {
        // SAFETY: Storage registration has completed and no other caller mutates the registry.
        let registry = unsafe { &*core::ptr::addr_of!(STORAGE_REGISTRY) };
        let mut records = [None; STORAGE_DEVICE_LIMIT];
        for (index, record) in registry.devices().take(STORAGE_DEVICE_LIMIT).enumerate() {
            records[index] = Some(record);
        }
        records
    };
    for record in devices.into_iter().flatten() {
        if record.status != nepos_kernel::storage::BlockDeviceStatus::Present {
            continue;
        }
        let mut candidates = [None; 133];
        let mut candidate_count = 1usize;
        candidates[0] = Some((0, record.info.block_count));
        let mut mbr = [0u8; 512];
        // SAFETY: Access is serialized during hardware discovery.
        let read_mbr = unsafe {
            (&mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY)).read(record.id, 0, &mut mbr)
        };
        if read_mbr.is_ok() {
            if mbr_has_protective_gpt(&mbr) {
                if let Err(error) = append_gpt_partitions(
                    record.id,
                    record.info.block_count,
                    &mbr,
                    &mut candidates,
                    &mut candidate_count,
                ) {
                    kprintln!("storage: GPT partition table rejected: {:?}", error);
                }
            } else if let Ok(table) =
                PartitionTable::parse_mbr_bounded(&mbr, record.info.block_count)
            {
                for partition in table.partitions() {
                    if matches!(partition.kind, PartitionKind::Mbr(0x0b | 0x0c)) {
                        if candidate_count < candidates.len() {
                            candidates[candidate_count] =
                                Some((partition.start_lba, partition.lba_count));
                            candidate_count += 1;
                        }
                    }
                }
            }
        }
        for (partition_lba, partition_sectors) in
            candidates[..candidate_count].iter().flatten().copied()
        {
            let mut adapter = RegisteredBlockAdapter { id: record.id };
            if let Ok(volume) =
                Fat32Volume::mount_bounded(&mut adapter, partition_lba, partition_sectors, true)
            {
                if volume.volume_label() == SYSTEM_VOLUME_LABEL {
                    // SAFETY: One system volume is selected once, before runtime services start.
                    unsafe {
                        *core::ptr::addr_of_mut!(SYSTEM_VOLUME) = Some(SystemVolume {
                            device_id: record.id,
                            partition_lba,
                            partition_sectors,
                        });
                    }
                    let selected = SystemVolume {
                        device_id: record.id,
                        partition_lba,
                        partition_sectors,
                    };
                    match mount_persistent_root(selected) {
                        Ok(()) => kprintln!(
                            "storage: persistent FAT32 root mounted at / before service startup"
                        ),
                        Err(error) => kprintln!(
                            "storage: persistent root mount failed; initramfs recovery remains active: {:?}",
                            error
                        ),
                    }
                    kprintln!(
                        "storage: persistent NepOS system volume validated; device={} start_lba={}",
                        record.id,
                        partition_lba
                    );
                    return true;
                }
            }
        }
    }
    kprintln!("storage: no explicitly labelled NepOS system volume; persistence unavailable");
    false
}

fn mount_persistent_root(volume: SystemVolume) -> Result<(), nepos_kernel::storage::StorageError> {
    // SAFETY: Hardware discovery runs once on the BSP before services start. The adapter,
    // filesystem, and mount table are retained for the kernel lifetime and never relocated.
    unsafe {
        if *core::ptr::addr_of!(ROOT_VFS_MOUNTED) {
            return Err(nepos_kernel::storage::StorageError::MountExists);
        }
        let adapter_storage = &mut *core::ptr::addr_of_mut!(ROOT_VFS_ADAPTER);
        adapter_storage.write(RegisteredBlockAdapter {
            id: volume.device_id,
        });
        let adapter: &'static mut RegisteredBlockAdapter = &mut *adapter_storage.as_mut_ptr();
        let filesystem = Fat32VfsFilesystem::new_bounded(
            adapter,
            volume.device_id,
            volume.partition_lba,
            volume.partition_sectors,
        );
        let filesystem_storage = &mut *core::ptr::addr_of_mut!(ROOT_VFS_FILESYSTEM);
        filesystem_storage.write(filesystem);
        let filesystem: &'static mut Fat32VfsFilesystem<'static> =
            &mut *filesystem_storage.as_mut_ptr();
        let filesystem: &'static mut dyn VfsFilesystem = filesystem;
        (&mut *core::ptr::addr_of_mut!(ROOT_VFS_TABLE)).mount(
            "/",
            MountKind::Fat32,
            volume.device_id,
            false,
            filesystem,
        )?;
        *core::ptr::addr_of_mut!(ROOT_VFS_MOUNTED) = true;
    }
    Ok(())
}

pub fn root_filesystem_mounted() -> bool {
    // SAFETY: The flag is written once during hardware initialization before desktop startup.
    unsafe { *core::ptr::addr_of!(ROOT_VFS_MOUNTED) }
}

fn mbr_has_protective_gpt(mbr: &[u8; 512]) -> bool {
    mbr[510] == 0x55 && mbr[511] == 0xaa && (0..4).any(|index| mbr[446 + index * 16 + 4] == 0xee)
}

fn append_gpt_partitions(
    device_id: u32,
    block_count: u64,
    protective_mbr: &[u8; 512],
    candidates: &mut [Option<(u64, u64)>],
    candidate_count: &mut usize,
) -> Result<(), PartitionTableError> {
    let mut header = [0u8; 512];
    unsafe {
        (&mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY))
            .read(device_id, 1, &mut header)
            .map_err(|_| PartitionTableError::DeviceRead)?;
    }
    if &header[..8] != b"EFI PART" {
        return Err(PartitionTableError::InvalidGptHeader);
    }
    let entry_lba = u64::from_le_bytes(
        header[72..80]
            .try_into()
            .map_err(|_| PartitionTableError::InvalidGptHeader)?,
    );
    let entry_count = u32::from_le_bytes(
        header[80..84]
            .try_into()
            .map_err(|_| PartitionTableError::InvalidGptHeader)?,
    ) as usize;
    let entry_size = u32::from_le_bytes(
        header[84..88]
            .try_into()
            .map_err(|_| PartitionTableError::InvalidGptHeader)?,
    ) as usize;
    let entry_bytes = entry_count
        .checked_mul(entry_size)
        .filter(|_| (1..=128).contains(&entry_count) && entry_size == 128)
        .ok_or(PartitionTableError::InvalidGptHeader)?;
    let entry_sectors = entry_bytes.div_ceil(512);
    let mut entries = [0u8; 128 * 128];
    let mut sector = [0u8; 512];
    for index in 0..entry_sectors {
        let lba = entry_lba
            .checked_add(index as u64)
            .ok_or(PartitionTableError::InvalidGptHeader)?;
        unsafe {
            (&mut *core::ptr::addr_of_mut!(STORAGE_REGISTRY))
                .read(device_id, lba, &mut sector)
                .map_err(|_| PartitionTableError::DeviceRead)?;
        }
        let start = index * 512;
        let length = (entry_bytes - start).min(512);
        entries[start..start + length].copy_from_slice(&sector[..length]);
    }
    let table = match PartitionTable::parse_gpt_bounded(
        protective_mbr,
        &header,
        &entries[..entry_bytes],
        block_count,
    ) {
        Ok(table) => table,
        Err(error) => {
            kprintln!("storage: GPT validation failed: {:?}", error);
            return Err(PartitionTableError::InvalidTable);
        }
    };
    for partition in table.partitions() {
        if *candidate_count == candidates.len() {
            return Err(PartitionTableError::TooManyPartitions);
        }
        candidates[*candidate_count] = Some((partition.start_lba, partition.lba_count));
        *candidate_count += 1;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum PartitionTableError {
    DeviceRead,
    InvalidGptHeader,
    InvalidTable,
    TooManyPartitions,
}

pub fn persistent_test_mode() -> Option<bool> {
    // SAFETY: The startup test mode is immutable after hardware discovery.
    match unsafe { *core::ptr::addr_of!(STORAGE_TEST_MODE_ACTIVE) } {
        Some(StorageTestMode::PersistentWrite) => Some(true),
        Some(StorageTestMode::PersistentVerify) => Some(false),
        _ => None,
    }
}

pub fn finish_persistent_test(success: bool) -> ! {
    let phase = match unsafe { *core::ptr::addr_of!(STORAGE_TEST_MODE_ACTIVE) } {
        Some(StorageTestMode::PersistentWrite) => "state-write",
        Some(StorageTestMode::PersistentVerify) => "state-verify",
        _ => "state",
    };
    kprintln!(
        "Phase 7 test: {} {}",
        phase,
        if success { "passed" } else { "failed" }
    );
    finish_storage_test(success)
}

pub fn persistent_volume_available() -> bool {
    // SAFETY: This is an atomic copy of immutable discovery state after boot setup.
    unsafe { (*core::ptr::addr_of!(SYSTEM_VOLUME)).is_some() }
}

pub fn system_volume_partition_lba() -> Option<u64> {
    // SAFETY: The selected volume is immutable after one-time hardware discovery.
    unsafe {
        (*core::ptr::addr_of!(SYSTEM_VOLUME))
            .as_ref()
            .map(|volume| volume.partition_lba)
    }
}

pub fn registered_block_devices(
) -> [Option<nepos_kernel::storage::RegisteredBlockDevice>; STORAGE_DEVICE_LIMIT] {
    // SAFETY: Hardware discovery and registration finish before the desktop starts; snapshots
    // copy only bounded metadata and do not retain references to device drivers.
    unsafe {
        let registry = &*core::ptr::addr_of!(STORAGE_REGISTRY);
        let mut devices = [None; STORAGE_DEVICE_LIMIT];
        for (index, device) in registry.devices().take(STORAGE_DEVICE_LIMIT).enumerate() {
            devices[index] = Some(device);
        }
        devices
    }
}

pub fn load_persistent_state(
    output: &mut [u8],
) -> Result<Option<(u64, usize)>, PersistentStoreError> {
    with_system_volume(|volume| PersistentFileStore::load(volume, output))
}

pub fn save_persistent_state(payload: &[u8]) -> Result<u64, PersistentStoreError> {
    with_system_volume(|volume| PersistentFileStore::save(volume, payload))
}

fn with_system_volume<T>(
    operation: impl FnOnce(&mut Fat32Volume<'_>) -> Result<T, PersistentStoreError>,
) -> Result<T, PersistentStoreError> {
    // SAFETY: Calls are serialized on the BSP and never happen in interrupt context.
    let selected = unsafe { *core::ptr::addr_of!(SYSTEM_VOLUME) }
        .ok_or(PersistentStoreError::VolumeUnavailable)?;
    let mut adapter = RegisteredBlockAdapter {
        id: selected.device_id,
    };
    let mut volume = Fat32Volume::mount_bounded(
        &mut adapter,
        selected.partition_lba,
        selected.partition_sectors,
        false,
    )
    .map_err(PersistentStoreError::Filesystem)?;
    if volume.volume_label() != SYSTEM_VOLUME_LABEL {
        return Err(PersistentStoreError::VolumeUnavailable);
    }
    operation(&mut volume)
}
