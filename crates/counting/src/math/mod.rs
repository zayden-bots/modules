mod eval;
mod lex;
mod parse;
mod rational;

use self::eval::eval;
use self::lex::{Token, lex};
use self::parse::parse;

pub const MAX_INPUT_BYTES: usize = 200;
pub const MAX_TOKENS: usize = 96;
pub const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MathError {
    #[error("number too large")]
    Overflow,
    #[error("division by zero")]
    DivideByZero,
    #[error("not a whole number")]
    NotExact,
    #[error("exponent out of range")]
    Exponent,
    #[error("factorial needs 0 to 33")]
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
    let value = eval(&parse(&tokens)?)?.to_i64()?;
    let used_math = !matches!(tokens.as_slice(), [Token::Num { plain: true, .. }]);
    Ok(Evaluated { value, used_math })
}

#[must_use]
pub fn clean_prefix_len(input: &str) -> usize {
    match lex(input) {
        Ok(_) => input.len(),
        Err(offset) => input.get(..offset).map_or(0, |prefix| {
            prefix.trim_end_matches(|c: char| !c.is_whitespace()).len()
        }),
    }
}
