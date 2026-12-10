use num_rational::Ratio;
use num_traits::{CheckedAdd, CheckedMul, CheckedSub};

use super::MathError;

pub(crate) const MAX_EXPONENT: u32 = 127;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Rational(Ratio<i128>);

const fn iroot(x: u128, n: u32) -> u128 {
    let (mut lo, mut hi) = (0_u128, 1_u128 << (128 / n + 1));
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        match mid.checked_pow(n) {
            Some(p) if p <= x => lo = mid,
            _ => hi = mid - 1,
        }
    }
    lo
}

fn exact_root(x: u128, n: u32) -> Result<u128, MathError> {
    let root = iroot(x, n);
    if root.checked_pow(n) == Some(x) { Ok(root) } else { Err(MathError::NotExact) }
}

impl Rational {
    pub(crate) const ONE: Self = Self(Ratio::new_raw(1, 1));
    pub(crate) const ZERO: Self = Self(Ratio::new_raw(0, 1));

    const fn checked(ratio: Ratio<i128>) -> Result<Self, MathError> {
        if *ratio.denom() <= 0 || *ratio.numer() == i128::MIN {
            return Err(MathError::Overflow);
        }
        Ok(Self(ratio))
    }

    pub(crate) fn integer(n: i128) -> Result<Self, MathError> {
        Self::checked(Ratio::from_integer(n))
    }

    pub(crate) fn new(numer: i128, denom: i128) -> Result<Self, MathError> {
        if denom == 0 {
            return Err(MathError::DivideByZero);
        }
        let (numer, denom) = if denom < 0 {
            (
                numer.checked_neg().ok_or(MathError::Overflow)?,
                denom.checked_neg().ok_or(MathError::Overflow)?,
            )
        } else {
            (numer, denom)
        };
        Self::checked(Ratio::new(numer, denom))
    }

    pub(crate) const fn numer(self) -> i128 {
        *self.0.numer()
    }

    pub(crate) const fn denom(self) -> i128 {
        *self.0.denom()
    }

    pub(crate) fn add(self, rhs: Self) -> Result<Self, MathError> {
        let sum = self.0.checked_add(&rhs.0).ok_or(MathError::Overflow)?;
        Self::checked(sum)
    }

    pub(crate) fn sub(self, rhs: Self) -> Result<Self, MathError> {
        let diff = self.0.checked_sub(&rhs.0).ok_or(MathError::Overflow)?;
        Self::checked(diff)
    }

    pub(crate) fn mul(self, rhs: Self) -> Result<Self, MathError> {
        let product = self.0.checked_mul(&rhs.0).ok_or(MathError::Overflow)?;
        Self::checked(product)
    }

    pub(crate) const fn neg(self) -> Self {
        Self(Ratio::new_raw(self.numer().wrapping_neg(), self.denom()))
    }

    pub(crate) fn recip(self) -> Result<Self, MathError> {
        Self::new(self.denom(), self.numer())
    }

    pub(crate) fn div(self, rhs: Self) -> Result<Self, MathError> {
        self.mul(rhs.recip()?)
    }

    pub(crate) fn rem(self, rhs: Self) -> Result<Self, MathError> {
        let quotient = self.div(rhs)?;
        let whole = quotient
            .numer()
            .checked_div(quotient.denom())
            .ok_or(MathError::Overflow)?;
        self.sub(rhs.mul(Self::integer(whole)?)?)
    }

    pub(crate) const fn abs(self) -> Self {
        if self.is_negative() { self.neg() } else { self }
    }

    pub(crate) const fn is_negative(self) -> bool {
        self.numer() < 0
    }

    pub(crate) const fn as_integer(self) -> Option<i128> {
        if self.denom() == 1 { Some(self.numer()) } else { None }
    }

    pub(crate) fn pow_int(self, exp: u32) -> Result<Self, MathError> {
        let (mut result, mut base, mut exp) = (Self::ONE, self, exp);
        while exp > 0 {
            if exp & 1 == 1 {
                result = result.mul(base)?;
            }
            exp >>= 1;
            if exp > 0 {
                base = base.mul(base)?;
            }
        }
        Ok(result)
    }

    pub(crate) fn root(self, n: u32) -> Result<Self, MathError> {
        if self.is_negative() {
            if n.is_multiple_of(2) {
                return Err(MathError::Domain);
            }
            return Ok(self.neg().root(n)?.neg());
        }
        let numer = exact_root(self.numer().unsigned_abs(), n)?;
        let denom = exact_root(self.denom().unsigned_abs(), n)?;
        Self::new(
            i128::try_from(numer).ok().ok_or(MathError::Overflow)?,
            i128::try_from(denom).ok().ok_or(MathError::Overflow)?,
        )
    }

    pub(crate) fn pow(self, exp: Self) -> Result<Self, MathError> {
        let p = u32::try_from(exp.numer().unsigned_abs())
            .ok()
            .filter(|&p| p <= MAX_EXPONENT)
            .ok_or(MathError::Exponent)?;
        let q = u32::try_from(exp.denom())
            .ok()
            .filter(|&q| q <= MAX_EXPONENT)
            .ok_or(MathError::Exponent)?;
        let base = if q > 1 { self.root(q)? } else { self };
        let powered = base.pow_int(p)?;
        if exp.is_negative() { powered.recip() } else { Ok(powered) }
    }

    pub(crate) const fn is_positive(self) -> bool {
        self.numer() > 0
    }

    pub(crate) const fn is_zero(self) -> bool {
        self.numer() == 0
    }

    pub(crate) fn floor(self) -> Result<Self, MathError> {
        let whole = self
            .numer()
            .checked_div_euclid(self.denom())
            .ok_or(MathError::Overflow)?;
        Self::integer(whole)
    }

    pub(crate) fn ceil(self) -> Result<Self, MathError> {
        let floor = self.floor()?;
        let exact = self.numer().checked_rem_euclid(self.denom()) == Some(0);
        if exact { Ok(floor) } else { floor.add(Self::ONE) }
    }

    pub(crate) fn round(self) -> Result<Self, MathError> {
        let half = Self::new(1, 2)?;
        let rounded = self.abs().add(half)?.floor()?;
        if self.is_negative() { Ok(rounded.neg()) } else { Ok(rounded) }
    }

    pub(crate) fn to_i64(self) -> Result<i64, MathError> {
        let n = self.as_integer().ok_or(MathError::NotExact)?;
        i64::try_from(n).ok().ok_or(MathError::Overflow)
    }
}
