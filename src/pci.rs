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
    UnsupportedSegment,
    MmioAccessFailed,
}

pub trait ConfigAccess {
    fn read_u32(&mut self, address: PciAddress, offset: u16) -> Result<u32, PciError>;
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
}
