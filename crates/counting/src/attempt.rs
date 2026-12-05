use crate::math::{self, Evaluated, MathError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attempt {
    Ignore,
    Value(Evaluated),
    Error(MathError),
}

const WRAPPERS: [&str; 7] = ["**", "__", "~~", "||", "*", "_", "`"];

fn is_plain_literal(candidate: &str) -> bool {
    !candidate.is_empty()
        && candidate.bytes().all(|b| b.is_ascii_digit())
        && !(candidate.starts_with('0') && candidate != "0")
}

fn plain_value(candidate: &str) -> Option<i64> {
    if is_plain_literal(candidate) { candidate.parse().ok() } else { None }
}

fn unwrap_markdown(mut s: &str) -> &str {
    for _ in 0..3 {
        let inner = WRAPPERS.iter().find_map(|w| {
            if s.starts_with(w) && s.ends_with(w) && s.len() > 2 * w.len() {
                s.get(w.len()..s.len() - w.len())
            } else {
                None
            }
        });
        match inner {
            Some(inner) => s = inner.trim(),
            None => break,
        }
    }
    s
}

const fn plain(value: i64) -> Attempt {
    Attempt::Value(Evaluated { value, used_math: false })
}

fn retry_prefixes(candidate: &str) -> Attempt {
    candidate
        .char_indices()
        .rev()
        .filter(|(_, c)| c.is_whitespace())
        .filter_map(|(i, _)| candidate.get(..i))
        .map(str::trim_end)
        .filter(|p| p.bytes().any(|b| b.is_ascii_digit()))
        .find_map(|p| math::evaluate(p).ok())
        .map_or(Attempt::Ignore, Attempt::Value)
}

#[must_use]
pub fn classify(content: &str, talking: bool, math: bool) -> Attempt {
    let text = unwrap_markdown(content.trim());
    if !text.bytes().any(|b| b.is_ascii_digit()) {
        return Attempt::Ignore;
    }

    if !math {
        let candidate = if talking {
            text.split_whitespace().next().unwrap_or_default()
        } else {
            text
        };
        return plain_value(candidate.trim_end_matches('!'))
            .map_or(Attempt::Ignore, plain);
    }

    let cut = math::clean_prefix_len(text);
    let candidate = if cut == text.len() {
        text
    } else if talking
        && cut > 0
        && let Some(prefix) = text.get(..cut)
        && prefix.chars().next_back().is_some_and(char::is_whitespace)
        && text
            .get(cut..)
            .and_then(|r| r.bytes().next())
            .is_some_and(|b| !b.is_ascii_digit())
    {
        prefix.trim_end()
    } else {
        return Attempt::Ignore;
    };

    let literal = candidate.trim_end_matches('!');
    if literal.len() < candidate.len() && is_plain_literal(literal) {
        return plain_value(literal).map_or(Attempt::Ignore, plain);
    }

    if !candidate.bytes().any(|b| b.is_ascii_digit())
        || candidate.len() > math::MAX_INPUT_BYTES
    {
        return Attempt::Ignore;
    }

    match math::evaluate(candidate) {
        Ok(e) => Attempt::Value(e),
        Err(MathError::TooComplex) => Attempt::Ignore,
        Err(MathError::Syntax) if talking => retry_prefixes(candidate),
        Err(e) => Attempt::Error(e),
    }
}
