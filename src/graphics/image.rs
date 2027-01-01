use super::color::Color;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageFormat {
    Bmp,
    Png,
    Jpeg,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageError {
    UnsupportedFormat,
    InvalidHeader,
    UnsupportedEncoding,
    InvalidDimensions,
    InvalidPixelData,
    OutputTooSmall,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageInfo {
    pub width: usize,
    pub height: usize,
}

#[derive(Clone, Copy)]
pub struct ImageView<'a> {
    pub width: usize,
    pub height: usize,
    pub pixels: &'a [Color],
}

impl<'a> ImageView<'a> {
    pub fn new(width: usize, height: usize, pixels: &'a [Color]) -> Result<Self, ImageError> {
        if width == 0 || height == 0 {
            return Err(ImageError::InvalidDimensions);
        }
        let expected = width
            .checked_mul(height)
            .ok_or(ImageError::InvalidDimensions)?;
        if pixels.len() < expected {
            return Err(ImageError::OutputTooSmall);
        }
        Ok(Self {
            width,
            height,
            pixels: &pixels[..expected],
        })
    }
}

pub trait ImageDecoder {
    fn decode(&self, encoded: &[u8], output: &mut [Color]) -> Result<ImageInfo, ImageError>;
}

pub struct BmpDecoder;

impl ImageDecoder for BmpDecoder {
    fn decode(&self, encoded: &[u8], output: &mut [Color]) -> Result<ImageInfo, ImageError> {
        if encoded.len() < 54 || &encoded[..2] != b"BM" {
            return Err(ImageError::InvalidHeader);
        }
        let file_size = read_u32(encoded, 2)? as usize;
        let data_offset = read_u32(encoded, 10)? as usize;
        let dib_size = read_u32(encoded, 14)? as usize;
        if dib_size < 40
            || 14usize
                .checked_add(dib_size)
                .is_none_or(|minimum| minimum > encoded.len())
        {
            return Err(ImageError::InvalidHeader);
        }
        let width = i32::from_le_bytes(read_array(encoded, 18)?);
        let signed_height = i32::from_le_bytes(read_array(encoded, 22)?);
        if width <= 0 || signed_height == 0 || signed_height == i32::MIN {
            return Err(ImageError::InvalidDimensions);
        }
        if read_u16(encoded, 26)? != 1 {
            return Err(ImageError::InvalidHeader);
        }
        let bits_per_pixel = read_u16(encoded, 28)?;
        let compression = read_u32(encoded, 30)?;
        if !matches!(bits_per_pixel, 24 | 32) || compression != 0 {
            return Err(ImageError::UnsupportedEncoding);
        }
        let width = width as usize;
        let height = signed_height.unsigned_abs() as usize;
        let pixel_count = width
            .checked_mul(height)
            .ok_or(ImageError::InvalidDimensions)?;
        if output.len() < pixel_count {
            return Err(ImageError::OutputTooSmall);
        }
        let row_bits = width
            .checked_mul(bits_per_pixel as usize)
            .ok_or(ImageError::InvalidDimensions)?;
        let row_stride = row_bits
            .checked_add(31)
            .map(|bits| (bits / 32) * 4)
            .ok_or(ImageError::InvalidDimensions)?;
        let data_length = row_stride
            .checked_mul(height)
            .ok_or(ImageError::InvalidDimensions)?;
        let data_end = data_offset
            .checked_add(data_length)
            .ok_or(ImageError::InvalidPixelData)?;
        if data_offset < 14 + dib_size
            || data_end > encoded.len()
            || file_size < data_end
            || file_size > encoded.len()
        {
            return Err(ImageError::InvalidPixelData);
        }
        let pixel_bytes = (bits_per_pixel / 8) as usize;
        for source_y in 0..height {
            let target_y = if signed_height > 0 {
                height - source_y - 1
            } else {
                source_y
            };
            let row = data_offset + source_y * row_stride;
            for x in 0..width {
                let offset = row + x * pixel_bytes;
                let blue = encoded[offset];
                let green = encoded[offset + 1];
                let red = encoded[offset + 2];
                output[target_y * width + x] = Color::rgb(red, green, blue);
            }
        }
        Ok(ImageInfo { width, height })
    }
}

pub fn detect_format(bytes: &[u8]) -> ImageFormat {
    if bytes.starts_with(b"BM") {
        ImageFormat::Bmp
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ImageFormat::Png
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        ImageFormat::Jpeg
    } else {
        ImageFormat::Unknown
    }
}

pub fn decode(bytes: &[u8], output: &mut [Color]) -> Result<ImageInfo, ImageError> {
    match detect_format(bytes) {
        ImageFormat::Bmp => decode_bmp(bytes, output),
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Unknown => {
            Err(ImageError::UnsupportedFormat)
        }
    }
}

pub fn decode_bmp(encoded: &[u8], output: &mut [Color]) -> Result<ImageInfo, ImageError> {
    BmpDecoder.decode(encoded, output)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, ImageError> {
    Ok(u16::from_le_bytes(read_array(bytes, offset)?))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, ImageError> {
    Ok(u32::from_le_bytes(read_array(bytes, offset)?))
}

fn read_array<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], ImageError> {
    let end = offset.checked_add(N).ok_or(ImageError::InvalidHeader)?;
    bytes
        .get(offset..end)
        .and_then(|slice| slice.try_into().ok())
        .ok_or(ImageError::InvalidHeader)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_pixel_bmp(top_down: bool) -> [u8; 58] {
        let mut bytes = [0; 58];
        bytes[..2].copy_from_slice(b"BM");
        bytes[2..6].copy_from_slice(&58u32.to_le_bytes());
        bytes[10..14].copy_from_slice(&54u32.to_le_bytes());
        bytes[14..18].copy_from_slice(&40u32.to_le_bytes());
        bytes[18..22].copy_from_slice(&1i32.to_le_bytes());
        bytes[22..26].copy_from_slice(&(if top_down { -1i32 } else { 1i32 }).to_le_bytes());
        bytes[26..28].copy_from_slice(&1u16.to_le_bytes());
        bytes[28..30].copy_from_slice(&24u16.to_le_bytes());
        bytes[34..38].copy_from_slice(&4u32.to_le_bytes());
        bytes[54..58].copy_from_slice(&[30, 20, 10, 0]);
        bytes
    }

    fn two_row_top_down_bmp() -> [u8; 70] {
        let mut bytes = [0; 70];
        bytes[..2].copy_from_slice(b"BM");
        bytes[2..6].copy_from_slice(&70u32.to_le_bytes());
        bytes[10..14].copy_from_slice(&54u32.to_le_bytes());
        bytes[14..18].copy_from_slice(&40u32.to_le_bytes());
        bytes[18..22].copy_from_slice(&2i32.to_le_bytes());
        bytes[22..26].copy_from_slice(&(-2i32).to_le_bytes());
        bytes[26..28].copy_from_slice(&1u16.to_le_bytes());
        bytes[28..30].copy_from_slice(&24u16.to_le_bytes());
        bytes[34..38].copy_from_slice(&16u32.to_le_bytes());
        bytes[54..62].copy_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        bytes[62..70].copy_from_slice(&[255, 0, 0, 255, 255, 255, 0, 0]);
        bytes
    }

    #[test]
    fn detects_image_types_but_decodes_only_supported_bmp() {
        assert_eq!(detect_format(b"BM..."), ImageFormat::Bmp);
        assert_eq!(detect_format(b"\x89PNG\r\n\x1a\n"), ImageFormat::Png);
        assert_eq!(detect_format(b"\xff\xd8\xff"), ImageFormat::Jpeg);
        assert_eq!(detect_format(b"other"), ImageFormat::Unknown);
        assert_eq!(
            decode(b"\x89PNG\r\n\x1a\n", &mut []),
            Err(ImageError::UnsupportedFormat)
        );
    }

    #[test]
    fn decodes_bmp_rows_and_checks_output_capacity() {
        let mut output = [Color::BLACK; 1];
        let info = BmpDecoder
            .decode(&one_pixel_bmp(false), &mut output)
            .unwrap();
        assert_eq!(
            info,
            ImageInfo {
                width: 1,
                height: 1
            }
        );
        assert_eq!(output, [Color::rgb(10, 20, 30)]);
        assert_eq!(
            BmpDecoder.decode(&one_pixel_bmp(true), &mut []),
            Err(ImageError::OutputTooSmall)
        );
    }

    #[test]
    fn decodes_top_down_bmp_rows_in_display_order() {
        let mut output = [Color::BLACK; 4];
        BmpDecoder
            .decode(&two_row_top_down_bmp(), &mut output)
            .unwrap();
        assert_eq!(
            output,
            [
                Color::rgb(255, 0, 0),
                Color::rgb(0, 255, 0),
                Color::rgb(0, 0, 255),
                Color::WHITE
            ]
        );
    }
}
