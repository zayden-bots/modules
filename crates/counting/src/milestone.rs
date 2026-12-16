#[must_use]
pub fn milestone(value: i64) -> Option<&'static str> {
    if value <= 0 {
        return None;
    }
    match value {
        69 => return Some("😏"),
        420 => return Some("🌿"),
        100 => return Some("💯"),
        777 => return Some("🎰"),
        1337 => return Some("😎"),
        1234 | 12_345 | 123_456 | 1_234_567 => return Some("🔢"),
        _ => {},
    }
    let digits = value.to_string();
    if digits.len() < 3 {
        return None;
    }
    let bytes = digits.as_bytes();
    if bytes.first() == Some(&b'1') && bytes.iter().skip(1).all(|&b| b == b'0') {
        return Some("🎊");
    }
    if bytes.windows(2).all(|pair| pair.first() == pair.get(1)) {
        return Some("✨");
    }
    if bytes.iter().eq(bytes.iter().rev()) {
        return Some("🪞");
    }
    None
}
