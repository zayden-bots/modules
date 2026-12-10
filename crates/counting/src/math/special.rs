use std::cmp::Ordering;

use super::rational::{MAX_EXPONENT, Rational};
use super::value::Value;
use super::{MathError, transcendental};

const MAX_FACTORIAL: i128 = 33;
const MAX_BINOMIAL_TERMS: i128 = 128;
const MAX_HALF_GAMMA: u32 = 16;

pub(super) fn factorial(n: Rational) -> Result<Rational, MathError> {
    let n = n
        .as_integer()
        .filter(|n| (0..=MAX_FACTORIAL).contains(n))
        .ok_or(MathError::Factorial)?;
    let product =
        (1..=n).try_fold(1_i128, i128::checked_mul).ok_or(MathError::Overflow)?;
    Rational::integer(product)
}

const fn zero() -> Value {
    Value::Rational(Rational::ZERO)
}

pub(super) fn binomial(n: Value, k: Value) -> Result<Value, MathError> {
    let n = n.rational()?;
    let k = k.rational()?.as_integer().ok_or(MathError::NotExact)?;
    if k < 0 {
        return Ok(zero());
    }
    let (n, negate) = match n.as_integer() {
        Some(m) if m < 0 => {
            let top = k
                .checked_sub(m)
                .and_then(|v| v.checked_sub(1))
                .ok_or(MathError::Overflow)?;
            (Rational::integer(top)?, k % 2 == 1)
        },
        _ => (n, false),
    };
    let k = match n.as_integer() {
        Some(m) if k > m => return Ok(zero()),
        Some(m) => k.min(m.checked_sub(k).ok_or(MathError::Overflow)?),
        None => k,
    };
    if k > MAX_BINOMIAL_TERMS {
        return Err(MathError::Overflow);
    }
    let mut product = Rational::ONE;
    for i in 1..=k {
        let shifted = n.sub(Rational::integer(i - 1)?)?;
        let factor = shifted.div(Rational::integer(i)?)?;
        if factor.is_zero() {
            return Ok(zero());
        }
        product = product.mul(factor)?;
    }
    Ok(Value::Rational(if negate { product.neg() } else { product }))
}

fn half_gamma_index(m: i128) -> Result<u32, MathError> {
    u32::try_from(m).ok().filter(|&m| m <= MAX_HALF_GAMMA).ok_or(MathError::Overflow)
}

pub(super) fn gamma(x: Value) -> Result<Value, MathError> {
    let q = x.rational()?;
    if let Some(n) = q.as_integer() {
        if n < 1 {
            return Err(MathError::Domain);
        }
        let predecessor = Rational::integer(n - 1)?;
        if n > MAX_FACTORIAL + 1 {
            return Err(MathError::Overflow);
        }
        return Ok(Value::Rational(factorial(predecessor)?));
    }
    if q.denom() != 2 {
        return Err(MathError::Irrational);
    }
    let coefficient = if q.is_positive() {
        let m = half_gamma_index(q.numer().saturating_sub(1) / 2)?;
        let double = factorial(Rational::integer(i128::from(2 * m))?)?;
        let fours = Rational::integer(4)?.pow_int(m)?;
        let m_fact = factorial(Rational::integer(i128::from(m))?)?;
        double.div(fours.mul(m_fact)?)?
    } else {
        let m = half_gamma_index(
            1_i128.checked_sub(q.numer()).ok_or(MathError::Overflow)? / 2,
        )?;
        let double = factorial(Rational::integer(i128::from(2 * m))?)?;
        let fours = Rational::integer(-4)?.pow_int(m)?;
        let m_fact = factorial(Rational::integer(i128::from(m))?)?;
        fours.mul(m_fact)?.div(double)?
    };
    Ok(Value::mono(coefficient, Rational::new(1, 2)?, Rational::ZERO))
}

fn non_positive_integer(q: Rational) -> bool {
    q.as_integer().is_some_and(|n| n <= 0)
}

pub(super) fn beta(a: Value, b: Value) -> Result<Value, MathError> {
    let (qa, qb) = (a.rational()?, b.rational()?);
    if non_positive_integer(qa) || non_positive_integer(qb) {
        return Err(MathError::Domain);
    }
    let sum = qa.add(qb)?;
    if non_positive_integer(sum) {
        return Ok(zero());
    }
    gamma(a)?.mul(gamma(b)?)?.div(gamma(Value::Rational(sum))?)
}

fn bernoulli(m: u32) -> Result<Rational, MathError> {
    let mut values = vec![Rational::ONE];
    for j in 1..=i128::from(m) {
        let mut binom = Rational::ONE;
        let mut sum = Rational::ZERO;
        for (i, &b) in (0_i128..).zip(values.iter()) {
            sum = sum.add(binom.mul(b)?)?;
            let step = Rational::integer(j + 1 - i)?;
            binom = binom.mul(step)?.div(Rational::integer(i + 1)?)?;
        }
        values.push(sum.neg().div(Rational::integer(j + 1)?)?);
    }
    let index = usize::try_from(m).ok().ok_or(MathError::Overflow)?;
    values.get(index).copied().ok_or(MathError::Overflow)
}

fn bernoulli_index(i: i128) -> Result<u32, MathError> {
    u32::try_from(i).ok().filter(|&m| m <= MAX_EXPONENT).ok_or(MathError::Overflow)
}

pub(super) fn zeta(s: Value) -> Result<Value, MathError> {
    let n = s.rational()?.as_integer().ok_or(MathError::Irrational)?;
    if n == 1 {
        return Err(MathError::Domain);
    }
    if n == 0 {
        return Ok(Value::Rational(Rational::new(-1, 2)?));
    }
    if n < 0 {
        if n % 2 == 0 {
            return Ok(zero());
        }
        let k = n.checked_neg().ok_or(MathError::Overflow)?;
        let next = k.saturating_add(1);
        let b = bernoulli(bernoulli_index(next)?)?;
        return Ok(Value::Rational(b.neg().div(Rational::integer(next)?)?));
    }
    if n % 2 == 1 {
        return Err(MathError::Irrational);
    }
    let index = bernoulli_index(n)?;
    let b = bernoulli(index)?;
    let power = Rational::integer(2)?.pow_int(index.saturating_sub(1))?;
    let fact =
        (1..=n).try_fold(1_i128, i128::checked_mul).ok_or(MathError::Overflow)?;
    let magnitude = b.mul(power)?.div(Rational::integer(fact)?)?;
    let coefficient = if (n / 2) % 2 == 0 { magnitude.neg() } else { magnitude };
    Ok(Value::mono(coefficient, Rational::integer(n)?, Rational::ZERO))
}

pub(super) fn lambert_w(x: Value) -> Result<Value, MathError> {
    let minus_one = Rational::integer(-1)?;
    match x {
        Value::Rational(q) if q.is_zero() => Ok(x),
        Value::Mono { c, pi, e } if pi.is_zero() && c == e && e >= minus_one => {
            Ok(Value::Rational(e))
        },
        Value::Rational(q) if q.is_positive() => Err(MathError::Irrational),
        Value::Mono { c, .. } if c.is_positive() => Err(MathError::Irrational),
        Value::Rational(_) | Value::Mono { .. } | Value::Ln(_) => {
            let e = Value::mono(Rational::ONE, Rational::ZERO, Rational::ONE);
            let below = x.mul(e).and_then(|y| transcendental::compare(y, minus_one));
            if below == Ok(Ordering::Less) {
                Err(MathError::Domain)
            } else {
                Err(MathError::Irrational)
            }
        },
    }
}
