use crate::arch::x86_64::port::{inb, outb};

const INDEX: u16 = 0x70;
const DATA: u16 = 0x71;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RtcTime {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub day: u8,
    pub month: u8,
    pub year: u16,
}

impl RtcTime {
    pub fn format_clock(self, output: &mut [u8; 5]) -> Option<&str> {
        if self.hour > 23 || self.minute > 59 {
            return None;
        }
        output[0] = b'0' + self.hour / 10;
        output[1] = b'0' + self.hour % 10;
        output[2] = b':';
        output[3] = b'0' + self.minute / 10;
        output[4] = b'0' + self.minute % 10;
        core::str::from_utf8(output).ok()
    }

    pub fn format_date(self, output: &mut [u8; 8]) -> Option<&str> {
        if self.day == 0 || self.day > 31 || self.month == 0 || self.month > 12 || self.year > 9999
        {
            return None;
        }
        let year = self.year % 100;
        output[0] = b'0' + self.day / 10;
        output[1] = b'0' + self.day % 10;
        output[2] = b'-';
        output[3] = b'0' + self.month / 10;
        output[4] = b'0' + self.month % 10;
        output[5] = b'-';
        output[6] = b'0' + (year / 10) as u8;
        output[7] = b'0' + (year % 10) as u8;
        core::str::from_utf8(output).ok()
    }
}

pub fn read_time() -> Option<RtcTime> {
    for _ in 0..100 {
        if read_register(0x0a) & 0x80 != 0 {
            core::hint::spin_loop();
            continue;
        }
        let first = read_snapshot();
        if read_register(0x0a) & 0x80 != 0 {
            continue;
        }
        let second = read_snapshot();
        if first != second {
            continue;
        }
        let status_b = read_register(0x0b);
        let binary = status_b & 0x04 != 0;
        let twenty_four_hour = status_b & 0x02 != 0;
        let pm = first.hour & 0x80 != 0;
        let mut hour = first.hour & 0x7f;
        let mut minute = first.minute;
        let mut second = first.second;
        let mut day = first.day;
        let mut month = first.month;
        let mut year = first.year;
        if !binary {
            hour = bcd(hour)?;
            minute = bcd(minute)?;
            second = bcd(second)?;
            day = bcd(day)?;
            month = bcd(month)?;
            year = bcd(year)?;
        }
        if !twenty_four_hour {
            if hour == 12 {
                hour = 0;
            }
            if pm {
                hour = hour.checked_add(12)?;
            }
        }
        if hour > 23
            || minute > 59
            || second > 60
            || day == 0
            || day > 31
            || month == 0
            || month > 12
        {
            return None;
        }
        return Some(RtcTime {
            hour,
            minute,
            second,
            day,
            month,
            year: 2000 + year as u16,
        });
    }
    None
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Snapshot {
    second: u8,
    minute: u8,
    hour: u8,
    day: u8,
    month: u8,
    year: u8,
}

fn read_snapshot() -> Snapshot {
    Snapshot {
        second: read_register(0x00),
        minute: read_register(0x02),
        hour: read_register(0x04),
        day: read_register(0x07),
        month: read_register(0x08),
        year: read_register(0x09),
    }
}

fn read_register(register: u8) -> u8 {
    // SAFETY: CMOS RTC index/data ports are available at ring 0; each access is bounded.
    unsafe {
        outb(INDEX, register);
        inb(DATA)
    }
}

fn bcd(value: u8) -> Option<u8> {
    let high = value >> 4;
    let low = value & 0x0f;
    if high > 9 || low > 9 {
        return None;
    }
    Some(high * 10 + low)
}
