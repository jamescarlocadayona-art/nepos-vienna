#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectSettings {
    pub gain_percent: u8,
    pub bass_percent: u8,
    pub treble_percent: u8,
    pub balance_left: u8,
    pub balance_right: u8,
    pub normalize: bool,
}

impl EffectSettings {
    pub const fn neutral() -> Self {
        Self {
            gain_percent: 100,
            bass_percent: 100,
            treble_percent: 100,
            balance_left: 100,
            balance_right: 100,
            normalize: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioEffect {
    Gain,
    Bass,
    Treble,
    Balance,
    Normalize,
}

pub fn apply_gain(samples: &mut [i16], gain_percent: u8) {
    let gain = gain_percent.min(200) as i32;
    for sample in samples {
        *sample = ((*sample as i32 * gain) / 100).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    }
}

pub fn apply_balance(samples: &mut [i16], left: u8, right: u8) {
    let left = left.min(100) as i32;
    let right = right.min(100) as i32;
    for (index, sample) in samples.iter_mut().enumerate() {
        let volume = if index % 2 == 0 { left } else { right };
        *sample = ((*sample as i32 * volume) / 100).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_and_balance_are_bounded() {
        let mut samples = [10000i16, 10000];
        apply_gain(&mut samples, 200);
        assert_eq!(samples, [20000, 20000]);
        apply_balance(&mut samples, 50, 25);
        assert_eq!(samples, [10000, 5000]);
    }
}
