use super::PcmFormat;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioDeviceKind {
    Output,
    Input,
    Virtual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioDeviceError {
    NotInitialized,
    AlreadyInitialized,
    Unsupported,
    BufferTooSmall,
    BufferFull,
    DeviceUnavailable,
    PermissionDenied,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioDeviceCapabilities {
    pub kind: AudioDeviceKind,
    pub supports_44100: bool,
    pub supports_48000: bool,
    pub supports_mono: bool,
    pub supports_stereo: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioDevice {
    pub id: u32,
    pub name: [u8; 32],
    pub name_len: u8,
    pub capabilities: AudioDeviceCapabilities,
    pub volume: u8,
    pub muted: bool,
    pub available: bool,
}

impl AudioDevice {
    pub fn name(&self) -> Option<&str> {
        core::str::from_utf8(&self.name[..self.name_len as usize]).ok()
    }

    pub fn supports(&self, format: PcmFormat) -> bool {
        let sample_rate = matches!(format.sample_rate, 44100 | 48000);
        let channels = match format.channels {
            super::ChannelCount::Mono => self.capabilities.supports_mono,
            super::ChannelCount::Stereo => self.capabilities.supports_stereo,
        };
        sample_rate
            && (format.sample_rate != 44100 || self.capabilities.supports_44100)
            && (format.sample_rate != 48000 || self.capabilities.supports_48000)
            && channels
    }
}

pub trait AudioDriver {
    fn enumerate(&mut self) -> Result<usize, AudioDeviceError>;
    fn initialize(&mut self, device_id: u32, format: PcmFormat) -> Result<(), AudioDeviceError>;
    fn shutdown(&mut self, device_id: u32) -> Result<(), AudioDeviceError>;
    fn write_output(&mut self, device_id: u32, samples: &[i16]) -> Result<usize, AudioDeviceError>;
    fn read_input(&mut self, device_id: u32, output: &mut [i16])
        -> Result<usize, AudioDeviceError>;
    fn poll_status(&mut self, device_id: u32) -> Result<bool, AudioDeviceError>;
}
