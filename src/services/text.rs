use core::str;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextError {
    Empty,
    TooLong,
    InvalidCharacter,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct BoundedText<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> BoundedText<N> {
    pub fn new(value: &str) -> Result<Self, TextError> {
        if value.is_empty() {
            return Err(TextError::Empty);
        }
        if value.len() > N {
            return Err(TextError::TooLong);
        }
        if value.chars().any(char::is_control) {
            return Err(TextError::InvalidCharacter);
        }
        let mut bytes = [0; N];
        bytes[..value.len()].copy_from_slice(value.as_bytes());
        Ok(Self {
            bytes,
            len: value.len(),
        })
    }

    pub fn as_str(&self) -> &str {
        // SAFETY: Construction copies a valid UTF-8 string and preserves its byte length.
        unsafe { str::from_utf8_unchecked(&self.bytes[..self.len]) }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<const N: usize> core::fmt::Debug for BoundedText<N> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_tuple("BoundedText")
            .field(&self.as_str())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_text_rejects_empty_oversized_and_control_input() {
        assert_eq!(BoundedText::<4>::new(""), Err(TextError::Empty));
        assert_eq!(BoundedText::<4>::new("five!"), Err(TextError::TooLong));
        assert_eq!(
            BoundedText::<4>::new("a\nb"),
            Err(TextError::InvalidCharacter)
        );
        assert_eq!(
            BoundedText::<4>::new("é"),
            Ok(BoundedText {
                bytes: [0xc3, 0xa9, 0, 0],
                len: 2,
            })
        );
    }
}
