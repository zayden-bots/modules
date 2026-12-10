use std::iter::Peekable;
use std::str::CharIndices;

use super::rational::Rational;

const MAX_FRACTION_DIGITS: u32 = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Func {
    Sqrt,
    Cbrt,
    Abs,
    Min,
    Max,
    Gcd,
    Lcm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    variant_size_differences,
    reason = "Token::Num is short-lived and tokens are capped at MAX_TOKENS"
)]
pub(super) enum Token {
    Num { value: Rational, plain: bool },
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Bang,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Func(Func),
}

type Chars<'a> = Peekable<CharIndices<'a>>;

fn push_digit(value: i64, radix: u32, digit: char) -> Option<i64> {
    value
        .checked_mul(i64::from(radix))?
        .checked_add(i64::from(digit.to_digit(radix)?))
}

fn push_decimal(value: i128, digit: char) -> Option<i128> {
    value.checked_mul(10)?.checked_add(i128::from(digit.to_digit(10)?))
}

fn vulgar(c: char) -> Option<Rational> {
    let (numer, denom) = match c {
        '\u{bd}' => (1, 2),
        '\u{bc}' => (1, 4),
        '\u{be}' => (3, 4),
        '\u{2150}' => (1, 7),
        '\u{2151}' => (1, 9),
        '\u{2152}' => (1, 10),
        '\u{2153}' => (1, 3),
        '\u{2154}' => (2, 3),
        '\u{2155}' => (1, 5),
        '\u{2156}' => (2, 5),
        '\u{2157}' => (3, 5),
        '\u{2158}' => (4, 5),
        '\u{2159}' => (1, 6),
        '\u{215a}' => (5, 6),
        '\u{215b}' => (1, 8),
        '\u{215c}' => (3, 8),
        '\u{215d}' => (5, 8),
        '\u{215e}' => (7, 8),
        _ => return None,
    };
    Rational::new(numer, denom).ok()
}

fn next_vulgar(chars: &mut Chars<'_>) -> Option<Rational> {
    let &(_, c) = chars.peek()?;
    let value = vulgar(c)?;
    chars.next();
    Some(value)
}

fn has_repeat(chars: &Chars<'_>) -> bool {
    let mut ahead = chars.clone();
    if ahead.next().map(|(_, c)| c) != Some('(') {
        return false;
    }
    let mut digits = 0_usize;
    while ahead.next_if(|&(_, d)| d.is_ascii_digit()).is_some() {
        digits += 1;
    }
    digits > 0 && ahead.next().map(|(_, c)| c) == Some(')')
}

fn has_fraction(chars: &Chars<'_>) -> bool {
    let mut ahead = chars.clone();
    if ahead.next().map(|(_, c)| c) != Some('.') {
        return false;
    }
    ahead.peek().is_some_and(|&(_, c)| c.is_ascii_digit()) || has_repeat(&ahead)
}

const fn pow10(exp: u32) -> Option<i128> {
    10_i128.checked_pow(exp)
}

fn lex_fraction(chars: &mut Chars<'_>) -> Option<Rational> {
    let (mut fraction, mut short) = (0_i128, 0_u32);
    while let Some((_, d)) = chars.next_if(|&(_, d)| d.is_ascii_digit()) {
        fraction = push_decimal(fraction, d)?;
        short += 1;
        if short > MAX_FRACTION_DIGITS {
            return None;
        }
    }
    let (mut repeat, mut long) = (0_i128, 0_u32);
    if has_repeat(chars) {
        chars.next();
        while let Some((_, d)) = chars.next_if(|&(_, d)| d.is_ascii_digit()) {
            repeat = push_decimal(repeat, d)?;
            long += 1;
            if short + long > MAX_FRACTION_DIGITS {
                return None;
            }
        }
        chars.next();
    }
    let nines = if long == 0 { 1 } else { pow10(long)?.checked_sub(1)? };
    let numer = fraction.checked_mul(nines)?.checked_add(repeat)?;
    let denom = pow10(short)?.checked_mul(nines)?;
    Rational::new(numer, denom).ok()
}

fn lex_number(first: char, chars: &mut Chars<'_>) -> Option<Token> {
    if first == '0' {
        let radix = match chars.peek().map(|&(_, c)| c.to_ascii_lowercase()) {
            Some('x') => 16,
            Some('b') => 2,
            Some('o') => 8,
            _ => 0,
        };
        let mut ahead = chars.clone();
        ahead.next();
        if radix != 0 && ahead.peek().is_some_and(|&(_, d)| d.is_digit(radix)) {
            chars.next();
            let mut value = 0_i64;
            while let Some((_, d)) = chars.next_if(|&(_, d)| d.is_digit(radix)) {
                value = push_digit(value, radix, d)?;
            }
            if next_vulgar(chars).is_some() {
                return None;
            }
            let value = Rational::integer(i128::from(value)).ok()?;
            return Some(Token::Num { value, plain: false });
        }
    }

    let mut value = push_digit(0, 10, first)?;
    let mut len = 1_usize;
    while let Some((_, d)) = chars.next_if(|&(_, d)| d.is_ascii_digit()) {
        value = push_digit(value, 10, d)?;
        len += 1;
    }
    if len > 1 && first == '0' {
        return None;
    }
    let whole = Rational::integer(i128::from(value)).ok()?;

    if has_fraction(chars) {
        chars.next();
        let value = whole.add(lex_fraction(chars)?).ok()?;
        if next_vulgar(chars).is_some() {
            return None;
        }
        return Some(Token::Num { value, plain: false });
    }
    if let Some(fraction) = next_vulgar(chars) {
        let value = whole.add(fraction).ok()?;
        return Some(Token::Num { value, plain: false });
    }
    Some(Token::Num { value: whole, plain: true })
}

fn lex_word(first: char, chars: &mut Chars<'_>) -> Option<Token> {
    let mut word = String::from(first.to_ascii_lowercase());
    while let Some((_, c)) = chars.next_if(|&(_, c)| c.is_ascii_alphabetic()) {
        word.push(c.to_ascii_lowercase());
    }
    match word.as_str() {
        "x" => Some(Token::Star),
        "mod" => Some(Token::Percent),
        "sqrt" => Some(Token::Func(Func::Sqrt)),
        "cbrt" => Some(Token::Func(Func::Cbrt)),
        "abs" => Some(Token::Func(Func::Abs)),
        "min" => Some(Token::Func(Func::Min)),
        "max" => Some(Token::Func(Func::Max)),
        "gcd" => Some(Token::Func(Func::Gcd)),
        "lcm" => Some(Token::Func(Func::Lcm)),
        _ => None,
    }
}

pub(super) fn lex(input: &str) -> Result<Vec<Token>, usize> {
    let mut tokens = Vec::new();
    let mut chars = input.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let token = match c {
            c if c.is_whitespace() => continue,
            '+' => Some(Token::Plus),
            '-' => Some(Token::Minus),
            '*' => Some(if chars.next_if(|&(_, n)| n == '*').is_some() {
                Token::Caret
            } else {
                Token::Star
            }),
            '\u{d7}' | '\u{b7}' => Some(Token::Star),
            '/' | '\u{f7}' => Some(Token::Slash),
            '%' => Some(Token::Percent),
            '^' => Some(Token::Caret),
            '!' => Some(Token::Bang),
            '(' => Some(Token::LParen),
            ')' => Some(Token::RParen),
            '[' => Some(Token::LBracket),
            ']' => Some(Token::RBracket),
            ',' => Some(Token::Comma),
            '0'..='9' => lex_number(c, &mut chars),
            '.' if chars.peek().is_some_and(|&(_, n)| n.is_ascii_digit()) => {
                lex_fraction(&mut chars)
                    .filter(|_| next_vulgar(&mut chars).is_none())
                    .map(|value| Token::Num { value, plain: false })
            },
            c if c.is_ascii_alphabetic() => lex_word(c, &mut chars),
            _ => vulgar(c).map(|value| Token::Num { value, plain: false }),
        };
        tokens.push(token.ok_or(i)?);
    }
    Ok(tokens)
}
