use super::{
    AudioDevice, AudioDeviceCapabilities, AudioDeviceError, AudioDeviceKind, AudioMixer,
    MixerError, PcmFormat, StreamId,
};
use crate::security::{AccountStore, AuthenticatedPrincipal, Capability, SecurityError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioManagerError {
    DeviceCapacityReached,
    DeviceNotFound,
    OutputDeviceNotSelected,
    InputDeviceNotSelected,
    InvalidFormat,
    InvalidVolume,
    PermissionDenied,
    Mixer(MixerError),
    Device(AudioDeviceError),
}

impl From<MixerError> for AudioManagerError {
    fn from(error: MixerError) -> Self {
        Self::Mixer(error)
    }
}

impl From<SecurityError> for AudioManagerError {
    fn from(_: SecurityError) -> Self {
        Self::PermissionDenied
    }
}

const MAX_DEVICES: usize = 16;

pub struct AudioManager {
    devices: [Option<AudioDevice>; MAX_DEVICES],
    device_count: usize,
    output_id: Option<u32>,
    input_id: Option<u32>,
    mixer: AudioMixer,
    master_volume: u8,
    muted: bool,
    recording: bool,
}

impl AudioManager {
    pub const fn new() -> Self {
        Self {
            devices: [None; MAX_DEVICES],
            device_count: 0,
            output_id: None,
            input_id: None,
            mixer: AudioMixer::new(),
            master_volume: 100,
            muted: false,
            recording: false,
        }
    }

    pub fn register_device(
        &mut self,
        id: u32,
        name: &str,
        capabilities: AudioDeviceCapabilities,
    ) -> Result<(), AudioManagerError> {
        if id == 0 || name.is_empty() || name.len() > 32 {
            return Err(AudioManagerError::Device(AudioDeviceError::Unsupported));
        }
        if self.device_count == MAX_DEVICES
            || self.devices[..self.device_count]
                .iter()
                .flatten()
                .any(|device| device.id == id)
        {
            return Err(AudioManagerError::DeviceCapacityReached);
        }
        let mut bytes = [0u8; 32];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        self.devices[self.device_count] = Some(AudioDevice {
            id,
            name: bytes,
            name_len: name.len() as u8,
            capabilities,
            volume: 100,
            muted: false,
            available: true,
        });
        self.device_count += 1;
        Ok(())
    }

    pub fn enumerate(&self) -> impl Iterator<Item = AudioDevice> + '_ {
        self.devices[..self.device_count].iter().flatten().copied()
    }

    pub fn select_output(&mut self, id: u32) -> Result<(), AudioManagerError> {
        let device = self.devices[..self.device_count]
            .iter()
            .flatten()
            .find(|device| device.id == id && device.capabilities.kind != AudioDeviceKind::Input)
            .ok_or(AudioManagerError::DeviceNotFound)?;
        if !device.available {
            return Err(AudioManagerError::Device(
                AudioDeviceError::DeviceUnavailable,
            ));
        }
        self.output_id = Some(id);
        Ok(())
    }

    pub fn select_input(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
        id: u32,
    ) -> Result<(), AudioManagerError> {
        accounts.authorize(principal, Capability::CaptureAudio)?;
        let device = self.devices[..self.device_count]
            .iter()
            .flatten()
            .find(|device| device.id == id && device.capabilities.kind != AudioDeviceKind::Output)
            .ok_or(AudioManagerError::DeviceNotFound)?;
        if !device.available {
            return Err(AudioManagerError::Device(
                AudioDeviceError::DeviceUnavailable,
            ));
        }
        self.input_id = Some(id);
        Ok(())
    }

    pub fn create_stream(
        &mut self,
        format: PcmFormat,
        volume: u8,
        priority: u8,
    ) -> Result<StreamId, AudioManagerError> {
        if format.sample_rate == 0 {
            return Err(AudioManagerError::InvalidFormat);
        }
        Ok(self.mixer.create_stream(format, volume, priority)?)
    }

    pub fn play(&mut self, id: StreamId) -> Result<(), AudioManagerError> {
        if self.output_id.is_none() {
            return Err(AudioManagerError::OutputDeviceNotSelected);
        }
        Ok(self.mixer.play(id)?)
    }

    pub fn pause(&mut self, id: StreamId) -> Result<(), AudioManagerError> {
        Ok(self.mixer.pause(id)?)
    }

    pub fn resume(&mut self, id: StreamId) -> Result<(), AudioManagerError> {
        Ok(self.mixer.resume(id)?)
    }

    pub fn stop(&mut self, id: StreamId) -> Result<(), AudioManagerError> {
        Ok(self.mixer.stop(id)?)
    }

    pub fn write_stream(
        &mut self,
        id: StreamId,
        samples: &[i16],
    ) -> Result<usize, AudioManagerError> {
        Ok(self.mixer.write_stream(id, samples)?)
    }

    pub fn mix(&mut self, output: &mut [i16]) {
        self.mixer.mix(output);
    }

    pub fn set_master_volume(&mut self, volume: u8) -> Result<(), AudioManagerError> {
        if volume > 100 {
            return Err(AudioManagerError::InvalidVolume);
        }
        self.master_volume = volume;
        self.mixer.set_master_volume(volume)?;
        Ok(())
    }

    pub fn set_mute(&mut self, muted: bool) {
        self.muted = muted;
        self.mixer.set_mute(muted);
    }

    pub fn master_volume(&self) -> u8 {
        self.master_volume
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    pub fn start_recording(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
    ) -> Result<(), AudioManagerError> {
        accounts.authorize(principal, Capability::CaptureAudio)?;
        if self.input_id.is_none() {
            return Err(AudioManagerError::InputDeviceNotSelected);
        }
        self.recording = true;
        Ok(())
    }

    pub fn stop_recording(
        &mut self,
        accounts: &AccountStore,
        principal: &AuthenticatedPrincipal,
    ) -> Result<(), AudioManagerError> {
        accounts.authorize(principal, Capability::CaptureAudio)?;
        self.recording = false;
        Ok(())
    }

    pub fn recording(&self) -> bool {
        self.recording
    }

    pub fn resample_mono16(
        input: &[i16],
        input_rate: u32,
        output_rate: u32,
        output: &mut [i16],
    ) -> usize {
        if input.is_empty() || input_rate == 0 || output_rate == 0 {
            return 0;
        }
        let mut written = 0usize;
        for index in 0..output.len() {
            let input_index = (index as u64 * output_rate as u64 / input_rate as u64) as usize;
            if input_index >= input.len() {
                break;
            }
            output[written] = input[input_index];
            written += 1;
        }
        written
    }
}

impl Default for AudioManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{ChannelCount, SampleFormat};

    fn capabilities(kind: AudioDeviceKind) -> AudioDeviceCapabilities {
        AudioDeviceCapabilities {
            kind,
            supports_44100: true,
            supports_48000: true,
            supports_mono: true,
            supports_stereo: true,
        }
    }

    #[test]
    fn audio_manager_enumerates_selects_and_mixes() {
        let mut manager = AudioManager::new();
        manager
            .register_device(1, "Virtual Output", capabilities(AudioDeviceKind::Virtual))
            .unwrap();
        manager.select_output(1).unwrap();
        let format = PcmFormat::new(SampleFormat::PcmS16, ChannelCount::Mono, 48000).unwrap();
        let stream = manager.create_stream(format, 100, 100).unwrap();
        manager.write_stream(stream, &[100, 200]).unwrap();
        manager.play(stream).unwrap();
        let mut output = [0i16; 2];
        manager.mix(&mut output);
        assert_eq!(output, [100, 200]);
    }

    #[test]
    fn sample_rate_conversion_is_bounded() {
        let input = [100i16, 200, 300];
        let mut output = [0i16; 4];
        let written = AudioManager::resample_mono16(&input, 48000, 44100, &mut output);
        assert_eq!(written, 4);
        assert_eq!(output, [100, 100, 200, 300]);
    }
}
