#![expect(
    variant_size_differences,
    reason = "Token::Num is short-lived and tokens are capped at MAX_TOKENS"
)]

use std::iter::Peekable;
use std::str::CharIndices;

pub const MAX_INPUT_BYTES: usize = 120;
pub const MAX_TOKENS: usize = 64;
pub const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MathError {
    #[error("number too large")]
    Overflow,
    #[error("division by zero")]
    DivideByZero,
    #[error("not a whole number")]
    NotExact,
    #[error("exponent must be 0 to 63")]
    Exponent,
    #[error("factorial needs 0 to 20")]
    Factorial,
    #[error("no real root")]
    Domain,
    #[error("wrong number of arguments")]
    Arity,
    #[error("invalid expression")]
    Syntax,
    #[error("expression too long or too deep")]
    TooComplex,
    #[error("unrecognised input")]
    Lex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Evaluated {
    pub value: i64,
    pub used_math: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Func {
    Sqrt,
    Cbrt,
    Abs,
    Min,
    Max,
    Gcd,
    Lcm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Num { value: i64, plain: bool },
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
type Binary = fn(i64, i64) -> Result<i64, MathError>;

fn push_digit(value: i64, radix: u32, digit: char) -> Option<i64> {
    value
        .checked_mul(i64::from(radix))?
        .checked_add(i64::from(digit.to_digit(radix)?))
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
    Some(Token::Num { value, plain: true })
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

fn lex(input: &str) -> Result<Vec<Token>, usize> {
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
            c if c.is_ascii_alphabetic() => lex_word(c, &mut chars),
            _ => None,
        };
        tokens.push(token.ok_or(i)?);
    }
    Ok(tokens)
}

fn add(a: i64, b: i64) -> Result<i64, MathError> {
    a.checked_add(b).ok_or(MathError::Overflow)
}

fn sub(a: i64, b: i64) -> Result<i64, MathError> {
    a.checked_sub(b).ok_or(MathError::Overflow)
}

fn mul(a: i64, b: i64) -> Result<i64, MathError> {
    a.checked_mul(b).ok_or(MathError::Overflow)
}

fn divide(a: i64, b: i64) -> Result<i64, MathError> {
    if b == 0 {
        return Err(MathError::DivideByZero);
    }
    if a.checked_rem(b).ok_or(MathError::Overflow)? != 0 {
        return Err(MathError::NotExact);
    }
    a.checked_div(b).ok_or(MathError::Overflow)
}

fn remainder(a: i64, b: i64) -> Result<i64, MathError> {
    if b == 0 {
        return Err(MathError::DivideByZero);
    }
    a.checked_rem(b).ok_or(MathError::Overflow)
}

fn power(base: i64, exp: i64) -> Result<i64, MathError> {
    let Ok(exp) = u32::try_from(exp) else {
        return Err(MathError::Exponent);
    };
    if exp > 63 {
        return Err(MathError::Exponent);
    }
    base.checked_pow(exp).ok_or(MathError::Overflow)
}

fn factorial(n: i64) -> Result<i64, MathError> {
    if !(0..=20).contains(&n) {
        return Err(MathError::Factorial);
    }
    Ok((1..=n).product())
}

const fn square_root(n: i64) -> Result<i64, MathError> {
    if n < 0 {
        return Err(MathError::Domain);
    }
    let r = n.isqrt();
    if r * r != n {
        return Err(MathError::NotExact);
    }
    Ok(r)
}

fn cube_root(n: i64) -> Result<i64, MathError> {
    let target = n.unsigned_abs();
    let (mut lo, mut hi) = (0_u64, 2_097_152_u64);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if mid * mid * mid >= target {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    if lo * lo * lo != target {
        return Err(MathError::NotExact);
    }
    let root = i64::try_from(lo).ok().ok_or(MathError::Overflow)?;
    Ok(if n < 0 { -root } else { root })
}

fn absolute(n: i64) -> Result<i64, MathError> {
    n.checked_abs().ok_or(MathError::Overflow)
}

const fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn gcd(a: i64, b: i64) -> Result<i64, MathError> {
    i64::try_from(gcd_u64(a.unsigned_abs(), b.unsigned_abs()))
        .ok()
        .ok_or(MathError::Overflow)
}

fn lcm(a: i64, b: i64) -> Result<i64, MathError> {
    if a == 0 || b == 0 {
        return Ok(0);
    }
    (a / gcd(a, b)?)
        .checked_mul(b)
        .and_then(i64::checked_abs)
        .ok_or(MathError::Overflow)
}

fn unary(
    args: &[i64],
    f: fn(i64) -> Result<i64, MathError>,
) -> Result<i64, MathError> {
    let [n] = *args else {
        return Err(MathError::Arity);
    };
    f(n)
}

fn fold(args: &[i64], f: Binary) -> Result<i64, MathError> {
    match args {
        [first, rest @ ..] if !rest.is_empty() => {
            rest.iter().try_fold(*first, |acc, &n| f(acc, n))
        },
        _ => Err(MathError::Arity),
    }
}

fn apply(func: Func, args: &[i64]) -> Result<i64, MathError> {
    match func {
        Func::Sqrt => unary(args, square_root),
        Func::Cbrt => unary(args, cube_root),
        Func::Abs => unary(args, absolute),
        Func::Min => args.iter().copied().min().ok_or(MathError::Arity),
        Func::Max => args.iter().copied().max().ok_or(MathError::Arity),
        Func::Gcd => fold(args, gcd),
        Func::Lcm => fold(args, lcm),
    }
}

const fn closer_for(open: Token) -> Token {
    if matches!(open, Token::LParen) { Token::RParen } else { Token::RBracket }
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl Parser<'_> {
    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).copied();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn call(&mut self, func: Func, depth: usize) -> Result<i64, MathError> {
        let Some(open @ (Token::LParen | Token::LBracket)) = self.next() else {
            return Err(MathError::Syntax);
        };
        let depth = depth + 1;
        if depth > MAX_DEPTH {
            return Err(MathError::TooComplex);
        }
        let closer = closer_for(open);
        let mut args = Vec::new();
        loop {
            args.push(self.expr(0, depth)?);
            match self.next() {
                Some(Token::Comma) => {},
                Some(t) if t == closer => break,
                _ => return Err(MathError::Syntax),
            }
        }
        apply(func, &args)
    }

    fn expr(&mut self, min_bp: u8, depth: usize) -> Result<i64, MathError> {
        let mut lhs = match self.next().ok_or(MathError::Syntax)? {
            Token::Num { value, .. } => value,
            Token::Plus => self.expr(30, depth)?,
            Token::Minus => {
                self.expr(30, depth)?.checked_neg().ok_or(MathError::Overflow)?
            },
            open @ (Token::LParen | Token::LBracket) => {
                let depth = depth + 1;
                if depth > MAX_DEPTH {
                    return Err(MathError::TooComplex);
                }
                let value = self.expr(0, depth)?;
                if self.next() != Some(closer_for(open)) {
                    return Err(MathError::Syntax);
                }
                value
            },
            Token::Func(func) => self.call(func, depth)?,
            Token::Star
            | Token::Slash
            | Token::Percent
            | Token::Caret
            | Token::Bang
            | Token::RParen
            | Token::RBracket
            | Token::Comma => return Err(MathError::Syntax),
        };

        while let Some(&op) = self.tokens.get(self.pos) {
            let (lbp, rbp, binary): (u8, u8, Option<Binary>) = match op {
                Token::Bang => (50, 0, None),
                Token::Caret => (41, 40, Some(power)),
                Token::Star => (20, 21, Some(mul)),
                Token::Slash => (20, 21, Some(divide)),
                Token::Percent => (20, 21, Some(remainder)),
                Token::Plus => (10, 11, Some(add)),
                Token::Minus => (10, 11, Some(sub)),
                Token::Num { .. }
                | Token::LParen
                | Token::RParen
                | Token::LBracket
                | Token::RBracket
                | Token::Comma
                | Token::Func(_) => break,
            };
            if lbp < min_bp {
                break;
            }
            self.pos += 1;
            let Some(binary) = binary else {
                lhs = factorial(lhs)?;
                continue;
            };
            let rhs = self.expr(rbp, depth)?;
            lhs = binary(lhs, rhs)?;
        }
        Ok(lhs)
    }
}

pub fn evaluate(input: &str) -> Result<Evaluated, MathError> {
    let input = input.trim();
    if input.len() > MAX_INPUT_BYTES {
        return Err(MathError::TooComplex);
    }
    let Ok(tokens) = lex(input) else {
        return Err(MathError::Lex);
    };
    if tokens.is_empty() {
        return Err(MathError::Syntax);
    }
    if tokens.len() > MAX_TOKENS {
        return Err(MathError::TooComplex);
    }
    let mut parser = Parser { tokens: &tokens, pos: 0 };
    let value = parser.expr(0, 0)?;
    if parser.pos < tokens.len() {
        return Err(MathError::Syntax);
    }
    let used_math = !matches!(tokens.as_slice(), [Token::Num { plain: true, .. }]);
    Ok(Evaluated { value, used_math })
}

#[must_use]
pub fn clean_prefix_len(input: &str) -> usize {
    match lex(input) {
        Ok(_) => input.len(),
        Err(offset) => offset,
    }
}
