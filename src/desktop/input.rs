use crate::devices::InputEvent;

pub const KEY_ESCAPE: u16 = 0x100;
pub const KEY_ENTER: u16 = 0x101;
pub const KEY_BACKSPACE: u16 = 0x102;
pub const KEY_TAB: u16 = 0x103;
pub const KEY_LEFT: u16 = 0x104;
pub const KEY_RIGHT: u16 = 0x105;
pub const KEY_UP: u16 = 0x106;
pub const KEY_DOWN: u16 = 0x107;
pub const KEY_LEFT_ALT: u16 = 0x108;
pub const KEY_RIGHT_ALT: u16 = 0x109;
pub const KEY_LEFT_SUPER: u16 = 0x10a;
pub const KEY_RIGHT_SUPER: u16 = 0x10b;
pub const KEY_F4: u16 = 0x10c;

#[derive(Default)]
pub struct Set1KeyboardDecoder {
    extended: bool,
    shift: bool,
    caps_lock: bool,
}

impl Set1KeyboardDecoder {
    pub fn decode(&mut self, byte: u8) -> Option<InputEvent> {
        if byte == 0xe0 {
            self.extended = true;
            return None;
        }
        let extended = core::mem::replace(&mut self.extended, false);
        let pressed = byte & 0x80 == 0;
        let scan = byte & 0x7f;
        if !extended && (scan == 0x2a || scan == 0x36) {
            self.shift = pressed;
            return None;
        }
        if !extended && scan == 0x3a {
            if pressed {
                self.caps_lock = !self.caps_lock;
            }
            return None;
        }
        let code = if extended {
            match scan {
                0x38 => KEY_RIGHT_ALT,
                0x5b => KEY_LEFT_SUPER,
                0x5c => KEY_RIGHT_SUPER,
                0x4b => KEY_LEFT,
                0x4d => KEY_RIGHT,
                0x48 => KEY_UP,
                0x50 => KEY_DOWN,
                _ => return None,
            }
        } else {
            match scan {
                0x01 => KEY_ESCAPE,
                0x0e => KEY_BACKSPACE,
                0x0f => KEY_TAB,
                0x1c => KEY_ENTER,
                0x38 => KEY_LEFT_ALT,
                0x3e => KEY_F4,
                _ => {
                    let character = ascii_for_scan(scan, self.shift, self.caps_lock)?;
                    character as u16
                }
            }
        };
        Some(InputEvent::Key { code, pressed })
    }
}

#[derive(Default)]
pub struct Ps2MouseDecoder {
    packet: [u8; 3],
    packet_len: usize,
}

impl Ps2MouseDecoder {
    pub fn decode(&mut self, byte: u8) -> Option<InputEvent> {
        if self.packet_len == 0 && byte & 0x08 == 0 {
            return None;
        }
        self.packet[self.packet_len] = byte;
        self.packet_len += 1;
        if self.packet_len < self.packet.len() {
            return None;
        }
        self.packet_len = 0;
        let header = self.packet[0];
        let delta_x = if header & 0x40 != 0 {
            0
        } else {
            self.packet[1] as i8 as i16
        };
        let delta_y = if header & 0x80 != 0 {
            0
        } else {
            -(self.packet[2] as i8 as i16)
        };
        Some(InputEvent::Pointer {
            delta_x,
            delta_y,
            buttons: header & 0x07,
        })
    }
}

fn ascii_for_scan(scan: u8, shift: bool, caps_lock: bool) -> Option<u8> {
    let (plain, shifted) = match scan {
        0x02..=0x0b => {
            const NORMAL: [u8; 10] = *b"1234567890";
            const SHIFTED: [u8; 10] = *b"!@#$%^&*()";
            return Some(if shift {
                SHIFTED[(scan - 2) as usize]
            } else {
                NORMAL[(scan - 2) as usize]
            });
        }
        0x10 => (b'q', b'Q'),
        0x11 => (b'w', b'W'),
        0x12 => (b'e', b'E'),
        0x13 => (b'r', b'R'),
        0x14 => (b't', b'T'),
        0x15 => (b'y', b'Y'),
        0x16 => (b'u', b'U'),
        0x17 => (b'i', b'I'),
        0x18 => (b'o', b'O'),
        0x19 => (b'p', b'P'),
        0x1e => (b'a', b'A'),
        0x1f => (b's', b'S'),
        0x20 => (b'd', b'D'),
        0x21 => (b'f', b'F'),
        0x22 => (b'g', b'G'),
        0x23 => (b'h', b'H'),
        0x24 => (b'j', b'J'),
        0x25 => (b'k', b'K'),
        0x26 => (b'l', b'L'),
        0x2c => (b'z', b'Z'),
        0x2d => (b'x', b'X'),
        0x2e => (b'c', b'C'),
        0x2f => (b'v', b'V'),
        0x30 => (b'b', b'B'),
        0x31 => (b'n', b'N'),
        0x32 => (b'm', b'M'),
        0x39 => (b' ', b' '),
        0x0c => (b'-', b'_'),
        0x0d => (b'=', b'+'),
        0x1a => (b'[', b'{'),
        0x1b => (b']', b'}'),
        0x27 => (b';', b':'),
        0x28 => (b'\'', b'"'),
        0x29 => (b'`', b'~'),
        0x2b => (b'\\', b'|'),
        0x33 => (b',', b'<'),
        0x34 => (b'.', b'>'),
        0x35 => (b'/', b'?'),
        _ => return None,
    };
    if plain.is_ascii_lowercase() {
        Some(if shift ^ caps_lock { shifted } else { plain })
    } else if shift {
        Some(shifted)
    } else {
        Some(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_set1_keys_modifiers_and_release_edges() {
        let mut keyboard = Set1KeyboardDecoder::default();
        assert_eq!(
            keyboard.decode(0x1e),
            Some(InputEvent::Key {
                code: b'a' as u16,
                pressed: true
            })
        );
        assert_eq!(
            keyboard.decode(0x9e),
            Some(InputEvent::Key {
                code: b'a' as u16,
                pressed: false
            })
        );
        assert_eq!(keyboard.decode(0x2a), None);
        assert_eq!(
            keyboard.decode(0x02),
            Some(InputEvent::Key {
                code: b'!' as u16,
                pressed: true
            })
        );
        assert_eq!(keyboard.decode(0xaa), None);
        assert_eq!(keyboard.decode(0xe0), None);
        assert_eq!(
            keyboard.decode(0x4b),
            Some(InputEvent::Key {
                code: KEY_LEFT,
                pressed: true
            })
        );
    }

    #[test]
    fn assembles_real_three_byte_mouse_packets() {
        let mut mouse = Ps2MouseDecoder::default();
        assert_eq!(mouse.decode(0x09), None);
        assert_eq!(mouse.decode(5), None);
        assert_eq!(
            mouse.decode(3),
            Some(InputEvent::Pointer {
                delta_x: 5,
                delta_y: -3,
                buttons: 1
            })
        );
        assert_eq!(mouse.decode(0), None);
    }
}
