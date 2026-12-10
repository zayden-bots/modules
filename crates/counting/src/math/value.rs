use super::rational::Rational;
use super::{MathError, transcendental};

/// `Pi(q)` is q·π, `Exp(q)` is e^q, `Ln(a)` is ln a; the constructors keep q ≠ 0,
/// and a > 0, a ≠ 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Value {
    Rational(Rational),
    Pi(Rational),
    Exp(Rational),
    Ln(Rational),
}

impl Value {
    pub(super) const fn pi(q: Rational) -> Self {
        if q.is_zero() { Self::Rational(Rational::ZERO) } else { Self::Pi(q) }
    }

    pub(super) const fn exp(q: Rational) -> Self {
        if q.is_zero() { Self::Rational(Rational::ONE) } else { Self::Exp(q) }
    }

    pub(super) fn ln(a: Rational) -> Result<Self, MathError> {
        if !a.is_positive() {
            return Err(MathError::Domain);
        }
        if a == Rational::ONE {
            return Ok(Self::Rational(Rational::ZERO));
        }
        Ok(Self::Ln(a))
    }

    pub(super) const fn rational(self) -> Result<Rational, MathError> {
        match self {
            Self::Rational(q) => Ok(q),
            Self::Pi(_) | Self::Exp(_) | Self::Ln(_) => Err(MathError::Irrational),
        }
    }

    pub(super) fn neg(self) -> Result<Self, MathError> {
        match self {
            Self::Rational(q) => Ok(Self::Rational(q.neg())),
            Self::Pi(q) => Ok(Self::pi(q.neg())),
            Self::Ln(a) => Self::ln(a.recip()?),
            Self::Exp(_) => Err(MathError::Irrational),
        }
    }

    pub(super) fn abs(self) -> Result<Self, MathError> {
        match self {
            Self::Rational(q) => Ok(Self::Rational(q.abs())),
            Self::Pi(q) => Ok(Self::Pi(q.abs())),
            Self::Ln(a) if a < Rational::ONE => Self::ln(a.recip()?),
            Self::Exp(_) | Self::Ln(_) => Ok(self),
        }
    }

    pub(super) fn add(self, rhs: Self) -> Result<Self, MathError> {
        match (self, rhs) {
            (Self::Rational(q), x) if q.is_zero() => Ok(x),
            (x, Self::Rational(q)) if q.is_zero() => Ok(x),
            (Self::Rational(a), Self::Rational(b)) => Ok(Self::Rational(a.add(b)?)),
            (Self::Pi(p), Self::Pi(q)) => Ok(Self::pi(p.add(q)?)),
            (Self::Ln(a), Self::Ln(b)) => Self::ln(a.mul(b)?),
            _ => Err(MathError::Irrational),
        }
    }

    pub(super) fn sub(self, rhs: Self) -> Result<Self, MathError> {
        if self == rhs {
            return Ok(Self::Rational(Rational::ZERO));
        }
        self.add(rhs.neg()?)
    }

    pub(super) fn mul(self, rhs: Self) -> Result<Self, MathError> {
        match (self, rhs) {
            (Self::Rational(q), _) | (_, Self::Rational(q)) if q.is_zero() => {
                Ok(Self::Rational(Rational::ZERO))
            },
            (Self::Rational(q), x) | (x, Self::Rational(q))
                if q == Rational::ONE =>
            {
                Ok(x)
            },
            (Self::Rational(a), Self::Rational(b)) => Ok(Self::Rational(a.mul(b)?)),
            (Self::Rational(r), Self::Pi(q)) | (Self::Pi(q), Self::Rational(r)) => {
                Ok(Self::pi(r.mul(q)?))
            },
            (Self::Rational(r), Self::Ln(a)) | (Self::Ln(a), Self::Rational(r)) => {
                Self::ln(a.pow(r)?)
            },
            (Self::Exp(p), Self::Exp(q)) => Ok(Self::exp(p.add(q)?)),
            _ => Err(MathError::Irrational),
        }
    }

    pub(super) fn div(self, rhs: Self) -> Result<Self, MathError> {
        match (self, rhs) {
            (_, Self::Rational(r)) if r.is_zero() => Err(MathError::DivideByZero),
            (Self::Rational(q), _) if q.is_zero() => Ok(self),
            (x, Self::Rational(r)) if r == Rational::ONE => Ok(x),
            (Self::Rational(a), Self::Rational(b)) => Ok(Self::Rational(a.div(b)?)),
            (Self::Pi(q), Self::Rational(r)) => Ok(Self::pi(q.div(r)?)),
            (Self::Ln(a), Self::Rational(r)) => Self::ln(a.pow(r.recip()?)?),
            (Self::Pi(p), Self::Pi(q)) => Ok(Self::Rational(p.div(q)?)),
            (Self::Exp(p), Self::Exp(q)) => Ok(Self::exp(p.sub(q)?)),
            (Self::Ln(a), Self::Ln(b)) => {
                Ok(Self::Rational(transcendental::log_ratio(a, b)?))
            },
            _ => Err(MathError::Irrational),
        }
    }

    pub(super) fn pow(self, exp: Self) -> Result<Self, MathError> {
        match (self, exp) {
            (_, Self::Rational(e)) if e.is_zero() => {
                Ok(Self::Rational(Rational::ONE))
            },
            (x, Self::Rational(e)) if e == Rational::ONE => Ok(x),
            (Self::Rational(b), Self::Rational(e)) => Ok(Self::Rational(b.pow(e)?)),
            (Self::Rational(b), _) if b == Rational::ONE => Ok(self),
            (Self::Exp(q), Self::Rational(r)) => Ok(Self::exp(q.mul(r)?)),
            (Self::Exp(q), Self::Ln(a)) => Ok(Self::Rational(a.pow(q)?)),
            _ => Err(MathError::Irrational),
        }
    }
}
