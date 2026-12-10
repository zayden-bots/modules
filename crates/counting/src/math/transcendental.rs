use std::cmp::Ordering;

use super::rational::{MAX_EXPONENT, Rational};
use super::value::Value;
use super::{MathError, bounds};

type Bracket = Result<(Rational, Rational), MathError>;

pub(super) const fn exp(x: Value) -> Result<Value, MathError> {
    match x {
        Value::Rational(q) => Ok(Value::mono(Rational::ONE, Rational::ZERO, q)),
        Value::Ln(a) => Ok(Value::Rational(a)),
        Value::Mono { .. } => Err(MathError::Irrational),
    }
}

pub(super) fn ln(x: Value) -> Result<Value, MathError> {
    match x {
        Value::Rational(a) => Value::ln(a),
        Value::Mono { c, pi, e } if c == Rational::ONE && pi.is_zero() => {
            Ok(Value::Rational(e))
        },
        Value::Mono { .. } | Value::Ln(_) => Err(MathError::Irrational),
    }
}

pub(super) fn log(base: Option<Value>, x: Value) -> Result<Value, MathError> {
    let base = match base {
        Some(base) => base,
        None => Value::Rational(Rational::integer(10)?),
    };
    if let Value::Rational(b) = base
        && (!b.is_positive() || b == Rational::ONE)
    {
        return Err(MathError::Domain);
    }
    ln(x)?.div(ln(base)?)
}

fn perfect_power(x: Rational) -> (Rational, i128) {
    if x < Rational::ONE {
        return x.recip().map_or((x, 1), |inverse| {
            let (root, m) = perfect_power(inverse);
            (root, -m)
        });
    }
    (2..=MAX_EXPONENT)
        .rev()
        .find_map(|m| x.root(m).ok().map(|r| (r, i128::from(m))))
        .unwrap_or((x, 1))
}

pub(super) fn log_ratio(a: Rational, b: Rational) -> Result<Rational, MathError> {
    let (ca, ma) = perfect_power(a);
    let (cb, mb) = perfect_power(b);
    if ca == cb { Rational::new(ma, mb) } else { Err(MathError::Irrational) }
}

fn pi_multiple(x: Value) -> Result<Rational, MathError> {
    match x {
        Value::Rational(q) if q.is_zero() => Ok(Rational::ZERO),
        Value::Mono { c, pi, e } if pi == Rational::ONE && e.is_zero() => Ok(c),
        Value::Rational(_) | Value::Mono { .. } | Value::Ln(_) => {
            Err(MathError::Irrational)
        },
    }
}

fn modulo(q: Rational, m: Rational) -> Result<Rational, MathError> {
    let r = q.rem(m)?;
    if r.is_negative() { r.add(m) } else { Ok(r) }
}

fn rational(numer: i128, denom: i128) -> Result<Value, MathError> {
    Ok(Value::Rational(Rational::new(numer, denom)?))
}

fn sine_table(r: Rational) -> Result<Value, MathError> {
    match (r.numer(), r.denom()) {
        (0 | 1, 1) => rational(0, 1),
        (1 | 5, 6) => rational(1, 2),
        (1, 2) => rational(1, 1),
        (7 | 11, 6) => rational(-1, 2),
        (3, 2) => rational(-1, 1),
        _ => Err(MathError::Irrational),
    }
}

pub(super) fn sin(x: Value) -> Result<Value, MathError> {
    sine_table(modulo(pi_multiple(x)?, Rational::integer(2)?)?)
}

pub(super) fn cos(x: Value) -> Result<Value, MathError> {
    let shifted = pi_multiple(x)?.add(Rational::new(1, 2)?)?;
    sine_table(modulo(shifted, Rational::integer(2)?)?)
}

pub(super) fn tan(x: Value) -> Result<Value, MathError> {
    let r = modulo(pi_multiple(x)?, Rational::ONE)?;
    match (r.numer(), r.denom()) {
        (0, 1) => rational(0, 1),
        (1, 4) => rational(1, 1),
        (1, 2) => Err(MathError::Domain),
        (3, 4) => rational(-1, 1),
        _ => Err(MathError::Irrational),
    }
}

fn unit_argument(x: Value) -> Result<Rational, MathError> {
    let q = x.rational()?;
    if q.abs() > Rational::ONE { Err(MathError::Domain) } else { Ok(q) }
}

fn pi_of(numer: i128, denom: i128) -> Result<Value, MathError> {
    Ok(Value::mono(Rational::new(numer, denom)?, Rational::ONE, Rational::ZERO))
}

pub(super) fn asin(x: Value) -> Result<Value, MathError> {
    let q = unit_argument(x)?;
    match (q.numer(), q.denom()) {
        (0, 1) => rational(0, 1),
        (1, 2) => pi_of(1, 6),
        (1, 1) => pi_of(1, 2),
        (-1, 2) => pi_of(-1, 6),
        (-1, 1) => pi_of(-1, 2),
        _ => Err(MathError::Irrational),
    }
}

pub(super) fn acos(x: Value) -> Result<Value, MathError> {
    let q = unit_argument(x)?;
    match (q.numer(), q.denom()) {
        (1, 1) => rational(0, 1),
        (1, 2) => pi_of(1, 3),
        (0, 1) => pi_of(1, 2),
        (-1, 2) => pi_of(2, 3),
        (-1, 1) => pi_of(1, 1),
        _ => Err(MathError::Irrational),
    }
}

pub(super) fn atan(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    match (q.numer(), q.denom()) {
        (0, 1) => rational(0, 1),
        (1, 1) => pi_of(1, 4),
        (-1, 1) => pi_of(-1, 4),
        _ => Err(MathError::Irrational),
    }
}

pub(super) fn sinh(x: Value) -> Result<Value, MathError> {
    match x {
        Value::Rational(q) if q.is_zero() => Ok(x),
        Value::Ln(a) => {
            let half = Rational::new(1, 2)?;
            Ok(Value::Rational(a.sub(a.recip()?)?.mul(half)?))
        },
        Value::Rational(_) | Value::Mono { .. } => Err(MathError::Irrational),
    }
}

pub(super) fn cosh(x: Value) -> Result<Value, MathError> {
    match x {
        Value::Rational(q) if q.is_zero() => rational(1, 1),
        Value::Ln(a) => {
            let half = Rational::new(1, 2)?;
            Ok(Value::Rational(a.add(a.recip()?)?.mul(half)?))
        },
        Value::Rational(_) | Value::Mono { .. } => Err(MathError::Irrational),
    }
}

pub(super) fn tanh(x: Value) -> Result<Value, MathError> {
    match x {
        Value::Rational(q) if q.is_zero() => Ok(x),
        Value::Ln(a) => {
            let square = a.mul(a)?;
            let numer = square.sub(Rational::ONE)?;
            Ok(Value::Rational(numer.div(square.add(Rational::ONE)?)?))
        },
        Value::Rational(_) | Value::Mono { .. } => Err(MathError::Irrational),
    }
}

fn reciprocal(v: Value) -> Result<Value, MathError> {
    if v == Value::Rational(Rational::ZERO) {
        return Err(MathError::Domain);
    }
    v.recip()
}

pub(super) fn sec(x: Value) -> Result<Value, MathError> {
    reciprocal(cos(x)?)
}

pub(super) fn csc(x: Value) -> Result<Value, MathError> {
    reciprocal(sin(x)?)
}

pub(super) fn cot(x: Value) -> Result<Value, MathError> {
    let r = modulo(pi_multiple(x)?, Rational::ONE)?;
    match (r.numer(), r.denom()) {
        (0, 1) => Err(MathError::Domain),
        (1, 4) => rational(1, 1),
        (1, 2) => rational(0, 1),
        (3, 4) => rational(-1, 1),
        _ => Err(MathError::Irrational),
    }
}

fn outside_unit(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    if q.abs() < Rational::ONE {
        return Err(MathError::Domain);
    }
    Ok(Value::Rational(q.recip()?))
}

pub(super) fn asec(x: Value) -> Result<Value, MathError> {
    acos(outside_unit(x)?)
}

pub(super) fn acsc(x: Value) -> Result<Value, MathError> {
    asin(outside_unit(x)?)
}

pub(super) fn acot(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    if q.is_zero() {
        return pi_of(1, 2);
    }
    atan(Value::Rational(q.recip()?))
}

fn sqrt_exact(q: Rational) -> Result<Rational, MathError> {
    q.root(2).map_err(|e| {
        if e == MathError::NotExact { MathError::Irrational } else { e }
    })
}

pub(super) fn asinh(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    let root = sqrt_exact(q.mul(q)?.add(Rational::ONE)?)?;
    Value::ln(q.add(root)?)
}

pub(super) fn acosh(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    if q < Rational::ONE {
        return Err(MathError::Domain);
    }
    let root = sqrt_exact(q.mul(q)?.sub(Rational::ONE)?)?;
    Value::ln(q.add(root)?)
}

pub(super) fn atanh(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    if q.abs() >= Rational::ONE {
        return Err(MathError::Domain);
    }
    let ratio = Rational::ONE.add(q)?.div(Rational::ONE.sub(q)?)?;
    Value::ln(ratio)?.div(Value::Rational(Rational::integer(2)?))
}

pub(super) fn sech(x: Value) -> Result<Value, MathError> {
    reciprocal(cosh(x)?)
}

pub(super) fn csch(x: Value) -> Result<Value, MathError> {
    reciprocal(sinh(x)?)
}

pub(super) fn coth(x: Value) -> Result<Value, MathError> {
    let s = sinh(x)?;
    if s == Value::Rational(Rational::ZERO) {
        return Err(MathError::Domain);
    }
    cosh(x)?.div(s)
}

pub(super) fn asech(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    if !q.is_positive() || q > Rational::ONE {
        return Err(MathError::Domain);
    }
    acosh(Value::Rational(q.recip()?))
}

pub(super) fn acsch(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    if q.is_zero() {
        return Err(MathError::Domain);
    }
    asinh(Value::Rational(q.recip()?))
}

pub(super) fn acoth(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    if q.abs() <= Rational::ONE {
        return Err(MathError::Domain);
    }
    atanh(Value::Rational(q.recip()?))
}

fn ordered(a: Rational, b: Rational) -> (Rational, Rational) {
    (a.min(b), a.max(b))
}

fn integer_exponent(q: Rational) -> Result<i128, MathError> {
    let k = q.as_integer().ok_or(MathError::Irrational)?;
    if k.unsigned_abs() > u128::from(MAX_EXPONENT) {
        return Err(MathError::Exponent);
    }
    Ok(k)
}

fn power_bracket(
    lo: Rational,
    hi: Rational,
    k: i128,
) -> Result<(Rational, Rational), MathError> {
    let n = u32::try_from(k.unsigned_abs()).ok().ok_or(MathError::Exponent)?;
    let (lo, hi) = (lo.pow_int(n)?, hi.pow_int(n)?);
    if k < 0 { Ok((hi.recip()?, lo.recip()?)) } else { Ok((lo, hi)) }
}

fn mono_brackets(
    c: Rational,
    pi: Rational,
    e: Rational,
) -> Result<impl Iterator<Item = Bracket>, MathError> {
    let (kp, ke) = (integer_exponent(pi)?, integer_exponent(e)?);
    let windows = bounds::brackets(&bounds::PI).zip(bounds::brackets(&bounds::E));
    Ok(windows.map(move |((plo, phi), (elo, ehi))| {
        let (plo, phi) = power_bracket(plo, phi, kp)?;
        let (elo, ehi) = power_bracket(elo, ehi, ke)?;
        let (lo, hi) = (plo.mul(elo)?, phi.mul(ehi)?);
        Ok(ordered(c.mul(lo)?, c.mul(hi)?))
    }))
}

const fn bracket_at(
    i: usize,
    bracket: Bracket,
) -> Result<(Rational, Rational), MathError> {
    match bracket {
        Ok(pair) => Ok(pair),
        Err(e) if i == 0 => Err(e),
        Err(_) => Err(MathError::Irrational),
    }
}

fn settle(
    brackets: impl Iterator<Item = Bracket>,
    f: fn(Rational) -> Result<Rational, MathError>,
) -> Result<Value, MathError> {
    for (i, bracket) in brackets.enumerate() {
        let (min, max) = bracket_at(i, bracket)?;
        let (low, high) = (f(min)?, f(max)?);
        if low == high {
            return Ok(Value::Rational(low));
        }
    }
    Err(MathError::Irrational)
}

pub(super) fn compare(x: Value, r: Rational) -> Result<Ordering, MathError> {
    match x {
        Value::Rational(q) => Ok(q.cmp(&r)),
        Value::Mono { c, pi, e } => {
            for (i, bracket) in mono_brackets(c, pi, e)?.enumerate() {
                let (min, max) = bracket_at(i, bracket)?;
                if max < r {
                    return Ok(Ordering::Less);
                }
                if min > r {
                    return Ok(Ordering::Greater);
                }
            }
            Err(MathError::Irrational)
        },
        Value::Ln(_) => Err(MathError::Irrational),
    }
}

fn to_integer(
    x: Value,
    f: fn(Rational) -> Result<Rational, MathError>,
) -> Result<Value, MathError> {
    match x {
        Value::Rational(q) => Ok(Value::Rational(f(q)?)),
        Value::Mono { c, pi, e } => settle(mono_brackets(c, pi, e)?, f),
        Value::Ln(_) => Err(MathError::Irrational),
    }
}

pub(super) fn floor(x: Value) -> Result<Value, MathError> {
    to_integer(x, Rational::floor)
}

pub(super) fn ceil(x: Value) -> Result<Value, MathError> {
    to_integer(x, Rational::ceil)
}

pub(super) fn round(x: Value) -> Result<Value, MathError> {
    to_integer(x, Rational::round)
}
