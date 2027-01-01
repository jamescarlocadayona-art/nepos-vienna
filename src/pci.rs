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
    WriteUnsupported,
    InvalidCapabilityList,
    InvalidVirtioCapabilityLength,
    InvalidVirtioRegion,
    DuplicateVirtioRegion,
    UnsupportedSegment,
    MmioAccessFailed,
}

pub trait ConfigAccess {
    fn read_u32(&mut self, address: PciAddress, offset: u16) -> Result<u32, PciError>;

    fn write_u32(
        &mut self,
        _address: PciAddress,
        _offset: u16,
        _value: u32,
    ) -> Result<(), PciError> {
        Err(PciError::WriteUnsupported)
    }

    fn write_command(&mut self, _address: PciAddress, _command: u16) -> Result<(), PciError> {
        Err(PciError::WriteUnsupported)
    }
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SizedPciBar {
    pub bar: PciBar,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PciCapabilities {
    pub bus_master_enabled: bool,
    pub interrupt_line: Option<u8>,
    pub interrupt_pin: Option<u8>,
    pub msi: bool,
    pub msix: bool,
    pub msi_offset: Option<u16>,
    pub msix_offset: Option<u16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VirtioPciRegion {
    pub bar: u8,
    pub offset: u32,
    pub length: u32,
    pub notify_multiplier: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VirtioPciCapabilities {
    pub common: Option<VirtioPciRegion>,
    pub notify: Option<VirtioPciRegion>,
    pub isr: Option<VirtioPciRegion>,
    pub device: Option<VirtioPciRegion>,
    pub pci_config: Option<VirtioPciRegion>,
}

pub fn read_virtio_pci_capabilities<A: ConfigAccess>(
    access: &mut A,
    device: &PciDevice,
) -> Result<Option<VirtioPciCapabilities>, PciError> {
    let command_status = access.read_u32(device.address, 0x04)?;
    if (command_status >> 16) & (1 << 4) == 0 {
        return Ok(None);
    }
    if device.header_type & 0x7f != 0 {
        return Err(PciError::InvalidCapabilityList);
    }

    let mut pointer = access.read_u32(device.address, 0x34)? as u8;
    let mut visited = [false; 256];
    let mut result = VirtioPciCapabilities::default();
    let mut found = false;
    for _ in 0..48 {
        if pointer == 0 {
            return Ok(found.then_some(result));
        }
        if !(0x40..=0xfc).contains(&pointer) || pointer % 4 != 0 || visited[pointer as usize] {
            return Err(PciError::InvalidCapabilityList);
        }
        visited[pointer as usize] = true;
        let header = access.read_u32(device.address, pointer as u16)?;
        let next = (header >> 8) as u8;
        if header as u8 == 0x09 {
            let capability_length = ((header >> 16) & 0xff) as u8;
            let region_kind = (header >> 24) as u8;
            if capability_length < 16
                || (pointer as u16)
                    .checked_add(capability_length as u16)
                    .is_none_or(|end| end > 0x100)
            {
                return Err(PciError::InvalidVirtioCapabilityLength);
            }
            if (1..=5).contains(&region_kind) {
                let bar = access.read_u32(device.address, pointer as u16 + 4)? as u8;
                let offset = access.read_u32(device.address, pointer as u16 + 8)?;
                let length = access.read_u32(device.address, pointer as u16 + 12)?;
                if bar >= 6
                    || (length == 0 && region_kind != 5)
                    || offset.checked_add(length).is_none()
                {
                    return Err(PciError::InvalidVirtioRegion);
                }
                if region_kind == 2 && capability_length < 20 {
                    return Err(PciError::InvalidVirtioCapabilityLength);
                }
                let notify_multiplier = if region_kind == 2 {
                    Some(access.read_u32(device.address, pointer as u16 + 16)?)
                } else {
                    None
                };
                let region = VirtioPciRegion {
                    bar,
                    offset,
                    length,
                    notify_multiplier,
                };
                let slot = match region_kind {
                    1 => &mut result.common,
                    2 => &mut result.notify,
                    3 => &mut result.isr,
                    4 => &mut result.device,
                    5 => &mut result.pci_config,
                    _ => unreachable!(),
                };
                if slot.replace(region).is_some() {
                    return Err(PciError::DuplicateVirtioRegion);
                }
                found = true;
            }
        }
        pointer = next;
    }
    if pointer != 0 {
        return Err(PciError::InvalidCapabilityList);
    }
    Ok(found.then_some(result))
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

pub fn probe_bar_size<A: ConfigAccess>(
    access: &mut A,
    device: &PciDevice,
    index: u8,
) -> Result<Option<SizedPciBar>, PciError> {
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
    if index > 0 {
        let previous = access.read_u32(device.address, offset - 4)?;
        if previous & 1 == 0 && (previous >> 1) & 3 == 2 {
            return Err(PciError::InvalidBar);
        }
    }
    let original_low = access.read_u32(device.address, offset)?;
    if original_low == 0 || original_low == u32::MAX {
        return Ok(None);
    }
    let io_bar = original_low & 1 != 0;
    let memory_type = (original_low >> 1) & 3;
    if !io_bar && matches!(memory_type, 1 | 3) {
        return Err(PciError::InvalidBar);
    }
    let wide = !io_bar && memory_type == 2;
    if wide && index + 1 >= bar_count {
        return Err(PciError::InvalidBar);
    }
    let original_high = if wide {
        Some(access.read_u32(device.address, offset + 4)?)
    } else {
        None
    };
    let base_bar = read_bar(access, device, index)?.ok_or(PciError::InvalidBar)?;
    let command = access.read_u32(device.address, 0x04)? as u16;

    let sizing = (|| {
        access.write_command(device.address, command & !0x7)?;
        access.write_u32(device.address, offset, u32::MAX)?;
        if wide {
            access.write_u32(device.address, offset + 4, u32::MAX)?;
        }
        let mask_low = access.read_u32(device.address, offset)?;
        let mask_high = if wide {
            access.read_u32(device.address, offset + 4)?
        } else {
            0
        };
        let size = if io_bar {
            let mask = mask_low & !0x3;
            u64::from((!mask).wrapping_add(1))
        } else if wide {
            let mask = (u64::from(mask_high) << 32) | u64::from(mask_low & !0xf);
            mask.wrapping_neg()
        } else {
            let mask = mask_low & !0xf;
            u64::from((!mask).wrapping_add(1))
        };
        if size < 4 || !size.is_power_of_two() || base_bar.base % size != 0 {
            return Err(PciError::InvalidBar);
        }
        Ok(Some(SizedPciBar {
            bar: base_bar,
            size,
        }))
    })();

    let restore_high = match original_high {
        Some(value) => access.write_u32(device.address, offset + 4, value),
        None => Ok(()),
    };
    let restore_low = access.write_u32(device.address, offset, original_low);
    let restore_command = access.write_command(device.address, command);
    let restore_high_error = restore_high.err();
    let restore_low_error = restore_low.err();
    let restore_command_error = restore_command.err();
    if let Some(error) = restore_high_error
        .or(restore_low_error)
        .or(restore_command_error)
    {
        return Err(error);
    }
    sizing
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
            0x05 => {
                capabilities.msi = true;
                capabilities.msi_offset = Some(pointer as u16);
            }
            0x11 => {
                capabilities.msix = true;
                capabilities.msix_offset = Some(pointer as u16);
            }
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

    struct VirtioCapabilityConfig {
        registers: [u32; 64],
    }

    impl VirtioCapabilityConfig {
        fn valid() -> Self {
            let mut config = Self { registers: [0; 64] };
            config.registers[0x04 / 4] = 1 << 20;
            config.registers[0x34 / 4] = 0x40;
            config.registers[0x40 / 4] = 0x09 | (0x50 << 8) | (16 << 16) | (1 << 24);
            config.registers[0x44 / 4] = 0;
            config.registers[0x48 / 4] = 0x1000;
            config.registers[0x4c / 4] = 0x100;
            config.registers[0x50 / 4] = 0x09 | (0x64 << 8) | (20 << 16) | (2 << 24);
            config.registers[0x54 / 4] = 0;
            config.registers[0x58 / 4] = 0x2000;
            config.registers[0x5c / 4] = 0x100;
            config.registers[0x60 / 4] = 4;
            config.registers[0x64 / 4] = 0x09 | (20 << 16) | (5 << 24);
            config.registers[0x68 / 4] = 0;
            config.registers[0x6c / 4] = 0;
            config
        }
    }

    impl ConfigAccess for VirtioCapabilityConfig {
        fn read_u32(&mut self, _address: PciAddress, offset: u16) -> Result<u32, PciError> {
            self.registers
                .get(offset as usize / 4)
                .copied()
                .ok_or(PciError::InvalidRegisterOffset)
        }
    }

    #[test]
    fn reads_modern_virtio_common_and_notify_regions() {
        let mut config = VirtioCapabilityConfig::valid();
        let device = PciDevice {
            address: PciAddress {
                segment: 0,
                bus: 0,
                device: 1,
                function: 0,
            },
            vendor_id: 0x1af4,
            device_id: 0x1042,
            class_code: 1,
            subclass: 0x80,
            programming_interface: 0,
            revision: 0,
            header_type: 0,
        };
        let capabilities = read_virtio_pci_capabilities(&mut config, &device)
            .unwrap()
            .unwrap();
        assert_eq!(
            capabilities.common,
            Some(VirtioPciRegion {
                bar: 0,
                offset: 0x1000,
                length: 0x100,
                notify_multiplier: None,
            })
        );
        assert_eq!(
            capabilities
                .notify
                .and_then(|region| region.notify_multiplier),
            Some(4)
        );
        assert_eq!(capabilities.notify.unwrap().offset, 0x2000);
        assert_eq!(capabilities.pci_config.unwrap().length, 0);
    }

    #[test]
    fn rejects_malformed_virtio_capability_ranges() {
        let mut config = VirtioCapabilityConfig::valid();
        config.registers[0x48 / 4] = u32::MAX;
        let device = PciDevice {
            address: PciAddress {
                segment: 0,
                bus: 0,
                device: 1,
                function: 0,
            },
            vendor_id: 0x1af4,
            device_id: 0x1042,
            class_code: 1,
            subclass: 0x80,
            programming_interface: 0,
            revision: 0,
            header_type: 0,
        };
        assert_eq!(
            read_virtio_pci_capabilities(&mut config, &device),
            Err(PciError::InvalidVirtioRegion)
        );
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

    struct BarSizingConfig {
        command: u16,
        low: u32,
        high: u32,
        mask_low: u32,
        mask_high: u32,
        sizing_low: bool,
        sizing_high: bool,
    }

    impl ConfigAccess for BarSizingConfig {
        fn read_u32(&mut self, _address: PciAddress, offset: u16) -> Result<u32, PciError> {
            Ok(match offset {
                0x04 => u32::from(self.command),
                0x10 if self.sizing_low => self.mask_low,
                0x10 => self.low,
                0x14 if self.sizing_high => self.mask_high,
                0x14 => self.high,
                _ => return Err(PciError::InvalidRegisterOffset),
            })
        }

        fn write_u32(
            &mut self,
            _address: PciAddress,
            offset: u16,
            value: u32,
        ) -> Result<(), PciError> {
            match offset {
                0x10 => self.sizing_low = value == u32::MAX,
                0x14 => self.sizing_high = value == u32::MAX,
                _ => return Err(PciError::InvalidRegisterOffset),
            }
            if offset == 0x10 && value != u32::MAX {
                self.low = value;
            }
            if offset == 0x14 && value != u32::MAX {
                self.high = value;
            }
            Ok(())
        }

        fn write_command(&mut self, _address: PciAddress, command: u16) -> Result<(), PciError> {
            self.command = command;
            Ok(())
        }
    }

    #[test]
    fn probes_and_restores_32_bit_bar_without_touching_other_registers() {
        let mut config = BarSizingConfig {
            command: 0x7,
            low: 0xfebc_0000,
            high: 0,
            mask_low: 0xffff_f000,
            mask_high: 0,
            sizing_low: false,
            sizing_high: false,
        };
        assert_eq!(
            probe_bar_size(&mut config, &probe_device(), 0).unwrap(),
            Some(SizedPciBar {
                bar: PciBar {
                    index: 0,
                    kind: PciBarKind::Memory32,
                    base: 0xfebc_0000,
                    prefetchable: false,
                },
                size: 0x1000,
            })
        );
        assert_eq!(config.command, 0x7);
        assert_eq!(config.low, 0xfebc_0000);
        assert!(!config.sizing_low);
    }

    #[test]
    fn probes_64_bit_bar_size_and_restores_both_halves() {
        let mut config = BarSizingConfig {
            command: 0x6,
            low: 0x0000_0004,
            high: 0x0000_0012,
            mask_low: 0xffff_c004,
            mask_high: 0xffff_ffff,
            sizing_low: false,
            sizing_high: false,
        };
        let mut device = probe_device();
        device.header_type = 0;
        assert_eq!(
            probe_bar_size(&mut config, &device, 0)
                .unwrap()
                .unwrap()
                .size,
            0x4000
        );
        assert_eq!(config.low, 0x0000_0004);
        assert_eq!(config.high, 0x0000_0012);
        assert_eq!(config.command, 0x6);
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
                msi_offset: Some(0x40),
                msix_offset: Some(0x48),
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
