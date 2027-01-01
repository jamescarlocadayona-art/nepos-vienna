pub fn sha256_hex(input: &[u8]) -> [u8; 64] {
    let hash = crate::applications::sha256(input);
    let hex = b"0123456789abcdef";
    let mut output = [0u8; 64];
    for (index, byte) in hash.iter().enumerate() {
        output[index * 2] = hex[(byte >> 4) as usize];
        output[index * 2 + 1] = hex[(byte & 0xf) as usize];
    }
    output
}

pub fn duplicate_by_checksum<'a>(left: &[u8], right: &[u8]) -> bool {
    sha256_hex(left) == sha256_hex(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_and_duplicate_checks_are_deterministic() {
        assert_eq!(sha256_hex(b"same"), sha256_hex(b"same"));
        assert!(duplicate_by_checksum(b"same", b"same"));
        assert!(!duplicate_by_checksum(b"same", b"different"));
    }
}
