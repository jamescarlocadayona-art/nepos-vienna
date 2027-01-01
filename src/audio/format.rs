#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SampleFormat {
    PcmS8,
    PcmS16,
    PcmS24,
    PcmS32,
}

impl SampleFormat {
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Self::PcmS8 => 1,
            Self::PcmS16 => 2,
            Self::PcmS24 => 3,
            Self::PcmS32 => 4,
        }
    }

    pub fn to_i32(self, bytes: &[u8]) -> Option<i32> {
        match self {
            Self::PcmS8 => {
                let value = *bytes.first()? as i16;
                Some(((value - 128) * 256) as i32)
            }
            Self::PcmS16 => {
                if bytes.len() < 2 {
                    return None;
                }
                Some(i16::from_le_bytes([bytes[0], bytes[1]]) as i32)
            }
            Self::PcmS24 => {
                if bytes.len() < 3 {
                    return None;
                }
                let sign = if bytes[2] & 0x80 != 0 { 0xff } else { 0 };
                let value = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], sign]);
                Some(value >> 8)
            }
            Self::PcmS32 => {
                if bytes.len() < 4 {
                    return None;
                }
                let value = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                Some(value >> 16)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChannelCount {
    Mono,
    Stereo,
}

impl ChannelCount {
    pub const fn channels(self) -> usize {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcmFormat {
    pub sample_format: SampleFormat,
    pub channels: ChannelCount,
    pub sample_rate: u32,
}

impl PcmFormat {
    pub const fn new(
        sample_format: SampleFormat,
        channels: ChannelCount,
        sample_rate: u32,
    ) -> Option<Self> {
        if sample_rate == 0 {
            None
        } else {
            Some(Self {
                sample_format,
                channels,
                sample_rate,
            })
        }
    }

    pub const fn frame_bytes(self) -> usize {
        self.sample_format.bytes_per_sample() * self.channels.channels()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_format_calculates_frame_size_and_decodes_samples() {
        let format = PcmFormat::new(SampleFormat::PcmS16, ChannelCount::Stereo, 48000).unwrap();
        assert_eq!(format.frame_bytes(), 4);
        assert_eq!(
            SampleFormat::PcmS16.to_i32(&0x1234i16.to_le_bytes()),
            Some(0x1234)
        );
        assert_eq!(SampleFormat::PcmS8.to_i32(&[128]), Some(0));
    }
}
