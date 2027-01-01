pub const MAX_AUDIO_SAMPLES: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioBufferError {
    InvalidLength,
    CapacityReached,
    Underrun,
    Overrun,
}

#[derive(Clone, Copy)]
pub struct AudioBuffer {
    samples: [i16; MAX_AUDIO_SAMPLES],
    len: usize,
    read_index: usize,
}

impl AudioBuffer {
    pub const fn new() -> Self {
        Self {
            samples: [0; MAX_AUDIO_SAMPLES],
            len: 0,
            read_index: 0,
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn available(&self) -> usize {
        self.len - self.read_index
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.read_index = 0;
        self.samples = [0; MAX_AUDIO_SAMPLES];
    }

    pub fn write(&mut self, samples: &[i16]) -> Result<usize, AudioBufferError> {
        if samples.is_empty() {
            return Ok(0);
        }
        if self.read_index > 0 && self.available() < self.len {
            self.compact();
        }
        if self.len + samples.len() > MAX_AUDIO_SAMPLES {
            return Err(AudioBufferError::Overrun);
        }
        self.samples[self.len..self.len + samples.len()].copy_from_slice(samples);
        self.len += samples.len();
        Ok(samples.len())
    }

    pub fn read(&mut self, output: &mut [i16]) -> Result<usize, AudioBufferError> {
        let available = self.available();
        if available < output.len() {
            return Err(AudioBufferError::Underrun);
        }
        let take = output.len();
        output.copy_from_slice(&self.samples[self.read_index..self.read_index + take]);
        self.read_index += take;
        if self.read_index == self.len {
            self.len = 0;
            self.read_index = 0;
        }
        Ok(take)
    }

    fn compact(&mut self) {
        let available = self.available();
        if available > 0 {
            self.samples.copy_within(self.read_index..self.len, 0);
            self.len = available;
            self.read_index = 0;
        }
    }
}

impl Default for AudioBuffer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_writes_reads_and_detects_under_overrun() {
        let mut buffer = AudioBuffer::new();
        buffer.write(&[1, 2, 3, 4]).unwrap();
        let mut output = [0i16; 2];
        assert_eq!(buffer.read(&mut output), Ok(2));
        assert_eq!(output, [1, 2]);
        assert_eq!(buffer.available(), 2);
        let mut larger = [0i16; 3];
        assert_eq!(buffer.read(&mut larger), Err(AudioBufferError::Underrun));
        assert_eq!(
            buffer.write(&[5; MAX_AUDIO_SAMPLES]),
            Err(AudioBufferError::Overrun)
        );
    }

    #[test]
    fn buffer_compacts_consumed_samples() {
        let mut buffer = AudioBuffer::new();
        buffer.write(&[1, 2, 3]).unwrap();
        let mut first = [0i16; 2];
        buffer.read(&mut first).unwrap();
        buffer.write(&[4, 5]).unwrap();
        assert_eq!(buffer.available(), 3);
    }
}
