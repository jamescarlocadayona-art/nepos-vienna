use crate::pci::PciDevice;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkHardwareKind {
    IntelEthernet,
    RealtekEthernet,
    VirtioEthernet,
    AmdEthernet,
    EthernetController,
    WirelessController,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HardwareDriverStatus {
    ImplementedAndTested,
    ImplementedUntested,
    ArchitecturePrepared,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkSpeed {
    Unknown,
    Mbps10,
    Mbps100,
    Mbps1000,
    Mbps2500,
    Mbps5000,
    Mbps10000,
}

impl LinkSpeed {
    pub const fn mbps(self) -> Option<u32> {
        match self {
            Self::Mbps10 => Some(10),
            Self::Mbps100 => Some(100),
            Self::Mbps1000 => Some(1000),
            Self::Mbps2500 => Some(2500),
            Self::Mbps5000 => Some(5000),
            Self::Mbps10000 => Some(10000),
            Self::Unknown => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkDuplex {
    Unknown,
    Half,
    Full,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EthernetLinkStatus {
    pub up: bool,
    pub speed: LinkSpeed,
    pub duplex: LinkDuplex,
    pub auto_negotiation: Option<bool>,
    pub mtu: u16,
}

impl EthernetLinkStatus {
    pub const fn unknown() -> Self {
        Self {
            up: false,
            speed: LinkSpeed::Unknown,
            duplex: LinkDuplex::Unknown,
            auto_negotiation: None,
            mtu: 1500,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciEthernetIdentity {
    pub vendor_id: u16,
    pub device_id: u16,
    pub class_code: u8,
    pub subclass: u8,
    pub programming_interface: u8,
    pub kind: NetworkHardwareKind,
    pub status: HardwareDriverStatus,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl PciEthernetIdentity {
    pub fn from_pci(device: &PciDevice) -> Option<Self> {
        let kind = match device.vendor_id {
            0x8086 if device.class_code == 0x02 => NetworkHardwareKind::IntelEthernet,
            0x10ec if device.class_code == 0x02 => NetworkHardwareKind::RealtekEthernet,
            0x1af4 if device.class_code == 0x02 => NetworkHardwareKind::VirtioEthernet,
            0x1022 if device.class_code == 0x02 => NetworkHardwareKind::AmdEthernet,
            _ if device.class_code == 0x02 && device.subclass == 0x00 => {
                NetworkHardwareKind::EthernetController
            }
            _ if device.class_code == 0x02 && device.subclass == 0x80 => {
                NetworkHardwareKind::WirelessController
            }
            _ => return None,
        };
        Some(Self {
            vendor_id: device.vendor_id,
            device_id: device.device_id,
            class_code: device.class_code,
            subclass: device.subclass,
            programming_interface: device.programming_interface,
            kind,
            status: HardwareDriverStatus::ArchitecturePrepared,
            bus: device.address.bus,
            device: device.address.device,
            function: device.address.function,
        })
    }
}

pub struct HardwareCompatibilityRegistry<const LIMIT: usize> {
    entries: [Option<PciEthernetIdentity>; LIMIT],
    count: usize,
}

impl<const LIMIT: usize> HardwareCompatibilityRegistry<LIMIT> {
    pub const fn new() -> Self {
        Self {
            entries: [None; LIMIT],
            count: 0,
        }
    }

    pub fn register_pci(&mut self, device: &PciDevice) -> Option<PciEthernetIdentity> {
        let identity = PciEthernetIdentity::from_pci(device)?;
        if self.count < LIMIT {
            self.entries[self.count] = Some(identity);
            self.count += 1;
        }
        Some(identity)
    }

    pub fn entries(&self) -> impl Iterator<Item = PciEthernetIdentity> + '_ {
        self.entries[..self.count].iter().flatten().copied()
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn jandy_status() -> HardwareDriverStatus {
        HardwareDriverStatus::Unsupported
    }

    pub fn ruijie_status() -> HardwareDriverStatus {
        HardwareDriverStatus::ArchitecturePrepared
    }

    pub fn reyee_status() -> HardwareDriverStatus {
        HardwareDriverStatus::ArchitecturePrepared
    }
}

impl<const LIMIT: usize> Default for HardwareCompatibilityRegistry<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pci::PciAddress;

    fn pci(vendor: u16, device: u16, class: u8, subclass: u8) -> PciDevice {
        PciDevice {
            address: PciAddress {
                segment: 0,
                bus: 1,
                device: 2,
                function: 3,
            },
            vendor_id: vendor,
            device_id: device,
            class_code: class,
            subclass,
            programming_interface: 0,
            revision: 1,
            header_type: 0,
        }
    }

    #[test]
    fn identifies_known_pci_vendor_classes_without_driver_claims() {
        let mut registry = HardwareCompatibilityRegistry::<4>::new();
        let intel = registry
            .register_pci(&pci(0x8086, 0x100e, 0x02, 0x00))
            .unwrap();
        assert_eq!(intel.kind, NetworkHardwareKind::IntelEthernet);
        assert_eq!(intel.status, HardwareDriverStatus::ArchitecturePrepared);

        let realtek = registry
            .register_pci(&pci(0x10ec, 0x8168, 0x02, 0x00))
            .unwrap();
        assert_eq!(realtek.kind, NetworkHardwareKind::RealtekEthernet);
        assert_eq!(registry.count(), 2);
    }

    #[test]
    fn ignores_non_network_devices_and_preserves_product_status() {
        let mut registry = HardwareCompatibilityRegistry::<4>::new();
        assert_eq!(registry.register_pci(&pci(0x1234, 0x5678, 0x03, 0)), None);
        assert_eq!(
            HardwareCompatibilityRegistry::<4>::jandy_status(),
            HardwareDriverStatus::Unsupported
        );
        assert_eq!(
            HardwareCompatibilityRegistry::<4>::ruijie_status(),
            HardwareDriverStatus::ArchitecturePrepared
        );
    }

    #[test]
    fn link_speed_reports_explicit_values() {
        assert_eq!(LinkSpeed::Mbps100.mbps(), Some(100));
        assert_eq!(LinkSpeed::Mbps1000.mbps(), Some(1000));
        assert_eq!(LinkSpeed::Unknown.mbps(), None);
        assert!(!EthernetLinkStatus::unknown().up);
    }
}
