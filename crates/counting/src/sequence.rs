pub const PRIME_NTH_CAP: i64 = 1_000_000;
pub const PRIME_INDEX_CAP: i64 = 1_000_000;

const MR_BASES: [u64; 12] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sequence {
    Step { start: i64, step: i64 },
    Primes,
    Squares,
    Triangular,
    Fibonacci,
}

impl Default for Sequence {
    fn default() -> Self {
        Self::Step { start: 1, step: 1 }
    }
}

impl Sequence {
    pub const KINDS: [&'static str; 5] =
        ["step", "primes", "squares", "triangular", "fibonacci"];

    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Step { .. } => "step",
            Self::Primes => "primes",
            Self::Squares => "squares",
            Self::Triangular => "triangular",
            Self::Fibonacci => "fibonacci",
        }
    }

    #[must_use]
    pub fn from_db(kind: &str, start: i64, step: i64) -> Option<Self> {
        match kind {
            "step" => Some(Self::Step { start, step }),
            "primes" => Some(Self::Primes),
            "squares" => Some(Self::Squares),
            "triangular" => Some(Self::Triangular),
            "fibonacci" => Some(Self::Fibonacci),
            _ => None,
        }
    }

    #[must_use]
    pub const fn columns(self) -> (&'static str, i64, i64) {
        match self {
            Self::Step { start, step } => ("step", start, step),
            Self::Primes | Self::Squares | Self::Triangular | Self::Fibonacci => {
                (self.kind(), 1, 1)
            },
        }
    }

    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::Step { start, step: 1 } => format!("Counting up from {start}"),
            Self::Step { start, step } if step > 1 => {
                format!("Counting by {step} from {start}")
            },
            Self::Step { start, step } => {
                format!("Counting down by {} from {start}", step.unsigned_abs())
            },
            Self::Primes => "Primes".to_owned(),
            Self::Squares => "Squares".to_owned(),
            Self::Triangular => "Triangular numbers".to_owned(),
            Self::Fibonacci => "Fibonacci".to_owned(),
        }
    }

    #[must_use]
    pub fn nth(self, n: i64) -> Option<i64> {
        if n < 1 {
            return None;
        }
        match self {
            Self::Step { start, step } => {
                start.checked_add((n - 1).checked_mul(step)?)
            },
            Self::Primes => {
                if n > PRIME_NTH_CAP {
                    return None;
                }
                let mut current = 2;
                for _ in 1..n {
                    current = next_prime(current)?;
                }
                Some(current)
            },
            Self::Squares => n.checked_mul(n),
            Self::Triangular => {
                let next = n.checked_add(1)?;
                if n % 2 == 0 {
                    (n / 2).checked_mul(next)
                } else {
                    n.checked_mul(next / 2)
                }
            },
            Self::Fibonacci => {
                let (mut a, mut b) = (1_i64, 1_i64);
                for _ in 1..n {
                    let next = a.checked_add(b)?;
                    a = b;
                    b = next;
                }
                Some(b)
            },
        }
    }

    #[must_use]
    pub fn successor(self, idx: i64, current: i64) -> Option<i64> {
        if idx < 0 {
            return None;
        }
        match self {
            Self::Primes => {
                if idx == 0 {
                    Some(2)
                } else {
                    next_prime(current)
                }
            },
            Self::Step { .. }
            | Self::Squares
            | Self::Triangular
            | Self::Fibonacci => self.nth(idx.checked_add(1)?),
        }
    }

    #[must_use]
    pub fn index_of(self, value: i64) -> Option<i64> {
        match self {
            Self::Step { start, step } => {
                let d = value.checked_sub(start)?;
                if d.checked_rem(step)? != 0 {
                    return None;
                }
                let q = d.checked_div(step)?;
                if q < 0 { None } else { q.checked_add(1) }
            },
            Self::Squares => {
                if value < 1 {
                    return None;
                }
                let r = value.isqrt();
                (r.checked_mul(r)? == value).then_some(r)
            },
            Self::Triangular => {
                if value < 1 {
                    return None;
                }
                let root = (8 * i128::from(value) + 1).isqrt();
                let k = i64::try_from((root - 1) / 2).ok()?;
                (self.nth(k)? == value).then_some(k)
            },
            Self::Fibonacci => {
                let mut k = 1;
                while let Some(term) = self.nth(k) {
                    if term == value {
                        return Some(k);
                    }
                    if term > value {
                        return None;
                    }
                    k += 1;
                }
                None
            },
            Self::Primes => prime_index(value),
        }
    }
}

fn prime_index(value: i64) -> Option<i64> {
    if !(2..=PRIME_INDEX_CAP).contains(&value) || !is_prime(value) {
        return None;
    }
    let limit = usize::try_from(value).ok()?;
    let size = (limit - 1) / 2 + 1;
    let mut composite = vec![false; size];
    let mut i = 1;
    while (2 * i + 1) * (2 * i + 1) <= limit {
        if composite.get(i) == Some(&false) {
            let p = 2 * i + 1;
            let mut j = (p * p - 1) / 2;
            while let Some(slot) = composite.get_mut(j) {
                *slot = true;
                j += p;
            }
        }
        i += 1;
    }
    let odd_primes = composite.iter().skip(1).filter(|&&c| !c).count();
    i64::try_from(odd_primes).ok()?.checked_add(1)
}

fn next_prime(current: i64) -> Option<i64> {
    if current < 2 {
        return Some(2);
    }
    let mut candidate = if current % 2 == 0 {
        current.checked_add(1)?
    } else {
        current.checked_add(2)?
    };
    loop {
        if is_prime(candidate) {
            return Some(candidate);
        }
        candidate = candidate.checked_add(2)?;
    }
}

fn mul_mod(a: u64, b: u64, m: u64) -> u64 {
    u64::try_from(u128::from(a) * u128::from(b) % u128::from(m)).unwrap_or(0)
}

fn pow_mod(mut base: u64, mut exp: u64, m: u64) -> u64 {
    let mut result = 1;
    base %= m;
    while exp > 0 {
        if exp & 1 == 1 {
            result = mul_mod(result, base, m);
        }
        base = mul_mod(base, base, m);
        exp >>= 1;
    }
    result
}

#[must_use]
pub fn is_prime(n: i64) -> bool {
    let Ok(n) = u64::try_from(n) else {
        return false;
    };
    if n < 2 {
        return false;
    }
    for p in MR_BASES {
        if n == p {
            return true;
        }
        if n % p == 0 {
            return false;
        }
    }
    let mut d = n - 1;
    let s = d.trailing_zeros();
    d >>= s;
    'bases: for a in MR_BASES {
        let mut x = pow_mod(a, d, n);
        if x == 1 || x == n - 1 {
            continue;
        }
        for _ in 1..s {
            x = mul_mod(x, x, n);
            if x == n - 1 {
                continue 'bases;
            }
        }
        return false;
    }
    true
}
