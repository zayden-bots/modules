use super::lex::{Const, Func};
use super::parse::{BinOp, Expr};
use super::rational::{MAX_EXPONENT, Rational};
use super::value::Value;
use super::{MathError, transcendental};

const MAX_FACTORIAL: i128 = 33;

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

fn exact_unary(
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

fn unary(
    args: &[Value],
    f: impl Fn(Value) -> Result<Value, MathError>,
) -> Result<Value, MathError> {
    let [x] = *args else {
        return Err(MathError::Arity);
    };
    f(x)
}

fn exact(
    args: &[Value],
    f: impl FnOnce(&[Rational]) -> Result<Rational, MathError>,
) -> Result<Value, MathError> {
    let args = args.iter().map(|v| v.rational()).collect::<Result<Vec<_>, _>>()?;
    f(&args).map(Value::Rational)
}

fn apply(func: Func, args: &[Value]) -> Result<Value, MathError> {
    match func {
        Func::Sqrt => exact(args, |a| exact_unary(a, |n| n.root(2))),
        Func::Cbrt => exact(args, |a| exact_unary(a, |n| n.root(3))),
        Func::Abs => unary(args, Value::abs),
        Func::Min => {
            exact(args, |a| a.iter().copied().min().ok_or(MathError::Arity))
        },
        Func::Max => {
            exact(args, |a| a.iter().copied().max().ok_or(MathError::Arity))
        },
        Func::Gcd => exact(args, |a| fold(a, gcd)),
        Func::Lcm => exact(args, |a| fold(a, lcm)),
        Func::Log => unary(args, |x| transcendental::log(None, x)),
        Func::Ln => unary(args, transcendental::ln),
        Func::Exp => unary(args, transcendental::exp),
        Func::Sin => unary(args, transcendental::sin),
        Func::Cos => unary(args, transcendental::cos),
        Func::Tan => unary(args, transcendental::tan),
        Func::Asin => unary(args, transcendental::asin),
        Func::Acos => unary(args, transcendental::acos),
        Func::Atan => unary(args, transcendental::atan),
        Func::Sinh => unary(args, transcendental::sinh),
        Func::Cosh => unary(args, transcendental::cosh),
        Func::Tanh => unary(args, transcendental::tanh),
        Func::Floor => unary(args, transcendental::floor),
        Func::Ceil => unary(args, transcendental::ceil),
        Func::Round => unary(args, transcendental::round),
    }
}

pub(super) fn eval(expr: &Expr) -> Result<Value, MathError> {
    match expr {
        Expr::Num { value, .. } => Ok(Value::Rational(*value)),
        Expr::Const(Const::Pi) => Ok(Value::pi(Rational::ONE)),
        Expr::Const(Const::E) => Ok(Value::exp(Rational::ONE)),
        Expr::Pos(inner) | Expr::Group { inner, .. } => eval(inner),
        Expr::Neg(inner) => eval(inner)?.neg(),
        Expr::Frac { numer, denom } => eval(numer)?.div(eval(denom)?),
        Expr::Binary { op, lhs, rhs } => {
            let (lhs, rhs) = (eval(lhs)?, eval(rhs)?);
            match op {
                BinOp::Add => lhs.add(rhs),
                BinOp::Sub => lhs.sub(rhs),
                BinOp::Mul => lhs.mul(rhs),
                BinOp::Div => lhs.div(rhs),
                BinOp::Rem => {
                    Ok(Value::Rational(lhs.rational()?.rem(rhs.rational()?)?))
                },
                BinOp::Pow => lhs.pow(rhs),
            }
        },
        Expr::Factorial(inner) => {
            Ok(Value::Rational(factorial(eval(inner)?.rational()?)?))
        },
        Expr::Root { index, radicand } => {
            let index = index
                .as_deref()
                .map(eval)
                .transpose()?
                .map(Value::rational)
                .transpose()?;
            let radicand = eval(radicand)?.rational()?;
            Ok(Value::Rational(nth_root(radicand, index)?))
        },
        Expr::Log { base, arg } => {
            let base = base.as_deref().map(eval).transpose()?;
            transcendental::log(base, eval(arg)?)
        },
        Expr::Call { func, args } => {
            let args = args.iter().map(eval).collect::<Result<Vec<_>, _>>()?;
            apply(*func, &args)
        },
    }
}
