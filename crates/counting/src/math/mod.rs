mod bounds;
mod eval;
mod lex;
mod parse;
mod rational;
mod special;
mod transcendental;
mod typeset;
mod value;

use self::eval::eval;
use self::lex::{NumForm, Number, lex};
use self::parse::{Expr, parse};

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
    #[error("no exact value")]
    Irrational,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expression(Expr);

impl Expression {
    #[must_use]
    pub fn to_latex(&self, value: i64) -> String {
        typeset::typeset(&self.0, value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluated {
    pub value: i64,
    pub expr: Option<Expression>,
}

impl Evaluated {
    #[must_use]
    pub const fn used_math(&self) -> bool {
        self.expr.is_some()
    }
}

pub fn evaluate(input: &str) -> Result<Evaluated, MathError> {
    evaluate_scaled(input, 1)
}

pub fn evaluate_scaled(input: &str, scale: i64) -> Result<Evaluated, MathError> {
    let input = input.trim();
    if input.len() > MAX_INPUT_BYTES {
        return Err(MathError::TooComplex);
    }
    let Ok(lexed) = lex(input) else {
        return Err(MathError::Lex);
    };
    if lexed.tokens.is_empty() {
        return Err(MathError::Syntax);
    }
    if lexed.tokens.len() > MAX_TOKENS {
        return Err(MathError::TooComplex);
    }
    let expr = parse(&lexed)?;
    let mut rational = eval(&expr)?.rational()?;
    if scale != 1 {
        rational = rational.mul(rational::Rational::integer(i128::from(scale))?)?;
    }
    let value = rational.to_i64()?;
    let used_math = lexed.tokens.len() != 1
        || !matches!(lexed.numbers.as_slice(), [Number {
            form: NumForm::Int(_),
            ..
        }]);
    Ok(Evaluated { value, expr: used_math.then_some(Expression(expr)) })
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
