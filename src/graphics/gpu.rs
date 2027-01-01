use crate::pci::PciDevice;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GpuVendor {
    Intel,
    Amd,
    Nvidia,
    Virtio,
    Qemu,
    Vmware,
    VirtualBox,
    RedHat,
    Other,
}

impl GpuVendor {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Intel => "Intel",
            Self::Amd => "AMD",
            Self::Nvidia => "NVIDIA",
            Self::Virtio => "VirtIO",
            Self::Qemu => "QEMU",
            Self::Vmware => "VMware",
            Self::VirtualBox => "VirtualBox",
            Self::RedHat => "Red Hat",
            Self::Other => "Other vendor",
        }
    }

    const fn from_pci_vendor(vendor_id: u16) -> Self {
        match vendor_id {
            0x8086 => Self::Intel,
            0x1002 => Self::Amd,
            0x10de => Self::Nvidia,
            0x1af4 => Self::Virtio,
            0x1234 => Self::Qemu,
            0x15ad => Self::Vmware,
            0x80ee => Self::VirtualBox,
            0x1b36 => Self::RedHat,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisplayControllerKind {
    VgaCompatible,
    Xga,
    ThreeDimensional,
    Other,
}

impl DisplayControllerKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::VgaCompatible => "VGA-compatible",
            Self::Xga => "XGA",
            Self::ThreeDimensional => "3D",
            Self::Other => "other display controller",
        }
    }

    const fn from_pci_subclass(subclass: u8) -> Self {
        match subclass {
            0x00 => Self::VgaCompatible,
            0x01 => Self::Xga,
            0x02 => Self::ThreeDimensional,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GpuAdapterInfo {
    pub vendor: GpuVendor,
    pub vendor_id: u16,
    pub device_id: u16,
    pub controller: DisplayControllerKind,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub vram_bytes: Option<u64>,
    pub display_outputs: Option<u8>,
}

impl GpuAdapterInfo {
    pub fn from_pci(device: &PciDevice) -> Option<Self> {
        if device.class_code != 0x03 {
            return None;
        }
        Some(Self {
            vendor: GpuVendor::from_pci_vendor(device.vendor_id),
            vendor_id: device.vendor_id,
            device_id: device.device_id,
            controller: DisplayControllerKind::from_pci_subclass(device.subclass),
            bus: device.address.bus,
            device: device.address.device,
            function: device.address.function,
            vram_bytes: None,
            display_outputs: None,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GpuInventoryError {
    Full,
}

pub struct GpuInventory<const LIMIT: usize> {
    entries: [Option<GpuAdapterInfo>; LIMIT],
    count: usize,
}

impl<const LIMIT: usize> GpuInventory<LIMIT> {
    pub const fn new() -> Self {
        Self {
            entries: [None; LIMIT],
            count: 0,
        }
    }

    pub fn register_pci(
        &mut self,
        device: &PciDevice,
    ) -> Result<Option<GpuAdapterInfo>, GpuInventoryError> {
        let Some(adapter) = GpuAdapterInfo::from_pci(device) else {
            return Ok(None);
        };
        if self.count == LIMIT {
            return Err(GpuInventoryError::Full);
        }
        self.entries[self.count] = Some(adapter);
        self.count += 1;
        Ok(Some(adapter))
    }

    pub fn entries(&self) -> impl Iterator<Item = GpuAdapterInfo> + '_ {
        self.entries[..self.count].iter().flatten().copied()
    }

    pub const fn count(&self) -> usize {
        self.count
    }
}

impl<const LIMIT: usize> Default for GpuInventory<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pci::PciAddress;

    fn pci(vendor_id: u16, device_id: u16, class_code: u8, subclass: u8) -> PciDevice {
        PciDevice {
            address: PciAddress {
                segment: 0,
                bus: 2,
                device: 3,
                function: 1,
            },
            vendor_id,
            device_id,
            class_code,
            subclass,
            programming_interface: 0,
            revision: 1,
            header_type: 0,
        }
    }

    #[test]
    fn identifies_gpu_vendors_and_controller_classes_without_claiming_driver_support() {
        let cases = [
            (0x8086, GpuVendor::Intel),
            (0x1002, GpuVendor::Amd),
            (0x10de, GpuVendor::Nvidia),
            (0x1af4, GpuVendor::Virtio),
            (0x1234, GpuVendor::Qemu),
            (0x15ad, GpuVendor::Vmware),
            (0x80ee, GpuVendor::VirtualBox),
            (0x1b36, GpuVendor::RedHat),
            (0xabcd, GpuVendor::Other),
        ];
        let mut inventory = GpuInventory::<9>::new();
        for (vendor_id, expected_vendor) in cases {
            let adapter = inventory
                .register_pci(&pci(vendor_id, 0x5678, 0x03, 0x02))
                .unwrap()
                .unwrap();
            assert_eq!(adapter.vendor, expected_vendor);
            assert_eq!(adapter.controller, DisplayControllerKind::ThreeDimensional);
            assert_eq!(adapter.vram_bytes, None);
            assert_eq!(adapter.display_outputs, None);
            assert_eq!((adapter.bus, adapter.device, adapter.function), (2, 3, 1));
        }
        assert_eq!(inventory.count(), 9);
    }

    #[test]
    fn ignores_non_display_devices_and_reports_inventory_capacity() {
        let mut inventory = GpuInventory::<1>::new();
        assert_eq!(inventory.register_pci(&pci(0x8086, 1, 0x02, 0)), Ok(None));
        assert!(inventory
            .register_pci(&pci(0x8086, 2, 0x03, 0))
            .unwrap()
            .is_some());
        assert_eq!(
            inventory.register_pci(&pci(0x10de, 3, 0x03, 0)),
            Err(GpuInventoryError::Full)
        );
        assert_eq!(inventory.count(), 1);
    }
}
