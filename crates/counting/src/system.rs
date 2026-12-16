const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty",
    "ninety",
];
const SCALES: [&str; 7] =
    ["", "thousand", "million", "billion", "trillion", "quadrillion", "quintillion"];
const ROMAN: [(i64, &str); 13] = [
    (1000, "M"),
    (900, "CM"),
    (500, "D"),
    (400, "CD"),
    (100, "C"),
    (90, "XC"),
    (50, "L"),
    (40, "XL"),
    (10, "X"),
    (9, "IX"),
    (5, "V"),
    (4, "IV"),
    (1, "I"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NumberSystem {
    #[default]
    Decimal,
    Tenths,
    Binary,
    Octal,
    Hex,
    Base36,
    Base64,
    Roman,
    Letters,
    Words,
    Time,
}

impl NumberSystem {
    pub const ALL: [Self; 11] = [
        Self::Decimal,
        Self::Tenths,
        Self::Binary,
        Self::Octal,
        Self::Hex,
        Self::Base36,
        Self::Base64,
        Self::Roman,
        Self::Letters,
        Self::Words,
        Self::Time,
    ];

    #[must_use]
    pub const fn as_db(self) -> &'static str {
        match self {
            Self::Decimal => "decimal",
            Self::Tenths => "tenths",
            Self::Binary => "binary",
            Self::Octal => "octal",
            Self::Hex => "hex",
            Self::Base36 => "base36",
            Self::Base64 => "base64",
            Self::Roman => "roman",
            Self::Letters => "letters",
            Self::Words => "words",
            Self::Time => "time",
        }
    }

    #[must_use]
    pub fn from_db(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|system| system.as_db() == s)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Decimal => "Decimal",
            Self::Tenths => "Decimals (0.1)",
            Self::Binary => "Binary",
            Self::Octal => "Octal",
            Self::Hex => "Hex",
            Self::Base36 => "Base 36",
            Self::Base64 => "Base 64",
            Self::Roman => "Roman",
            Self::Letters => "Letters",
            Self::Words => "Words",
            Self::Time => "Time (00:01)",
        }
    }

    #[must_use]
    pub const fn allows_math(self) -> bool {
        matches!(self, Self::Decimal | Self::Tenths)
    }

    #[must_use]
    pub const fn scale(self) -> i64 {
        match self {
            Self::Tenths => 10,
            Self::Decimal
            | Self::Binary
            | Self::Octal
            | Self::Hex
            | Self::Base36
            | Self::Base64
            | Self::Roman
            | Self::Letters
            | Self::Words
            | Self::Time => 1,
        }
    }

    const fn radix(self) -> u32 {
        match self {
            Self::Decimal
            | Self::Tenths
            | Self::Base64
            | Self::Time
            | Self::Roman
            | Self::Letters
            | Self::Words => 10,
            Self::Binary => 2,
            Self::Octal => 8,
            Self::Hex => 16,
            Self::Base36 => 36,
        }
    }

    #[must_use]
    pub fn represents(self, n: i64) -> bool {
        match self {
            Self::Decimal
            | Self::Binary
            | Self::Octal
            | Self::Hex
            | Self::Base36
            | Self::Tenths
            | Self::Base64 => true,
            Self::Time => n >= 0,
            Self::Roman => (1..=3999).contains(&n),
            Self::Letters => n >= 1,
            Self::Words => n != i64::MIN,
        }
    }

    #[must_use]
    pub fn format(self, n: i64) -> String {
        if !self.represents(n) {
            return n.to_string();
        }
        match self {
            Self::Roman => format_roman(n),
            Self::Letters => format_letters(n),
            Self::Words => format_words(n),
            Self::Tenths => format_tenths(n),
            Self::Time => format_time(n),
            Self::Base64 => encode_base64(n.to_string().as_bytes()),
            Self::Decimal
            | Self::Binary
            | Self::Octal
            | Self::Hex
            | Self::Base36 => format_radix(n, self.radix()),
        }
    }

    #[must_use]
    pub fn parse(self, s: &str) -> Option<i64> {
        if s.trim().len() != s.len() {
            return None;
        }
        match self {
            Self::Decimal => parse_radix(s, 10, None),
            Self::Binary => parse_radix(s, 2, Some(b'b')),
            Self::Octal => parse_radix(s, 8, Some(b'o')),
            Self::Hex => parse_radix(s, 16, Some(b'x')),
            Self::Base36 => parse_radix(s, 36, None),
            Self::Roman => parse_roman(s),
            Self::Letters => parse_letters(s),
            Self::Words => parse_words(s),
            Self::Tenths => parse_tenths(s),
            Self::Time => parse_time(s),
            Self::Base64 => parse_base64(s),
        }
    }
}

fn format_tenths(n: i64) -> String {
    let a = n.unsigned_abs();
    let sign = if n < 0 { "-" } else { "" };
    format!("{sign}{}.{}", a / 10, a % 10)
}

fn parse_tenths(s: &str) -> Option<i64> {
    if s.len() > 24 {
        return None;
    }
    let (negative, rest) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    if !int.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if int.is_empty() && frac.is_none_or(str::is_empty) {
        return None;
    }
    if int.len() > 1 && int.starts_with('0') {
        return None;
    }
    let tenth = match frac {
        None => 0,
        Some(f) => {
            let bytes = f.as_bytes();
            let (first, tail) = bytes.split_first()?;
            if bytes.len() > 6
                || !first.is_ascii_digit()
                || !tail.iter().all(|&b| b == b'0')
            {
                return None;
            }
            i64::from(first - b'0')
        },
    };
    let whole = if int.is_empty() { 0 } else { int.parse::<i64>().ok()? };
    let magnitude = whole.checked_mul(10)?.checked_add(tenth)?;
    if negative {
        if magnitude == 0 {
            return None;
        }
        magnitude.checked_neg()
    } else {
        Some(magnitude)
    }
}

fn format_time(n: i64) -> String {
    let days = n / 86_400;
    let hours = n / 3600 % 24;
    let mins = n / 60 % 60;
    let secs = n % 60;
    if n < 3600 {
        format!("{mins:02}:{secs:02}")
    } else if n < 86_400 {
        format!("{hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{days}d:{hours:02}:{mins:02}:{secs:02}")
    }
}

fn parse_time(s: &str) -> Option<i64> {
    if s.len() > 32 || !s.is_ascii() {
        return None;
    }
    let (days, rest) = match s.split_once("d:") {
        Some((d, rest)) => {
            if d.is_empty()
                || d.len() > 15
                || d.starts_with('0')
                || !d.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            (Some(d.parse::<i64>().ok()?), rest)
        },
        None => (None, s),
    };
    let fields: Vec<&str> = rest.split(':').collect();
    let count_ok = if days.is_some() {
        fields.len() == 3
    } else {
        matches!(fields.len(), 2 | 3)
    };
    if !count_ok {
        return None;
    }
    for (i, f) in fields.iter().enumerate() {
        let len_ok = if i == 0 { matches!(f.len(), 1 | 2) } else { f.len() == 2 };
        if !len_ok || !f.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    let nums =
        fields.iter().map(|f| f.parse::<i64>().ok()).collect::<Option<Vec<_>>>()?;
    let (h, m, sec) = match nums.as_slice() {
        [m, s] => (0, *m, *s),
        [h, m, s] => (*h, *m, *s),
        _ => return None,
    };
    if h > 23 || m > 59 || sec > 59 {
        return None;
    }
    let clock = h * 3600 + m * 60 + sec;
    match days {
        Some(d) => d.checked_mul(86_400)?.checked_add(clock),
        None => Some(clock),
    }
}

const B64: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk.first().copied().unwrap_or(0));
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let group = (b0 << 16) | (b1 << 8) | b2;
        let sextet = |shift: u32| {
            let idx = usize::try_from((group >> shift) & 63).unwrap_or(0);
            char::from(B64.get(idx).copied().unwrap_or(b'A'))
        };
        out.push(sextet(18));
        out.push(sextet(12));
        out.push(if chunk.len() > 1 { sextet(6) } else { '=' });
        out.push(if chunk.len() > 2 { sextet(0) } else { '=' });
    }
    out
}

fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3 + 3);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for b in s.bytes() {
        let v = u32::try_from(B64.iter().position(|&c| c == b)?).ok()?;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
        }
    }
    Some(out)
}

fn parse_base64(s: &str) -> Option<i64> {
    if !(2..=32).contains(&s.len()) || !s.is_ascii() {
        return None;
    }
    let body = s.trim_end_matches('=');
    let padding = s.len() - body.len();
    if padding > 2 || (padding > 0 && !s.len().is_multiple_of(4)) {
        return None;
    }
    if body.len() % 4 == 1 {
        return None;
    }
    let bytes = decode_base64(body)?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty()
        || digits.len() > 19
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.starts_with('0') && text != "0")
    {
        return None;
    }
    let n = text.parse::<i64>().ok()?;
    let canonical = encode_base64(n.to_string().as_bytes());
    let matches = if padding > 0 {
        canonical == s
    } else {
        canonical.trim_end_matches('=') == s
    };
    matches.then_some(n)
}

fn format_radix(n: i64, radix: u32) -> String {
    let base = u64::from(radix);
    let mut abs = n.unsigned_abs();
    let mut digits = Vec::new();
    loop {
        let digit = u32::try_from(abs % base).unwrap_or(0);
        digits.push(char::from_digit(digit, radix).unwrap_or('0'));
        abs /= base;
        if abs == 0 {
            break;
        }
    }
    if n < 0 {
        digits.push('-');
    }
    digits.iter().rev().collect()
}

fn parse_radix(s: &str, radix: u32, prefix: Option<u8>) -> Option<i64> {
    let (negative, rest) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
    let digits = match (prefix, rest.as_bytes()) {
        (Some(p), [b'0', x, ..]) if x.to_ascii_lowercase() == p => rest.get(2..)?,
        _ => rest,
    };
    if digits.is_empty() || digits.len() > 64 {
        return None;
    }
    if digits.starts_with('0') && digits != "0" {
        return None;
    }
    if negative && digits == "0" {
        return None;
    }
    let mut acc: i128 = 0;
    for c in digits.chars() {
        let digit = c.to_digit(radix)?;
        acc = acc.checked_mul(i128::from(radix))?.checked_add(i128::from(digit))?;
    }
    i64::try_from(if negative { -acc } else { acc }).ok()
}

fn format_roman(mut n: i64) -> String {
    let mut out = String::new();
    for (value, symbol) in ROMAN {
        while n >= value {
            out.push_str(symbol);
            n -= value;
        }
    }
    out
}

const fn roman_value(b: u8) -> i64 {
    match b {
        b'I' => 1,
        b'V' => 5,
        b'X' => 10,
        b'L' => 50,
        b'C' => 100,
        b'D' => 500,
        _ => 1000,
    }
}

fn parse_roman(s: &str) -> Option<i64> {
    if s.is_empty()
        || s.len() > 15
        || !s.bytes().all(|b| b"IVXLCDMivxlcdm".contains(&b))
    {
        return None;
    }
    let upper = s.to_ascii_uppercase();
    let values: Vec<i64> = upper.bytes().map(roman_value).collect();
    let mut total = 0;
    for (i, &value) in values.iter().enumerate() {
        if values.get(i + 1).is_some_and(|&next| next > value) {
            total -= value;
        } else {
            total += value;
        }
    }
    Some(total).filter(|&t| (1..=3999).contains(&t) && format_roman(t) == upper)
}

fn format_letters(mut n: i64) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(char::from(b'a' + u8::try_from(n % 26).unwrap_or(0)));
        n /= 26;
    }
    out.iter().rev().collect()
}

fn parse_letters(s: &str) -> Option<i64> {
    if s.is_empty() || s.len() > 14 || !s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut acc: i64 = 0;
    for b in s.bytes() {
        let digit = i64::from(b.to_ascii_lowercase() - b'a') + 1;
        acc = acc.checked_mul(26)?.checked_add(digit)?;
    }
    Some(acc).filter(|&n| n >= 1)
}

fn word(table: &[&'static str], index: u64) -> &'static str {
    usize::try_from(index)
        .ok()
        .and_then(|i| table.get(i).copied())
        .unwrap_or_default()
}

fn group_words(group: u64) -> String {
    let mut parts = Vec::new();
    let hundreds = group / 100;
    let rest = group % 100;
    if hundreds > 0 {
        parts.push(format!("{} hundred", word(&ONES, hundreds)));
    }
    if rest >= 20 {
        let tens = word(&TENS, rest / 10);
        let unit = rest % 10;
        parts.push(if unit > 0 {
            format!("{tens}-{}", word(&ONES, unit))
        } else {
            tens.to_owned()
        });
    } else if rest > 0 {
        parts.push(word(&ONES, rest).to_owned());
    }
    parts.join(" ")
}

fn format_words(n: i64) -> String {
    if n == 0 {
        return "zero".to_owned();
    }
    let mut abs = n.unsigned_abs();
    let mut groups = Vec::new();
    let mut scale = 0;
    while abs > 0 {
        let group = abs % 1000;
        abs /= 1000;
        if group > 0 {
            let scale_word = word(&SCALES, scale);
            groups.push(if scale_word.is_empty() {
                group_words(group)
            } else {
                format!("{} {scale_word}", group_words(group))
            });
        }
        scale += 1;
    }
    groups.reverse();
    let body = groups.join(" ");
    if n < 0 { format!("minus {body}") } else { body }
}

fn small_value(token: &str) -> Option<i64> {
    let value =
        ONES.iter().position(|w| *w == token).filter(|&i| i > 0).or_else(|| {
            TENS.iter().position(|w| *w == token).filter(|&i| i >= 2).map(|i| i * 10)
        })?;
    i64::try_from(value).ok()
}

fn scale_value(token: &str) -> Option<i64> {
    let index = SCALES.iter().position(|w| *w == token).filter(|&i| i > 0)?;
    1000_i64.checked_pow(u32::try_from(index).ok()?)
}

pub(crate) fn continues_number(token: &str) -> bool {
    let lower = token
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
        .replace('-', " ");
    lower.split_whitespace().next().is_some_and(|word| {
        small_value(word).is_some()
            || scale_value(word).is_some()
            || matches!(word, "zero" | "hundred" | "and" | "minus" | "negative")
    })
}

fn parse_words(s: &str) -> Option<i64> {
    if s.len() > 512 {
        return None;
    }
    let lower = s.to_lowercase();
    let spaced = lower.replace(['-', ','], " ");
    let raw: Vec<&str> = spaced.split_whitespace().collect();
    if raw.is_empty() || raw.len() > 64 {
        return None;
    }

    let mut tokens: Vec<&str> = Vec::with_capacity(raw.len());
    for (i, &token) in raw.iter().enumerate() {
        match token {
            "negative" | "minus" => {
                if i != 0 {
                    return None;
                }
                tokens.push("minus");
            },
            "and" => {
                let after_big = i
                    .checked_sub(1)
                    .and_then(|prev| raw.get(prev))
                    .is_some_and(|&p| p == "hundred" || scale_value(p).is_some());
                if !after_big || i + 1 == raw.len() {
                    return None;
                }
            },
            _ => tokens.push(token),
        }
    }

    let (negative, body) = match tokens.split_first() {
        Some((&"minus", rest)) => (true, rest),
        _ => (false, tokens.as_slice()),
    };
    if body.is_empty() {
        return None;
    }
    if body == ["zero"] {
        return (!negative).then_some(0);
    }

    let mut total: i64 = 0;
    let mut group: i64 = 0;
    for &token in body {
        if let Some(value) = small_value(token) {
            group = group.checked_add(value)?;
        } else if token == "hundred" {
            if !(1..=9).contains(&group) {
                return None;
            }
            group *= 100;
        } else {
            let scale = scale_value(token)?;
            if group < 1 {
                return None;
            }
            total = total.checked_add(group.checked_mul(scale)?)?;
            group = 0;
        }
    }
    let magnitude = total.checked_add(group)?;
    let value =
        if negative { -Some(magnitude).filter(|&m| m > 0)? } else { magnitude };

    let canonical = format_words(value).replace('-', " ");
    canonical.split_whitespace().eq(tokens.iter().copied()).then_some(value)
}
