use super::{ChannelCount, PcmFormat, SampleFormat};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WavError {
    TooShort,
    InvalidRiff,
    InvalidWave,
    UnsupportedFormat,
    UnsupportedEncoding,
    InvalidChannels,
    InvalidSampleRate,
    MissingData,
    InvalidDataSize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WavFormat {
    pub pcm: PcmFormat,
    pub data_offset: usize,
    pub data_len: usize,
}

impl WavFormat {
    pub fn parse(bytes: &[u8]) -> Result<Self, WavError> {
        if bytes.len() < 44 {
            return Err(WavError::TooShort);
        }
        if &bytes[0..4] != b"RIFF" {
            return Err(WavError::InvalidRiff);
        }
        if &bytes[8..12] != b"WAVE" {
            return Err(WavError::InvalidWave);
        }
        let mut offset = 12usize;
        let mut fmt = None;
        let mut data = None;
        while offset + 8 <= bytes.len() {
            let chunk_id = &bytes[offset..offset + 4];
            let chunk_len = u32::from_le_bytes([
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ]) as usize;
            let chunk_start = offset + 8;
            if chunk_start
                .checked_add(chunk_len)
                .is_none_or(|end| end > bytes.len())
            {
                return Err(WavError::InvalidDataSize);
            }
            if chunk_id == b"fmt " {
                if chunk_len < 16 {
                    return Err(WavError::InvalidDataSize);
                }
                let encoding = u16::from_le_bytes([bytes[chunk_start], bytes[chunk_start + 1]]);
                if encoding != 1 {
                    return Err(WavError::UnsupportedEncoding);
                }
                let channels = u16::from_le_bytes([bytes[chunk_start + 2], bytes[chunk_start + 3]]);
                let channels = match channels {
                    1 => ChannelCount::Mono,
                    2 => ChannelCount::Stereo,
                    _ => return Err(WavError::InvalidChannels),
                };
                let sample_rate = u32::from_le_bytes([
                    bytes[chunk_start + 4],
                    bytes[chunk_start + 5],
                    bytes[chunk_start + 6],
                    bytes[chunk_start + 7],
                ]);
                if sample_rate == 0 {
                    return Err(WavError::InvalidSampleRate);
                }
                let bits = u16::from_le_bytes([bytes[chunk_start + 14], bytes[chunk_start + 15]]);
                let sample_format = match bits {
                    8 => SampleFormat::PcmS8,
                    16 => SampleFormat::PcmS16,
                    24 => SampleFormat::PcmS24,
                    32 => SampleFormat::PcmS32,
                    _ => return Err(WavError::UnsupportedFormat),
                };
                fmt = PcmFormat::new(sample_format, channels, sample_rate);
            } else if chunk_id == b"data" {
                data = Some((chunk_start, chunk_len));
            }
            offset = chunk_start
                .checked_add(chunk_len)
                .ok_or(WavError::InvalidDataSize)?;
            if chunk_len % 2 != 0 {
                offset = offset.saturating_add(1);
            }
        }
        let pcm = fmt.ok_or(WavError::MissingData)?;
        let (data_offset, data_len) = data.ok_or(WavError::MissingData)?;
        Ok(Self {
            pcm,
            data_offset,
            data_len,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(bits: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 44];
        bytes[0..4].copy_from_slice(b"RIFF");
        bytes[8..12].copy_from_slice(b"WAVE");
        bytes[12..16].copy_from_slice(b"fmt ");
        bytes[16..20].copy_from_slice(&16u32.to_le_bytes());
        bytes[20..22].copy_from_slice(&1u16.to_le_bytes());
        bytes[22..24].copy_from_slice(&2u16.to_le_bytes());
        bytes[24..28].copy_from_slice(&48000u32.to_le_bytes());
        bytes[28..32].copy_from_slice(&192000u32.to_le_bytes());
        bytes[32..34].copy_from_slice(&4u16.to_le_bytes());
        bytes[34..36].copy_from_slice(&bits.to_le_bytes());
        bytes[36..40].copy_from_slice(b"data");
        bytes[40..44].copy_from_slice(&0u32.to_le_bytes());
        bytes
    }

    #[test]
    fn parses_pcm_wav_headers() {
        let bytes = wav(16);
        let parsed = WavFormat::parse(&bytes).unwrap();
        assert_eq!(parsed.pcm.sample_format, SampleFormat::PcmS16);
        assert_eq!(parsed.pcm.channels, ChannelCount::Stereo);
        assert_eq!(parsed.pcm.sample_rate, 48000);
        assert_eq!(parsed.data_offset, 44);
    }

    #[test]
    fn rejects_bad_wav_headers() {
        assert_eq!(WavFormat::parse(&[0u8; 44]), Err(WavError::InvalidRiff));
    }
}
