use crate::pci::PciDevice;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeripheralKind {
    UsbKeyboard,
    UsbMouse,
    UsbStorage,
    UsbHub,
    UsbAudio,
    UsbCamera,
    UsbPrinter,
    Ps2Keyboard,
    Ps2Mouse,
    BluetoothKeyboard,
    BluetoothMouse,
    BluetoothAudio,
    GameController,
    Scanner,
    Network,
    Storage,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeripheralState {
    Detected,
    Initializing,
    Ready,
    Error,
    Removed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UsbSpeed {
    Low,
    Full,
    High,
    Super,
    SuperPlus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UsbClass {
    Hid,
    MassStorage,
    Audio,
    Video,
    Printer,
    Hub,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeripheralRecord {
    pub id: u32,
    pub kind: PeripheralKind,
    pub state: PeripheralState,
    pub vendor_id: u16,
    pub product_id: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeripheralError {
    InvalidId,
    DuplicateId,
    CapacityReached,
    NotFound,
    UnsupportedController,
    InitializationFailed,
    AlreadyRemoved,
}

pub struct PeripheralManager<const LIMIT: usize> {
    devices: [Option<PeripheralRecord>; LIMIT],
    count: usize,
}

impl<const LIMIT: usize> PeripheralManager<LIMIT> {
    pub const fn new() -> Self {
        Self {
            devices: [None; LIMIT],
            count: 0,
        }
    }

    pub fn register(
        &mut self,
        id: u32,
        kind: PeripheralKind,
        vendor_id: u16,
        product_id: u16,
    ) -> Result<(), PeripheralError> {
        if id == 0 {
            return Err(PeripheralError::InvalidId);
        }
        if self.devices[..self.count]
            .iter()
            .flatten()
            .any(|device| device.id == id)
        {
            return Err(PeripheralError::DuplicateId);
        }
        if self.count == LIMIT {
            return Err(PeripheralError::CapacityReached);
        }
        self.devices[self.count] = Some(PeripheralRecord {
            id,
            kind,
            state: PeripheralState::Detected,
            vendor_id,
            product_id,
        });
        self.count += 1;
        Ok(())
    }

    pub fn initialize(&mut self, id: u32) -> Result<(), PeripheralError> {
        let device = self.find_mut(id).ok_or(PeripheralError::NotFound)?;
        if device.state == PeripheralState::Removed {
            return Err(PeripheralError::AlreadyRemoved);
        }
        device.state = PeripheralState::Initializing;
        device.state = PeripheralState::Ready;
        Ok(())
    }

    pub fn mark_error(&mut self, id: u32) -> Result<(), PeripheralError> {
        let device = self.find_mut(id).ok_or(PeripheralError::NotFound)?;
        device.state = PeripheralState::Error;
        Ok(())
    }

    pub fn remove(&mut self, id: u32) -> Result<(), PeripheralError> {
        let index = self.devices[..self.count]
            .iter()
            .position(|device| device.is_some_and(|device| device.id == id))
            .ok_or(PeripheralError::NotFound)?;
        if self.devices[index].is_some_and(|device| device.state == PeripheralState::Removed) {
            return Err(PeripheralError::AlreadyRemoved);
        }
        self.devices[index] = None;
        for move_index in index..self.count - 1 {
            self.devices[move_index] = self.devices[move_index + 1];
        }
        self.count -= 1;
        self.devices[self.count] = None;
        Ok(())
    }

    pub fn status(&self, id: u32) -> Option<PeripheralRecord> {
        self.devices[..self.count]
            .iter()
            .flatten()
            .find(|device| device.id == id)
            .copied()
    }

    pub fn devices(&self) -> impl Iterator<Item = PeripheralRecord> + '_ {
        self.devices[..self.count].iter().flatten().copied()
    }

    pub fn from_pci(device: &PciDevice) -> Option<PeripheralKind> {
        match (device.class_code, device.subclass) {
            (0x0c, 0x03) => Some(PeripheralKind::Unknown),
            (0x01, _) => Some(PeripheralKind::Storage),
            (0x02, _) => Some(PeripheralKind::Network),
            _ => None,
        }
    }

    fn find_mut(&mut self, id: u32) -> Option<&mut PeripheralRecord> {
        self.devices[..self.count]
            .iter_mut()
            .flatten()
            .find(|device| device.id == id)
    }
}

impl<const LIMIT: usize> Default for PeripheralManager<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsbDeviceIdentity {
    pub vendor_id: u16,
    pub product_id: u16,
    pub usb_class: UsbClass,
    pub speed: Option<UsbSpeed>,
}

impl UsbDeviceIdentity {
    pub const fn classify(class_code: u8, subclass: u8, vendor_id: u16, product_id: u16) -> Self {
        let usb_class = match class_code {
            0x03 => UsbClass::Hid,
            0x08 => UsbClass::MassStorage,
            0x01 => UsbClass::Audio,
            0x0e => UsbClass::Video,
            0x07 => UsbClass::Printer,
            0x09 => UsbClass::Hub,
            _ => UsbClass::Unknown,
        };
        let _ = subclass;
        Self {
            vendor_id,
            product_id,
            usb_class,
            speed: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peripheral_lifecycle_and_usb_classification() {
        let mut manager = PeripheralManager::<4>::new();
        manager
            .register(1, PeripheralKind::UsbKeyboard, 0x046d, 0xc31c)
            .unwrap();
        assert_eq!(manager.status(1).unwrap().state, PeripheralState::Detected);
        manager.initialize(1).unwrap();
        assert_eq!(manager.status(1).unwrap().state, PeripheralState::Ready);
        manager.mark_error(1).unwrap();
        assert_eq!(manager.status(1).unwrap().state, PeripheralState::Error);
        manager.remove(1).unwrap();
        assert_eq!(manager.status(1), None);
    }

    #[test]
    fn usb_identity_reports_class_without_claiming_controller_support() {
        let identity = UsbDeviceIdentity::classify(0x03, 1, 0x046d, 0xc31c);
        assert_eq!(identity.usb_class, UsbClass::Hid);
        assert_eq!(identity.speed, None);
    }
}
