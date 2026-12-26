//! Nix's own base 32, which leaves out e, o, t and u and starts from the last byte.

const DIGITS: &[u8; 32] = b"0123456789abcdfghijklmnpqrsvwxyz";

pub fn is_digit(byte: u8) -> bool {
    DIGITS.contains(&byte)
}

pub fn encode(bytes: &[u8]) -> String {
    let length = (bytes.len() * 8).div_ceil(5);
    (0..length)
        .rev()
        .map(|position| {
            let bit = position * 5;
            let (index, shift) = (bit / 8, bit % 8);
            let next = bytes.get(index + 1).copied().unwrap_or(0);
            let pair = u16::from_le_bytes([bytes[index], next]);
            char::from(DIGITS[usize::from(pair >> shift & 31)])
        })
        .collect()
}

/// Nothing if the text is not exactly `N` bytes.
pub fn decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != (N * 8).div_ceil(5) {
        return None;
    }
    let mut bytes = [0; N];
    for (position, character) in text.bytes().rev().enumerate() {
        let digit = DIGITS.iter().position(|d| *d == character)? as u16;
        let bit = position * 5;
        let (index, shift) = (bit / 8, bit % 8);
        let [low, high] = (digit << shift).to_le_bytes();
        bytes[index] |= low;
        match bytes.get_mut(index + 1) {
            Some(next) => *next |= high,
            None if high != 0 => return None,
            None => {}
        }
    }
    Some(bytes)
}
