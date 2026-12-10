use super::MathError;
use super::lex::Func;
use super::parse::{BinOp, Expr};
use super::rational::Rational;

const MAX_FACTORIAL: i128 = 33;
const MAX_EXPONENT: u32 = 127;

const fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn gcd(a: i128, b: i128) -> Result<i128, MathError> {
    i128::try_from(gcd_u128(a.unsigned_abs(), b.unsigned_abs()))
        .ok()
        .ok_or(MathError::Overflow)
}

fn lcm(a: i128, b: i128) -> Result<i128, MathError> {
    if a == 0 || b == 0 {
        return Ok(0);
    }
    a.checked_div(gcd(a, b)?)
        .and_then(|n| n.checked_mul(b))
        .and_then(i128::checked_abs)
        .ok_or(MathError::Overflow)
}

fn power(base: Rational, exp: Rational) -> Result<Rational, MathError> {
    let p = u32::try_from(exp.numer().unsigned_abs())
        .ok()
        .filter(|&p| p <= MAX_EXPONENT)
        .ok_or(MathError::Exponent)?;
    let q = u32::try_from(exp.denom())
        .ok()
        .filter(|&q| q <= MAX_EXPONENT)
        .ok_or(MathError::Exponent)?;
    let base = if q > 1 { base.root(q)? } else { base };
    let powered = base.pow_int(p)?;
    if exp.is_negative() { powered.recip() } else { Ok(powered) }
}

fn nth_root(
    radicand: Rational,
    index: Option<Rational>,
) -> Result<Rational, MathError> {
    let Some(index) = index else {
        return radicand.root(2);
    };
    let n = index.as_integer().ok_or(MathError::NotExact)?;
    let n = u32::try_from(n)
        .ok()
        .filter(|n| (1..=MAX_EXPONENT).contains(n))
        .ok_or(MathError::Exponent)?;
    if n == 1 { Ok(radicand) } else { radicand.root(n) }
}

fn factorial(n: Rational) -> Result<Rational, MathError> {
    let n = n
        .as_integer()
        .filter(|n| (0..=MAX_FACTORIAL).contains(n))
        .ok_or(MathError::Factorial)?;
    let product =
        (1..=n).try_fold(1_i128, i128::checked_mul).ok_or(MathError::Overflow)?;
    Rational::integer(product)
}

fn unary(
    args: &[Rational],
    f: fn(Rational) -> Result<Rational, MathError>,
) -> Result<Rational, MathError> {
    let [n] = *args else {
        return Err(MathError::Arity);
    };
    f(n)
}

fn fold(
    args: &[Rational],
    f: fn(i128, i128) -> Result<i128, MathError>,
) -> Result<Rational, MathError> {
    let [first, rest @ ..] = args else {
        return Err(MathError::Arity);
    };
    if rest.is_empty() {
        return Err(MathError::Arity);
    }
    let integer = |n: &Rational| n.as_integer().ok_or(MathError::NotExact);
    let value =
        rest.iter().try_fold(integer(first)?, |acc, n| f(acc, integer(n)?))?;
    Rational::integer(value)
}

fn apply(func: Func, args: &[Rational]) -> Result<Rational, MathError> {
    match func {
        Func::Sqrt => unary(args, |n| n.root(2)),
        Func::Cbrt => unary(args, |n| n.root(3)),
        Func::Abs => unary(args, |n| Ok(n.abs())),
        Func::Min => args.iter().copied().min().ok_or(MathError::Arity),
        Func::Max => args.iter().copied().max().ok_or(MathError::Arity),
        Func::Gcd => fold(args, gcd),
        Func::Lcm => fold(args, lcm),
    }
}

pub(super) fn eval(expr: &Expr) -> Result<Rational, MathError> {
    match expr {
        Expr::Num { value, .. } => Ok(*value),
        Expr::Pos(inner) | Expr::Group { inner, .. } => eval(inner),
        Expr::Neg(inner) => Ok(eval(inner)?.neg()),
        Expr::Frac { numer, denom } => eval(numer)?.div(eval(denom)?),
        Expr::Binary { op, lhs, rhs } => {
            let (lhs, rhs) = (eval(lhs)?, eval(rhs)?);
            match op {
                BinOp::Add => lhs.add(rhs),
                BinOp::Sub => lhs.sub(rhs),
                BinOp::Mul => lhs.mul(rhs),
                BinOp::Div => lhs.div(rhs),
                BinOp::Rem => lhs.rem(rhs),
                BinOp::Pow => power(lhs, rhs),
            }
        },
        Expr::Factorial(inner) => factorial(eval(inner)?),
        Expr::Root { index, radicand } => {
            let index = index.as_deref().map(eval).transpose()?;
            nth_root(eval(radicand)?, index)
        },
        Expr::Call { func, args } => {
            let args = args.iter().map(eval).collect::<Result<Vec<_>, _>>()?;
            apply(*func, &args)
        },
    }
}
