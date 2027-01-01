use crate::{boot::BootInfo, kprintln};
use nepos_kernel::{
    acpi::{self, DirectMapReader},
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
    storage::{StorageController, StorageControllerKind},
};

pub fn report(boot_info: &BootInfo<'_>) {
    report_memory(boot_info);
    report_framebuffer(boot_info);
    report_acpi(boot_info);
    report_pci();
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

fn report_pci() {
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
                "storage: {:?} PCI {:02x}:{:02x}.{} {:04x}:{:04x}, status={:?}; no controller driver or sector I/O active",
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
                "storage config: PCI {:02x}:{:02x}.{} BAR{}={:?}, bus-master-enabled={}, IRQ line={:?} pin={:?} MSI={} MSI-X={}; BAR size and DMA mapping unavailable",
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
                        "VirtIO PCI regions: common={:?}, notify={:?}, ISR={:?}, device={:?}, PCI-config={:?}; discovery only, no BAR mapped or driver initialized",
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
        }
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
