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
    Log,
    Ln,
    Exp,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Floor,
    Ceil,
    Round,
    Sec,
    Csc,
    Cot,
    Asec,
    Acsc,
    Acot,
    Asinh,
    Acosh,
    Atanh,
    Sech,
    Csch,
    Coth,
    Asech,
    Acsch,
    Acoth,
    Gamma,
    Beta,
    Zeta,
    Binom,
    LambertW,
}

impl Func {
    pub(super) const fn is_prefix(self) -> bool {
        matches!(
            self,
            Self::Log
                | Self::Ln
                | Self::Exp
                | Self::Sin
                | Self::Cos
                | Self::Tan
                | Self::Asin
                | Self::Acos
                | Self::Atan
                | Self::Sinh
                | Self::Cosh
                | Self::Tanh
                | Self::Sec
                | Self::Csc
                | Self::Cot
                | Self::Asec
                | Self::Acsc
                | Self::Acot
                | Self::Asinh
                | Self::Acosh
                | Self::Atanh
                | Self::Sech
                | Self::Csch
                | Self::Coth
                | Self::Asech
                | Self::Acsch
                | Self::Acoth
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Const {
    Pi,
    E,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Digits {
    pub(super) fraction: i64,
    pub(super) short: u8,
    pub(super) repeat: i64,
    pub(super) long: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NumForm {
    Int(i64),
    Radix { radix: u8, value: i64 },
    Decimal { whole: Option<i64>, digits: Digits },
    Vulgar { whole: Option<i64>, numer: u8, denom: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Number {
    pub(super) value: Rational,
    pub(super) form: NumForm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Token {
    // An index into `Lexed::numbers`.
    Num(u16),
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
    Command(Func),
    LBrace,
    RBrace,
    Bar,
    LVert,
    RVert,
    Frac,
    Binom,
    Choose,
    Root,
    Const(Const),
    Underscore,
    LCurly,
    RCurly,
    LFloor,
    RFloor,
    LCeil,
    RCeil,
}

#[derive(Debug)]
pub(super) struct Lexed {
    pub(super) tokens: Vec<Token>,
    pub(super) numbers: Vec<Number>,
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

const fn vulgar(c: char) -> Option<(u8, u8)> {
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
    Some((numer, denom))
}

fn vulgar_value(numer: u8, denom: u8) -> Option<Rational> {
    Rational::new(i128::from(numer), i128::from(denom)).ok()
}

fn next_vulgar(chars: &mut Chars<'_>) -> Option<(u8, u8)> {
    let &(_, c) = chars.peek()?;
    let value = vulgar(c)?;
    chars.next();
    Some(value)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Repeat {
    Paren,
    Overline,
}

fn repeat_form(chars: &Chars<'_>) -> Option<Repeat> {
    let mut ahead = chars.clone();
    let form = match ahead.next()?.1 {
        '(' => Repeat::Paren,
        '\\' => {
            for expected in "overline{".chars() {
                if ahead.next()?.1 != expected {
                    return None;
                }
            }
            Repeat::Overline
        },
        _ => return None,
    };
    let mut digits = 0_usize;
    while ahead.next_if(|&(_, d)| d.is_ascii_digit()).is_some() {
        digits += 1;
    }
    let closer = if form == Repeat::Paren { ')' } else { '}' };
    (digits > 0 && ahead.next().map(|(_, c)| c) == Some(closer)).then_some(form)
}

fn has_fraction(chars: &Chars<'_>) -> bool {
    let mut ahead = chars.clone();
    if ahead.next().map(|(_, c)| c) != Some('.') {
        return false;
    }
    ahead.peek().is_some_and(|&(_, c)| c.is_ascii_digit())
        || repeat_form(&ahead).is_some()
}

const fn pow10(exp: u32) -> Option<i128> {
    10_i128.checked_pow(exp)
}

fn lex_fraction(chars: &mut Chars<'_>) -> Option<(Rational, Digits)> {
    let (mut fraction, mut short) = (0_i128, 0_u32);
    while let Some((_, d)) = chars.next_if(|&(_, d)| d.is_ascii_digit()) {
        fraction = push_decimal(fraction, d)?;
        short += 1;
        if short > MAX_FRACTION_DIGITS {
            return None;
        }
    }
    let (mut repeat, mut long) = (0_i128, 0_u32);
    if let Some(form) = repeat_form(chars) {
        for _ in 0..if form == Repeat::Paren { 1 } else { 10 } {
            chars.next();
        }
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
    let digits = Digits {
        fraction: i64::try_from(fraction).ok()?,
        short: u8::try_from(short).ok()?,
        repeat: i64::try_from(repeat).ok()?,
        long: u8::try_from(long).ok()?,
    };
    Some((Rational::new(numer, denom).ok()?, digits))
}

fn lex_number(first: char, chars: &mut Chars<'_>) -> Option<Number> {
    if first == '0' {
        let radix: u32 = match chars.peek().map(|&(_, c)| c.to_ascii_lowercase()) {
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
            let form = NumForm::Radix { radix: u8::try_from(radix).ok()?, value };
            let value = Rational::integer(i128::from(value)).ok()?;
            return Some(Number { value, form });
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
    let value_whole = value;
    let whole = Rational::integer(i128::from(value)).ok()?;

    if has_fraction(chars) {
        chars.next();
        let (fraction, digits) = lex_fraction(chars)?;
        let value = whole.add(fraction).ok()?;
        if next_vulgar(chars).is_some() {
            return None;
        }
        let form = NumForm::Decimal { whole: Some(value_whole), digits };
        return Some(Number { value, form });
    }
    if let Some((numer, denom)) = next_vulgar(chars) {
        let value = whole.add(vulgar_value(numer, denom)?).ok()?;
        let form = NumForm::Vulgar { whole: Some(value_whole), numer, denom };
        return Some(Number { value, form });
    }
    Some(Number { value: whole, form: NumForm::Int(value_whole) })
}

fn func_word(word: &str) -> Option<Func> {
    match word {
        "sqrt" => Some(Func::Sqrt),
        "cbrt" => Some(Func::Cbrt),
        "abs" => Some(Func::Abs),
        "min" => Some(Func::Min),
        "max" => Some(Func::Max),
        "gcd" => Some(Func::Gcd),
        "lcm" => Some(Func::Lcm),
        "log" => Some(Func::Log),
        "ln" => Some(Func::Ln),
        "exp" => Some(Func::Exp),
        "sin" => Some(Func::Sin),
        "cos" => Some(Func::Cos),
        "tan" => Some(Func::Tan),
        "asin" | "arcsin" => Some(Func::Asin),
        "acos" | "arccos" => Some(Func::Acos),
        "atan" | "arctan" => Some(Func::Atan),
        "sinh" => Some(Func::Sinh),
        "cosh" => Some(Func::Cosh),
        "tanh" => Some(Func::Tanh),
        "floor" => Some(Func::Floor),
        "ceil" => Some(Func::Ceil),
        "round" => Some(Func::Round),
        "sec" => Some(Func::Sec),
        "csc" | "cosec" => Some(Func::Csc),
        "cot" => Some(Func::Cot),
        "asec" | "arcsec" => Some(Func::Asec),
        "acsc" | "arccsc" => Some(Func::Acsc),
        "acot" | "arccot" => Some(Func::Acot),
        "asinh" | "arsinh" | "arcsinh" => Some(Func::Asinh),
        "acosh" | "arcosh" | "arccosh" => Some(Func::Acosh),
        "atanh" | "artanh" | "arctanh" => Some(Func::Atanh),
        "sech" => Some(Func::Sech),
        "csch" => Some(Func::Csch),
        "coth" => Some(Func::Coth),
        "asech" | "arsech" | "arcsech" => Some(Func::Asech),
        "acsch" | "arcsch" | "arccsch" => Some(Func::Acsch),
        "acoth" | "arcoth" | "arccoth" => Some(Func::Acoth),
        "gamma" => Some(Func::Gamma),
        "beta" => Some(Func::Beta),
        "zeta" => Some(Func::Zeta),
        "binom" => Some(Func::Binom),
        "lambertw" | "productlog" => Some(Func::LambertW),
        _ => None,
    }
}

fn lex_word(first: char, chars: &mut Chars<'_>) -> Option<Token> {
    let mut word = String::from(first.to_ascii_lowercase());
    while let Some((_, c)) = chars.next_if(|&(_, c)| c.is_ascii_alphabetic()) {
        word.push(c.to_ascii_lowercase());
    }
    match word.as_str() {
        "x" => Some(Token::Star),
        "mod" => Some(Token::Percent),
        "pi" => Some(Token::Const(Const::Pi)),
        "e" => Some(Token::Const(Const::E)),
        "choose" => Some(Token::Choose),
        word => func_word(word).map(Token::Func),
    }
}

fn operator_name(rest: &str) -> Option<(Func, usize)> {
    let body = rest.strip_prefix('{')?;
    let letters = body.bytes().take_while(u8::is_ascii_alphabetic).count();
    if letters == 0 || !body.get(letters..)?.starts_with('}') {
        return None;
    }
    let word = body.get(..letters)?.to_ascii_lowercase();
    let func = if word == "w" { Func::LambertW } else { func_word(&word)? };
    Some((func, letters + 2))
}

fn delimiter_follows(rest: &str) -> bool {
    const COMMANDS: [&str; 6] =
        ["\\lvert", "\\rvert", "\\lfloor", "\\rfloor", "\\lceil", "\\rceil"];
    let rest = rest.trim_start();
    let command = COMMANDS.iter().any(|d| {
        rest.strip_prefix(d).is_some_and(|after| {
            !after.starts_with(|c: char| c.is_ascii_alphabetic())
        })
    });
    command
        || rest.starts_with("\\{")
        || rest.starts_with("\\}")
        || rest.starts_with(['(', ')', '[', ']', '|'])
}

struct FracSlot {
    depth: usize,
    remaining: u8,
}

struct Lexer<'a> {
    src: &'a str,
    chars: Chars<'a>,
    tokens: Vec<Token>,
    numbers: Vec<Number>,
    brace_depth: usize,
    frac_slots: Vec<FracSlot>,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str, start: usize) -> Self {
        let mut lexer = Self {
            src,
            chars: src.char_indices().peekable(),
            tokens: Vec::new(),
            numbers: Vec::new(),
            brace_depth: 0,
            frac_slots: Vec::new(),
        };
        lexer.advance_to(start);
        lexer
    }

    fn number(&mut self, number: Number) -> Option<Token> {
        let index = u16::try_from(self.numbers.len()).ok()?;
        self.numbers.push(number);
        Some(Token::Num(index))
    }

    fn rest(&self, offset: usize) -> &'a str {
        self.src.get(offset..).unwrap_or_default()
    }

    fn advance_to(&mut self, offset: usize) {
        while self.chars.next_if(|&(j, _)| j < offset).is_some() {}
    }

    fn command_name(&self, i: usize) -> &'a str {
        let rest = self.rest(i + 1);
        let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        let len = if letters > 0 {
            letters
        } else {
            rest.chars().next().map_or(0, char::len_utf8)
        };
        rest.get(..len).unwrap_or_default()
    }

    fn star_follows(&mut self) -> bool {
        let Some(&(j, c)) = self.chars.peek() else {
            return false;
        };
        if c == '*' {
            self.chars.next();
            return true;
        }
        if self.rest(j).starts_with("\\*") {
            self.advance_to(j + 2);
            return true;
        }
        false
    }

    fn star(&mut self) -> Token {
        if self.star_follows() { Token::Caret } else { Token::Star }
    }

    fn skip(&mut self, i: usize, c: char) -> Result<bool, usize> {
        if c.is_whitespace() {
            self.chars.next();
            return Ok(true);
        }
        if c != '\\' {
            return Ok(false);
        }
        let name = self.command_name(i);
        let end = i + 1 + name.len();
        match name {
            "quad" | "qquad" | "," | ";" | ":" | "!" | " " => {},
            "left" | "right" => {
                if !delimiter_follows(self.rest(end)) {
                    return Err(i);
                }
            },
            _ => return Ok(false),
        }
        self.advance_to(end);
        Ok(true)
    }

    fn slot_digit(&mut self, c: char) -> bool {
        let Some(slot) = self.frac_slots.last_mut() else {
            return false;
        };
        if slot.depth != self.brace_depth || slot.remaining == 0 {
            return false;
        }
        let Some((value, digit)) = c.to_digit(10).and_then(|d| {
            Some((Rational::integer(i128::from(d)).ok()?, i64::from(d)))
        }) else {
            if c != '{' {
                self.frac_slots.pop();
            }
            return false;
        };
        slot.remaining = slot.remaining.saturating_sub(1);
        if slot.remaining == 0 {
            self.frac_slots.pop();
        }
        let form = NumForm::Int(digit);
        let Some(number) = self.number(Number { value, form }) else {
            return false;
        };
        self.chars.next();
        self.tokens.extend([Token::LBrace, number, Token::RBrace]);
        true
    }

    fn close_brace(&mut self) {
        if self.brace_depth == 0 {
            return;
        }
        self.brace_depth -= 1;
        if let Some(slot) = self.frac_slots.last_mut()
            && slot.depth == self.brace_depth
        {
            slot.remaining = slot.remaining.saturating_sub(1);
            if slot.remaining == 0 {
                self.frac_slots.pop();
            }
        }
    }

    fn command(&mut self, i: usize) -> Option<Token> {
        let name = self.command_name(i);
        let end = i + 1 + name.len();
        self.advance_to(end);
        match name {
            "frac" | "dfrac" | "tfrac" => {
                let depth = self.brace_depth;
                self.frac_slots.push(FracSlot { depth, remaining: 2 });
                Some(Token::Frac)
            },
            "sqrt" => Some(Token::Root),
            "cdot" | "times" => Some(Token::Star),
            "*" => Some(self.star()),
            "div" => Some(Token::Slash),
            "lvert" => Some(Token::LVert),
            "rvert" => Some(Token::RVert),
            "binom" | "dbinom" | "tbinom" => {
                let depth = self.brace_depth;
                self.frac_slots.push(FracSlot { depth, remaining: 2 });
                Some(Token::Binom)
            },
            "choose" => Some(Token::Choose),
            "min" | "max" | "gcd" => func_word(name).map(Token::Command),
            "Gamma" => Some(Token::Command(Func::Gamma)),
            "zeta" => Some(Token::Command(Func::Zeta)),
            "pi" => Some(Token::Const(Const::Pi)),
            "mathrm" => {
                let rest = self.rest(end);
                if rest.starts_with("{e}") {
                    self.advance_to(end + 3);
                    Some(Token::Const(Const::E))
                } else if rest.starts_with("{B}") {
                    self.advance_to(end + 3);
                    Some(Token::Command(Func::Beta))
                } else {
                    None
                }
            },
            "lfloor" => Some(Token::LFloor),
            "rfloor" => Some(Token::RFloor),
            "lceil" => Some(Token::LCeil),
            "rceil" => Some(Token::RCeil),
            "{" => Some(Token::LCurly),
            "}" => Some(Token::RCurly),
            "operatorname" => {
                let (func, len) = operator_name(self.rest(end))?;
                self.advance_to(end + len);
                Some(Token::Command(func))
            },
            _ => func_word(name).filter(|f| f.is_prefix()).map(Token::Command),
        }
    }

    fn token(&mut self, i: usize, c: char) -> Option<Token> {
        match c {
            '+' => Some(Token::Plus),
            '-' => Some(Token::Minus),
            '*' => Some(self.star()),
            '\u{d7}' | '\u{b7}' => Some(Token::Star),
            '/' | '\u{f7}' => Some(Token::Slash),
            '%' => Some(Token::Percent),
            '^' => Some(Token::Caret),
            '!' => Some(Token::Bang),
            '(' => Some(Token::LParen),
            ')' => Some(Token::RParen),
            '[' => Some(Token::LBracket),
            ']' => Some(Token::RBracket),
            '{' => {
                self.brace_depth += 1;
                Some(Token::LBrace)
            },
            '}' => {
                self.close_brace();
                Some(Token::RBrace)
            },
            '|' if self.chars.peek().is_some_and(|&(_, n)| n == '|') => None,
            '|' => Some(Token::Bar),
            ',' => Some(Token::Comma),
            '_' => Some(Token::Underscore),
            '\u{3c0}' => Some(Token::Const(Const::Pi)),
            '\\' => self.command(i),
            '0'..='9' => {
                let number = lex_number(c, &mut self.chars)?;
                self.number(number)
            },
            '.' if self.chars.peek().is_some_and(|&(_, n)| n.is_ascii_digit())
                || repeat_form(&self.chars).is_some() =>
            {
                let (value, digits) = lex_fraction(&mut self.chars)?;
                if next_vulgar(&mut self.chars).is_some() {
                    return None;
                }
                let form = NumForm::Decimal { whole: None, digits };
                self.number(Number { value, form })
            },
            c if c.is_ascii_alphabetic() => lex_word(c, &mut self.chars),
            _ => {
                let (numer, denom) = vulgar(c)?;
                self.number(Number {
                    value: vulgar_value(numer, denom)?,
                    form: NumForm::Vulgar { whole: None, numer, denom },
                })
            },
        }
    }

    fn run(mut self) -> Result<Lexed, usize> {
        while let Some(&(i, c)) = self.chars.peek() {
            if self.skip(i, c)? || self.slot_digit(c) {
                continue;
            }
            self.chars.next();
            let token = self.token(i, c).ok_or(i)?;
            self.tokens.push(token);
        }
        Ok(Lexed { tokens: self.tokens, numbers: self.numbers })
    }
}

const WRAPPERS: [(&str, &str); 4] =
    [("$$", "$$"), ("$", "$"), ("\\(", "\\)"), ("\\[", "\\]")];

pub(super) fn lex(input: &str) -> Result<Lexed, usize> {
    let start = input.len() - input.trim_start().len();
    let body = input.get(start..).unwrap_or_default();
    let Some(&(opener, closer)) = WRAPPERS.iter().find(|(o, _)| body.starts_with(o))
    else {
        return Lexer::new(input, 0).run();
    };
    let inner_start = start + opener.len();
    let found =
        input.get(inner_start..).and_then(|s| s.find(closer)).ok_or(start)?;
    let inner_end = inner_start + found;
    let src = input.get(..inner_end).ok_or(start)?;
    let lexed = Lexer::new(src, inner_start).run().or(Err(start))?;
    let after = inner_end + closer.len();
    let tail = input.get(after..).unwrap_or_default();
    if let Some((offset, _)) = tail.char_indices().find(|(_, c)| !c.is_whitespace())
    {
        return Err(after + offset);
    }
    Ok(lexed)
}
