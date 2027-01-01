use nepos_kernel::{
    desktop::input::{Ps2MouseDecoder, Set1KeyboardDecoder},
    devices::{DeviceError, InputDevice, InputEvent, Ps2Controller},
};

use crate::arch::x86_64::port::{inb, outb};

const DATA: u16 = 0x60;
const STATUS: u16 = 0x64;
const COMMAND: u16 = 0x64;
const WAIT_LIMIT: usize = 100_000;

pub struct Ps2Input {
    initialized: bool,
    mouse_available: bool,
    mouse: Ps2MouseDecoder,
    keyboard: Set1KeyboardDecoder,
}

impl Ps2Input {
    pub fn new() -> Self {
        Self {
            initialized: false,
            mouse_available: false,
            mouse: Ps2MouseDecoder::default(),
            keyboard: Set1KeyboardDecoder::default(),
        }
    }

    pub const fn mouse_available(&self) -> bool {
        self.mouse_available
    }

    fn read_byte(&mut self, byte: u8, auxiliary: bool) -> Option<InputEvent> {
        if auxiliary {
            if !self.mouse_available {
                return None;
            }
            return self.mouse.decode(byte);
        }
        self.keyboard.decode(byte)
    }
}

impl Default for Ps2Input {
    fn default() -> Self {
        Self::new()
    }
}

impl Ps2Controller for Ps2Input {
    fn initialize(&mut self) -> Result<(), DeviceError> {
        if self.initialized {
            return Err(DeviceError::AlreadyInitialized);
        }
        for _ in 0..32 {
            if unsafe { inb(STATUS) } & 1 == 0 {
                break;
            }
            let _ = unsafe { inb(DATA) };
        }

        write_command(0xad)?;
        write_command(0xa7)?;
        write_command(0x20)?;
        let mut config = read_data()?;
        config &= !0x03;
        config &= !0x30;
        config |= 0x40;
        write_command(0x60)?;
        write_data(config)?;
        write_command(0xae)?;
        write_command(0xa8)?;

        if send_device_command(true, 0xf4).is_ok() {
            self.mouse_available = true;
        }
        send_device_command(false, 0xf4)?;
        self.initialized = true;
        Ok(())
    }
}

impl InputDevice for Ps2Input {
    fn poll_event(&mut self) -> Result<Option<InputEvent>, DeviceError> {
        if !self.initialized {
            return Err(DeviceError::NotInitialized);
        }
        for _ in 0..32 {
            let status = unsafe { inb(STATUS) };
            if status & 1 == 0 {
                return Ok(None);
            }
            let byte = unsafe { inb(DATA) };
            if let Some(event) = self.read_byte(byte, status & 0x20 != 0) {
                return Ok(Some(event));
            }
        }
        Ok(None)
    }
}

fn write_command(command: u8) -> Result<(), DeviceError> {
    wait_write()?;
    // SAFETY: The caller is initializing the 8042 controller at ring 0.
    unsafe { outb(COMMAND, command) };
    Ok(())
}

fn write_data(data: u8) -> Result<(), DeviceError> {
    wait_write()?;
    // SAFETY: The caller has selected the corresponding 8042 controller data operation.
    unsafe { outb(DATA, data) };
    Ok(())
}

fn read_data() -> Result<u8, DeviceError> {
    for _ in 0..WAIT_LIMIT {
        // SAFETY: The status and data ports are the legacy 8042 interface.
        if unsafe { inb(STATUS) } & 1 != 0 {
            return Ok(unsafe { inb(DATA) });
        }
        core::hint::spin_loop();
    }
    Err(DeviceError::Timeout)
}

fn wait_write() -> Result<(), DeviceError> {
    for _ in 0..WAIT_LIMIT {
        // SAFETY: The status port is the legacy 8042 interface.
        if unsafe { inb(STATUS) } & 2 == 0 {
            return Ok(());
        }
        core::hint::spin_loop();
    }
    Err(DeviceError::Timeout)
}

fn send_device_command(auxiliary: bool, command: u8) -> Result<(), DeviceError> {
    if auxiliary {
        write_command(0xd4)?;
    }
    write_data(command)?;
    match read_data()? {
        0xfa => Ok(()),
        _ => Err(DeviceError::IoFailure),
    }
}
