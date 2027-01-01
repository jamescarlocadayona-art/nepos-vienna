use super::{AudioBuffer, PcmFormat, StreamId, StreamState};

const MAX_STREAMS: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MixerError {
    StreamCapacityReached,
    StreamNotFound,
    InvalidVolume,
    BufferUnderflow,
    InvalidFormat,
}

#[derive(Clone, Copy)]
struct StreamSlot {
    id: StreamId,
    format: PcmFormat,
    state: StreamState,
    volume: u8,
    priority: u8,
    muted: bool,
    buffer: AudioBuffer,
}

pub struct AudioMixer {
    streams: [Option<StreamSlot>; MAX_STREAMS],
    count: usize,
    master_volume: u8,
    left_volume: u8,
    right_volume: u8,
    muted: bool,
    next_id: u32,
}

impl AudioMixer {
    pub const fn new() -> Self {
        Self {
            streams: [None; MAX_STREAMS],
            count: 0,
            master_volume: 100,
            left_volume: 100,
            right_volume: 100,
            muted: false,
            next_id: 1,
        }
    }

    pub fn create_stream(
        &mut self,
        format: PcmFormat,
        volume: u8,
        priority: u8,
    ) -> Result<StreamId, MixerError> {
        if format.sample_rate == 0 {
            return Err(MixerError::InvalidFormat);
        }
        if volume > 100 {
            return Err(MixerError::InvalidVolume);
        }
        if self.count == MAX_STREAMS {
            return Err(MixerError::StreamCapacityReached);
        }
        let id = StreamId::new(self.next_id).ok_or(MixerError::StreamCapacityReached)?;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(MixerError::StreamCapacityReached)?;
        self.streams[self.count] = Some(StreamSlot {
            id,
            format,
            state: StreamState::Stopped,
            volume,
            priority,
            muted: false,
            buffer: AudioBuffer::new(),
        });
        self.count += 1;
        Ok(id)
    }

    pub fn stream_state(&self, id: StreamId) -> Option<StreamState> {
        self.streams[..self.count]
            .iter()
            .flatten()
            .find(|stream| stream.id == id)
            .map(|stream| stream.state)
    }

    pub fn play(&mut self, id: StreamId) -> Result<(), MixerError> {
        let slot = self.find_mut(id).ok_or(MixerError::StreamNotFound)?;
        slot.state = StreamState::Playing;
        Ok(())
    }

    pub fn pause(&mut self, id: StreamId) -> Result<(), MixerError> {
        let slot = self.find_mut(id).ok_or(MixerError::StreamNotFound)?;
        slot.state = StreamState::Paused;
        Ok(())
    }

    pub fn resume(&mut self, id: StreamId) -> Result<(), MixerError> {
        let slot = self.find_mut(id).ok_or(MixerError::StreamNotFound)?;
        slot.state = StreamState::Playing;
        Ok(())
    }

    pub fn stop(&mut self, id: StreamId) -> Result<(), MixerError> {
        let index = self.streams[..self.count]
            .iter()
            .position(|slot| slot.is_some_and(|slot| slot.id == id))
            .ok_or(MixerError::StreamNotFound)?;
        self.streams[index] = None;
        for move_index in index..self.count - 1 {
            self.streams[move_index] = self.streams[move_index + 1];
        }
        self.count -= 1;
        self.streams[self.count] = None;
        Ok(())
    }

    pub fn set_stream_volume(&mut self, id: StreamId, volume: u8) -> Result<(), MixerError> {
        if volume > 100 {
            return Err(MixerError::InvalidVolume);
        }
        let slot = self.find_mut(id).ok_or(MixerError::StreamNotFound)?;
        slot.volume = volume;
        Ok(())
    }

    pub fn set_mute(&mut self, muted: bool) {
        self.muted = muted;
    }

    pub fn set_master_volume(&mut self, volume: u8) -> Result<(), MixerError> {
        if volume > 100 {
            return Err(MixerError::InvalidVolume);
        }
        self.master_volume = volume;
        Ok(())
    }

    pub fn set_channel_volumes(&mut self, left: u8, right: u8) -> Result<(), MixerError> {
        if left > 100 || right > 100 {
            return Err(MixerError::InvalidVolume);
        }
        self.left_volume = left;
        self.right_volume = right;
        Ok(())
    }

    pub fn write_stream(&mut self, id: StreamId, samples: &[i16]) -> Result<usize, MixerError> {
        let slot = self.find_mut(id).ok_or(MixerError::StreamNotFound)?;
        slot.buffer
            .write(samples)
            .map_err(|_| MixerError::BufferUnderflow)
    }

    pub fn mix(&mut self, output: &mut [i16]) {
        output.fill(0);
        if self.muted {
            return;
        }
        for slot in self.streams[..self.count].iter_mut().flatten() {
            if slot.state != StreamState::Playing || slot.muted {
                continue;
            }
            let available = slot.buffer.available();
            if available == 0 {
                continue;
            }
            let mut take = available.min(output.len());
            if slot.format.channels.channels() == 2 && take % 2 != 0 {
                take -= 1;
            }
            if take == 0 {
                continue;
            }
            let mut samples = [0i16; MAX_AUDIO_MIX_SAMPLES];
            if take > samples.len() {
                take = samples.len();
            }
            let copied = match slot.buffer.read(&mut samples[..take]) {
                Ok(copied) => copied,
                Err(_) => continue,
            };
            for (index, sample) in samples[..copied].iter().enumerate() {
                let channel_volume = if slot.format.channels.channels() == 2 {
                    if index % 2 == 0 {
                        self.left_volume
                    } else {
                        self.right_volume
                    }
                } else {
                    (self.left_volume as u32 + self.right_volume as u32) as u8 / 2
                };
                let scaled = *sample as i32
                    * slot.volume as i32
                    * channel_volume as i32
                    * self.master_volume as i32
                    / 1_000_000;
                let mixed = output[index].saturating_add(scaled as i16);
                output[index] = mixed.clamp(i16::MIN, i16::MAX);
            }
        }
    }

    fn find_mut(&mut self, id: StreamId) -> Option<&mut StreamSlot> {
        self.streams[..self.count]
            .iter_mut()
            .flatten()
            .find(|slot| slot.id == id)
    }
}

const MAX_AUDIO_MIX_SAMPLES: usize = 4096;

impl Default for AudioMixer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{ChannelCount, SampleFormat};

    #[test]
    fn mixes_multiple_streams_with_mute_and_volume() {
        let mut mixer = AudioMixer::new();
        let format = PcmFormat::new(SampleFormat::PcmS16, ChannelCount::Mono, 48000).unwrap();
        let first = mixer.create_stream(format, 100, 100).unwrap();
        let second = mixer.create_stream(format, 50, 50).unwrap();
        mixer.write_stream(first, &[1000, 1000]).unwrap();
        mixer.write_stream(second, &[500, 500]).unwrap();
        mixer.play(first).unwrap();
        mixer.play(second).unwrap();
        let mut output = [0i16; 2];
        mixer.mix(&mut output);
        assert_eq!(output, [1250, 1250]);
        mixer.set_mute(true);
        mixer.mix(&mut output);
        assert_eq!(output, [0, 0]);
    }

    #[test]
    fn stream_lifecycle_and_volume_validation() {
        let mut mixer = AudioMixer::new();
        let format = PcmFormat::new(SampleFormat::PcmS16, ChannelCount::Stereo, 44100).unwrap();
        let stream = mixer.create_stream(format, 100, 10).unwrap();
        mixer.play(stream).unwrap();
        assert_eq!(mixer.stream_state(stream), Some(StreamState::Playing));
        mixer.pause(stream).unwrap();
        assert_eq!(mixer.stream_state(stream), Some(StreamState::Paused));
        mixer.resume(stream).unwrap();
        assert_eq!(mixer.stream_state(stream), Some(StreamState::Playing));
        assert_eq!(
            mixer.set_stream_volume(stream, 101),
            Err(MixerError::InvalidVolume)
        );
        mixer.stop(stream).unwrap();
        assert_eq!(mixer.stream_state(stream), None);
    }
}
