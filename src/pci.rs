#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciAddress {
    pub segment: u16,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciDevice {
    pub address: PciAddress,
    pub vendor_id: u16,
    pub device_id: u16,
    pub class_code: u8,
    pub subclass: u8,
    pub programming_interface: u8,
    pub revision: u8,
    pub header_type: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PciError {
    InvalidDeviceNumber,
    InvalidFunctionNumber,
    InvalidRegisterOffset,
    InvalidBar,
    InvalidCapabilityList,
    UnsupportedSegment,
    MmioAccessFailed,
}

pub trait ConfigAccess {
    fn read_u32(&mut self, address: PciAddress, offset: u16) -> Result<u32, PciError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PciBarKind {
    Io,
    Memory32,
    Memory64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciBar {
    pub index: u8,
    pub kind: PciBarKind,
    pub base: u64,
    pub prefetchable: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PciCapabilities {
    pub bus_master_enabled: bool,
    pub interrupt_line: Option<u8>,
    pub interrupt_pin: Option<u8>,
    pub msi: bool,
    pub msix: bool,
}

pub fn read_bar<A: ConfigAccess>(
    access: &mut A,
    device: &PciDevice,
    index: u8,
) -> Result<Option<PciBar>, PciError> {
    let bar_count = match device.header_type & 0x7f {
        0x00 => 6,
        0x01 => 2,
        0x02 => 1,
        _ => return Err(PciError::InvalidBar),
    };
    if index >= bar_count {
        return Err(PciError::InvalidBar);
    }

    let offset = 0x10 + index as u16 * 4;
    let low = access.read_u32(device.address, offset)?;
    if low == 0 || low == u32::MAX {
        return Ok(None);
    }
    if low & 1 != 0 {
        let base = (low & !0x03) as u64;
        return Ok((base != 0).then_some(PciBar {
            index,
            kind: PciBarKind::Io,
            base,
            prefetchable: false,
        }));
    }

    let memory_type = (low >> 1) & 0x03;
    let prefetchable = low & 0x08 != 0;
    let (kind, base) = match memory_type {
        0 => (PciBarKind::Memory32, (low & !0x0f) as u64),
        2 if index + 1 < bar_count => {
            let high = access.read_u32(device.address, offset + 4)?;
            (
                PciBarKind::Memory64,
                ((high as u64) << 32) | (low & !0x0f) as u64,
            )
        }
        _ => return Err(PciError::InvalidBar),
    };
    Ok((base != 0).then_some(PciBar {
        index,
        kind,
        base,
        prefetchable,
    }))
}

pub fn read_capabilities<A: ConfigAccess>(
    access: &mut A,
    device: &PciDevice,
) -> Result<PciCapabilities, PciError> {
    let command_status = access.read_u32(device.address, 0x04)?;
    let interrupt = access.read_u32(device.address, 0x3c)?;
    let interrupt_line = (interrupt as u8 != 0xff).then_some(interrupt as u8);
    let pin = (interrupt >> 8) as u8;
    let interrupt_pin = (1..=4).contains(&pin).then_some(pin);
    let mut capabilities = PciCapabilities {
        bus_master_enabled: command_status & (1 << 2) != 0,
        interrupt_line,
        interrupt_pin,
        ..PciCapabilities::default()
    };
    if (command_status >> 16) & (1 << 4) == 0 {
        return Ok(capabilities);
    }

    let pointer_register = match device.header_type & 0x7f {
        0x00 | 0x01 => 0x34,
        _ => return Err(PciError::InvalidCapabilityList),
    };
    let mut pointer = access.read_u32(device.address, pointer_register)? as u8;
    let mut visited = [false; 256];
    for _ in 0..48 {
        if pointer == 0 {
            return Ok(capabilities);
        }
        if !(0x40..=0xfc).contains(&pointer) || pointer % 4 != 0 || visited[pointer as usize] {
            return Err(PciError::InvalidCapabilityList);
        }
        visited[pointer as usize] = true;
        let capability = access.read_u32(device.address, pointer as u16)?;
        match capability as u8 {
            0x05 => capabilities.msi = true,
            0x11 => capabilities.msix = true,
            _ => {}
        }
        pointer = (capability >> 8) as u8;
    }
    if pointer != 0 {
        return Err(PciError::InvalidCapabilityList);
    }
    Ok(capabilities)
}

pub fn enumerate<A, F>(access: &mut A, mut visit: F) -> Result<usize, PciError>
where
    A: ConfigAccess,
    F: FnMut(PciDevice),
{
    let mut found = 0usize;
    for bus in 0..=u8::MAX {
        for device in 0..32u8 {
            let address = PciAddress {
                segment: 0,
                bus,
                device,
                function: 0,
            };
            let Some((function0, multifunction)) = read_function(access, address)? else {
                continue;
            };
            visit(function0);
            found += 1;
            if multifunction {
                for function in 1..8u8 {
                    let function_address = PciAddress {
                        function,
                        ..address
                    };
                    if let Some((device, _)) = read_function(access, function_address)? {
                        visit(device);
                        found += 1;
                    }
                }
            }
        }
    }
    Ok(found)
}

fn read_function<A: ConfigAccess>(
    access: &mut A,
    address: PciAddress,
) -> Result<Option<(PciDevice, bool)>, PciError> {
    let identity = access.read_u32(address, 0x00)?;
    let vendor_id = identity as u16;
    if vendor_id == u16::MAX {
        return Ok(None);
    }
    let class = access.read_u32(address, 0x08)?;
    let header = access.read_u32(address, 0x0c)?;
    Ok(Some((
        PciDevice {
            address,
            vendor_id,
            device_id: (identity >> 16) as u16,
            class_code: (class >> 24) as u8,
            subclass: (class >> 16) as u8,
            programming_interface: (class >> 8) as u8,
            revision: class as u8,
            header_type: (header >> 16) as u8,
        },
        header & (1 << 23) != 0,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeConfig;

    impl ConfigAccess for FakeConfig {
        fn read_u32(&mut self, address: PciAddress, offset: u16) -> Result<u32, PciError> {
            if address.bus != 0 || address.device != 1 || address.function > 1 {
                return Ok(u32::MAX);
            }
            match offset {
                0x00 => Ok((0x5678u32 << 16) | (0x1234 + address.function as u16) as u32),
                0x08 => Ok(0x0300_0001),
                0x0c if address.function == 0 => Ok(0x0080_0000),
                0x0c => Ok(0),
                _ => Err(PciError::InvalidRegisterOffset),
            }
        }
    }

    #[test]
    fn enumerates_multifunction_devices_and_decodes_identity() {
        let mut config = FakeConfig;
        let mut found = [None; 2];
        let mut index = 0;
        let count = enumerate(&mut config, |device| {
            found[index] = Some(device);
            index += 1;
        })
        .unwrap();
        assert_eq!(count, 2);
        assert_eq!(found[0].unwrap().vendor_id, 0x1234);
        assert_eq!(found[1].unwrap().address.function, 1);
        assert_eq!(found[0].unwrap().class_code, 3);
        assert_eq!(found[0].unwrap().subclass, 0);
        assert_eq!(found[0].unwrap().programming_interface, 0);
        assert_eq!(found[0].unwrap().device_id, 0x5678);
    }

    struct ProbeConfig {
        registers: [(u16, u32); 8],
    }

    impl ConfigAccess for ProbeConfig {
        fn read_u32(&mut self, _address: PciAddress, offset: u16) -> Result<u32, PciError> {
            self.registers
                .iter()
                .find_map(|(register, value)| (*register == offset).then_some(*value))
                .ok_or(PciError::InvalidRegisterOffset)
        }
    }

    fn probe_device() -> PciDevice {
        PciDevice {
            address: PciAddress {
                segment: 0,
                bus: 0,
                device: 1,
                function: 0,
            },
            vendor_id: 0x8086,
            device_id: 0x2922,
            class_code: 0x01,
            subclass: 0x06,
            programming_interface: 0x01,
            revision: 1,
            header_type: 0,
        }
    }

    #[test]
    fn decodes_io_memory_and_64_bit_bars_without_writing_configuration_space() {
        let mut config = ProbeConfig {
            registers: [
                (0x10, 0xc001),
                (0x14, 0xfebc_0008),
                (0x18, 0x0000_0004),
                (0x1c, 0x0000_0012),
                (0x20, 0),
                (0x24, 0xfebf_0000),
                (0, 0),
                (0, 0),
            ],
        };
        assert_eq!(
            read_bar(&mut config, &probe_device(), 0).unwrap(),
            Some(PciBar {
                index: 0,
                kind: PciBarKind::Io,
                base: 0xc000,
                prefetchable: false,
            })
        );
        assert_eq!(
            read_bar(&mut config, &probe_device(), 1).unwrap(),
            Some(PciBar {
                index: 1,
                kind: PciBarKind::Memory32,
                base: 0xfebc_0000,
                prefetchable: true,
            })
        );
        assert_eq!(
            read_bar(&mut config, &probe_device(), 2).unwrap(),
            Some(PciBar {
                index: 2,
                kind: PciBarKind::Memory64,
                base: 0x12_0000_0000,
                prefetchable: false,
            })
        );
        assert_eq!(read_bar(&mut config, &probe_device(), 4), Ok(None));
        assert_eq!(
            read_bar(&mut config, &probe_device(), 6),
            Err(PciError::InvalidBar)
        );
    }

    #[test]
    fn detects_pci_bus_master_and_interrupt_capability_flags() {
        let mut config = ProbeConfig {
            registers: [
                (0x04, (1 << 20) | (1 << 2)),
                (0x34, 0x40),
                (0x40, 0x4805),
                (0x48, 0x0011),
                (0x3c, 0x0000_010b),
                (0, 0),
                (0, 0),
                (0, 0),
            ],
        };
        assert_eq!(
            read_capabilities(&mut config, &probe_device()),
            Ok(PciCapabilities {
                bus_master_enabled: true,
                interrupt_line: Some(0x0b),
                interrupt_pin: Some(1),
                msi: true,
                msix: true,
            })
        );
    }

    #[test]
    fn rejects_cyclic_pci_capability_lists() {
        let mut config = ProbeConfig {
            registers: [
                (0x04, 1 << 20),
                (0x34, 0x40),
                (0x40, 0x4005),
                (0x3c, 0x0000_010b),
                (0, 0),
                (0, 0),
                (0, 0),
                (0, 0),
            ],
        };
        assert_eq!(
            read_capabilities(&mut config, &probe_device()),
            Err(PciError::InvalidCapabilityList)
        );
    }
}
