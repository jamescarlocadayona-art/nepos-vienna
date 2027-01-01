pub fn decode_signature(signature: u32) -> (u16, u8, u8) {
    let base_family = ((signature >> 8) & 0xf) as u8;
    let extended_family = ((signature >> 20) & 0xff) as u8;
    let base_model = ((signature >> 4) & 0xf) as u8;
    let extended_model = ((signature >> 16) & 0xf) as u8;
    let family = if base_family == 0xf {
        base_family as u16 + extended_family as u16
    } else {
        base_family as u16
    };
    let model = if matches!(base_family, 0x6 | 0xf) {
        base_model | (extended_model << 4)
    } else {
        base_model
    };
    (family, model, (signature & 0xf) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_extended_family_and_model_without_truncation() {
        let signature = (0xff << 20) | (0xa << 16) | (0xf << 8) | (0x5 << 4) | 0x3;
        assert_eq!(decode_signature(signature), (270, 0xa5, 3));
    }

    #[test]
    fn keeps_legacy_family_and_model_fields_for_other_families() {
        let signature = (0x7 << 8) | (0x3 << 4) | 0x2;
        assert_eq!(decode_signature(signature), (7, 3, 2));
    }
}
