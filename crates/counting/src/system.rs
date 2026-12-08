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
    Binary,
    Octal,
    Hex,
    Base36,
    Roman,
    Letters,
    Words,
}

impl NumberSystem {
    pub const ALL: [Self; 8] = [
        Self::Decimal,
        Self::Binary,
        Self::Octal,
        Self::Hex,
        Self::Base36,
        Self::Roman,
        Self::Letters,
        Self::Words,
    ];

    #[must_use]
    pub const fn as_db(self) -> &'static str {
        match self {
            Self::Decimal => "decimal",
            Self::Binary => "binary",
            Self::Octal => "octal",
            Self::Hex => "hex",
            Self::Base36 => "base36",
            Self::Roman => "roman",
            Self::Letters => "letters",
            Self::Words => "words",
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
            Self::Binary => "Binary",
            Self::Octal => "Octal",
            Self::Hex => "Hex",
            Self::Base36 => "Base 36",
            Self::Roman => "Roman",
            Self::Letters => "Letters",
            Self::Words => "Words",
        }
    }

    #[must_use]
    pub const fn allows_math(self) -> bool {
        matches!(self, Self::Decimal)
    }

    const fn radix(self) -> u32 {
        match self {
            Self::Decimal | Self::Roman | Self::Letters | Self::Words => 10,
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
            | Self::Base36 => true,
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
        }
    }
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
