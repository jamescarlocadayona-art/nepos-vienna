use crate::pci::PciDevice;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageControllerKind {
    IdeCompatible,
    Ahci,
    Nvme,
    VirtioBlock,
    UsbHost(UsbHostControllerKind),
    OtherStorageController,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UsbHostControllerKind {
    Uhci,
    Ohci,
    Ehci,
    Xhci,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageControllerStatus {
    Detected,
    DriverUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageController {
    pub kind: StorageControllerKind,
    pub status: StorageControllerStatus,
    pub vendor_id: u16,
    pub device_id: u16,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl StorageController {
    pub fn from_pci(device: &PciDevice) -> Option<Self> {
        let kind = match (
            device.class_code,
            device.subclass,
            device.programming_interface,
        ) {
            (0x01, 0x01, _) => StorageControllerKind::IdeCompatible,
            (0x01, 0x06, 0x01) => StorageControllerKind::Ahci,
            (0x01, 0x08, 0x02) => StorageControllerKind::Nvme,
            (0x01, 0x00, _) if device.vendor_id == 0x1af4 => StorageControllerKind::VirtioBlock,
            (0x01, _, _) => StorageControllerKind::OtherStorageController,
            (0x0c, 0x03, 0x00) => StorageControllerKind::UsbHost(UsbHostControllerKind::Uhci),
            (0x0c, 0x03, 0x10) => StorageControllerKind::UsbHost(UsbHostControllerKind::Ohci),
            (0x0c, 0x03, 0x20) => StorageControllerKind::UsbHost(UsbHostControllerKind::Ehci),
            (0x0c, 0x03, 0x30) => StorageControllerKind::UsbHost(UsbHostControllerKind::Xhci),
            _ => return None,
        };
        Some(Self {
            kind,
            status: StorageControllerStatus::DriverUnavailable,
            vendor_id: device.vendor_id,
            device_id: device.device_id,
            bus: device.address.bus,
            device: device.address.device,
            function: device.address.function,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pci::PciAddress;

    fn device(class: u8, subclass: u8, programming: u8) -> PciDevice {
        PciDevice {
            address: PciAddress {
                segment: 0,
                bus: 1,
                device: 2,
                function: 3,
            },
            vendor_id: 0x1234,
            device_id: 0x5678,
            class_code: class,
            subclass,
            programming_interface: programming,
            revision: 1,
            header_type: 0,
        }
    }

    #[test]
    fn identifies_storage_and_usb_host_classes_without_claiming_drivers() {
        assert_eq!(
            StorageController::from_pci(&device(0x01, 0x06, 0x01))
                .unwrap()
                .kind,
            StorageControllerKind::Ahci
        );
        assert_eq!(
            StorageController::from_pci(&device(0x01, 0x08, 0x02))
                .unwrap()
                .status,
            StorageControllerStatus::DriverUnavailable
        );
        assert_eq!(
            StorageController::from_pci(&device(0x0c, 0x03, 0x30))
                .unwrap()
                .kind,
            StorageControllerKind::UsbHost(UsbHostControllerKind::Xhci)
        );
        assert_eq!(
            StorageController::from_pci(&device(0x0c, 0x03, 0x20))
                .unwrap()
                .kind,
            StorageControllerKind::UsbHost(UsbHostControllerKind::Ehci)
        );
        let mut virtio = device(0x01, 0x00, 0);
        virtio.vendor_id = 0x1af4;
        assert_eq!(
            StorageController::from_pci(&virtio).unwrap().kind,
            StorageControllerKind::VirtioBlock
        );
        assert_eq!(StorageController::from_pci(&device(0x02, 0x00, 0)), None);
    }

    #[test]
    fn does_not_misidentify_usb_host_controllers_as_mass_storage_devices() {
        assert_eq!(
            StorageController::from_pci(&device(0x0c, 0x03, 0x30))
                .unwrap()
                .kind,
            StorageControllerKind::UsbHost(UsbHostControllerKind::Xhci)
        );
        assert_eq!(
            StorageController::from_pci(&device(0x01, 0x06, 0x00))
                .unwrap()
                .kind,
            StorageControllerKind::OtherStorageController
        );
    }
}
