use super::rational::Rational;
use super::{MathError, transcendental};

/// `Mono` is c·π^pi·e^e with c ≠ 0 and (pi, e) ≠ (0, 0); `Ln(a)` has a > 0, a ≠ 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Value {
    Rational(Rational),
    Mono { c: Rational, pi: Rational, e: Rational },
    Ln(Rational),
}

fn symbolic<T>(result: Result<T, MathError>) -> Result<T, MathError> {
    result.map_err(
        |e| {
            if e == MathError::NotExact { MathError::Irrational } else { e }
        },
    )
}

impl Value {
    pub(super) const fn mono(c: Rational, pi: Rational, e: Rational) -> Self {
        if c.is_zero() {
            Self::Rational(Rational::ZERO)
        } else if pi.is_zero() && e.is_zero() {
            Self::Rational(c)
        } else {
            Self::Mono { c, pi, e }
        }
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
            Self::Mono { .. } | Self::Ln(_) => Err(MathError::Irrational),
        }
    }

    pub(super) fn recip(self) -> Result<Self, MathError> {
        match self {
            Self::Rational(q) => Ok(Self::Rational(q.recip()?)),
            Self::Mono { c, pi, e } => Ok(Self::mono(c.recip()?, pi.neg(), e.neg())),
            Self::Ln(_) => Err(MathError::Irrational),
        }
    }

    pub(super) fn neg(self) -> Result<Self, MathError> {
        match self {
            Self::Rational(q) => Ok(Self::Rational(q.neg())),
            Self::Mono { c, pi, e } => Ok(Self::mono(c.neg(), pi, e)),
            Self::Ln(a) => Self::ln(a.recip()?),
        }
    }

    pub(super) fn abs(self) -> Result<Self, MathError> {
        match self {
            Self::Rational(q) => Ok(Self::Rational(q.abs())),
            Self::Mono { c, pi, e } => Ok(Self::mono(c.abs(), pi, e)),
            Self::Ln(a) if a < Rational::ONE => Self::ln(a.recip()?),
            Self::Ln(_) => Ok(self),
        }
    }

    pub(super) fn add(self, rhs: Self) -> Result<Self, MathError> {
        match (self, rhs) {
            (Self::Rational(q), x) if q.is_zero() => Ok(x),
            (x, Self::Rational(q)) if q.is_zero() => Ok(x),
            (Self::Rational(a), Self::Rational(b)) => Ok(Self::Rational(a.add(b)?)),
            (Self::Mono { c: c1, pi, e }, Self::Mono { c: c2, pi: pi2, e: e2 })
                if pi == pi2 && e == e2 =>
            {
                Ok(Self::mono(c1.add(c2)?, pi, e))
            },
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
            (Self::Rational(r), Self::Mono { c, pi, e })
            | (Self::Mono { c, pi, e }, Self::Rational(r)) => {
                Ok(Self::mono(r.mul(c)?, pi, e))
            },
            (
                Self::Mono { c: c1, pi: pi1, e: e1 },
                Self::Mono { c: c2, pi: pi2, e: e2 },
            ) => Ok(Self::mono(c1.mul(c2)?, pi1.add(pi2)?, e1.add(e2)?)),
            (Self::Rational(r), Self::Ln(a)) | (Self::Ln(a), Self::Rational(r)) => {
                Self::ln(symbolic(a.pow(r))?)
            },
            _ => Err(MathError::Irrational),
        }
    }

    pub(super) fn div(self, rhs: Self) -> Result<Self, MathError> {
        match (self, rhs) {
            (_, Self::Rational(r)) if r.is_zero() => Err(MathError::DivideByZero),
            (Self::Rational(q), _) if q.is_zero() => Ok(self),
            (x, Self::Rational(r)) if r == Rational::ONE => Ok(x),
            (Self::Rational(a), Self::Rational(b)) => Ok(Self::Rational(a.div(b)?)),
            (Self::Ln(a), Self::Rational(r)) => {
                Self::ln(symbolic(a.pow(r.recip()?))?)
            },
            (Self::Ln(a), Self::Ln(b)) => {
                Ok(Self::Rational(transcendental::log_ratio(a, b)?))
            },
            (Self::Mono { .. }, Self::Rational(_) | Self::Mono { .. })
            | (Self::Rational(_), Self::Mono { .. }) => self.mul(rhs.recip()?),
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
            (Self::Mono { c, pi, e }, Self::Rational(r)) => {
                let c = if c == Rational::ONE { c } else { symbolic(c.pow(r))? };
                Ok(Self::mono(c, pi.mul(r)?, e.mul(r)?))
            },
            (Self::Mono { c, pi, e: q }, Self::Ln(a))
                if c == Rational::ONE && pi.is_zero() =>
            {
                Ok(Self::Rational(symbolic(a.pow(q))?))
            },
            _ => Err(MathError::Irrational),
        }
    }
}
