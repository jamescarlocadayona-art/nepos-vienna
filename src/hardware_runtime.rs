use crate::{boot::BootInfo, kprintln};
use nepos_kernel::{
    acpi::{self, DirectMapReader},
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
        BlockDeviceRegistry, Fat32Error, Fat32Volume, PartitionKind, PartitionTable,
        StorageController, StorageControllerKind,
    },
};

use crate::drivers::{ahci::AhciBlockDevice, virtio_block::VirtioBlockDevice};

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
    }
    kprintln!("AHCI test: FAT32 operations passed");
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
    let Some(rsdp_physical) = rsdp_virtual.checked_sub(hhdm_offset) else {
        kprintln!("ACPI: RSDP address is outside the HHDM");
        return;
    };
    let reader = DirectMapReader::new(hhdm_offset, boot_info.memory_map);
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
                        if let Some(mode) =
                            storage_test_mode.filter(|mode| *mode != StorageTestMode::Recovery)
                        {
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
                        if let Some(mode) = storage_test_mode {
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
    }
    if storage_test_mode.is_some() {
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
}
