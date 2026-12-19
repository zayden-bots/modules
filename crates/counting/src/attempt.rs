use crate::math::{self, Evaluated, MathError};
use crate::system::{self, NumberSystem};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attempt {
    Ignore,
    Value(Evaluated),
    /// `3!` reads as both "3" and "3 factorial"; the count accepts whichever is
    /// next.
    Either {
        literal: i64,
        factorial: Evaluated,
    },
    Guess(i64),
    Error(MathError),
}

const TRAILING: [char; 6] = ['.', ',', '?', '!', ':', ';'];

const WRAPPERS: [&str; 7] = ["**", "__", "~~", "||", "*", "_", "`"];

const MAX_OTHER_BYTES: usize = 512;
const MAX_WORD_TOKENS: usize = 64;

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
    Attempt::Value(Evaluated { value, expr: None })
}

fn retry_prefixes(candidate: &str, scale: i64) -> Attempt {
    candidate
        .char_indices()
        .rev()
        .filter(|(_, c)| c.is_whitespace())
        .filter_map(|(i, _)| candidate.get(..i))
        .map(str::trim_end)
        .filter(|p| p.bytes().any(|b| b.is_ascii_digit()))
        .find_map(|p| math::evaluate_scaled(p, scale).ok())
        .map_or(Attempt::Ignore, Attempt::Value)
}

fn classify_other(content: &str, system: NumberSystem, talking: bool) -> Attempt {
    let text = unwrap_markdown(content.trim());
    if text.is_empty() || text.len() > MAX_OTHER_BYTES {
        return Attempt::Ignore;
    }
    let attempt = |candidate: &str| {
        system.parse(candidate).map(|value| {
            if system == NumberSystem::Base64
                || candidate.bytes().any(|b| b.is_ascii_digit())
            {
                plain(value)
            } else {
                Attempt::Guess(value)
            }
        })
    };
    if !talking {
        return attempt(text.trim_end_matches('!').trim_end())
            .unwrap_or(Attempt::Ignore);
    }
    let tokens: Vec<&str> = text.split_whitespace().take(MAX_WORD_TOKENS).collect();
    let words = system == NumberSystem::Words;
    let max_tokens = if words { MAX_WORD_TOKENS } else { 1 };
    (1..=tokens.len().min(max_tokens))
        .rev()
        .filter(|&n| {
            !words
                || tokens.get(n).is_none_or(|next| !system::continues_number(next))
        })
        .filter_map(|n| tokens.get(..n))
        .find_map(|prefix| {
            attempt(prefix.join(" ").trim_end_matches(TRAILING).trim_end())
        })
        .unwrap_or(Attempt::Ignore)
}

#[must_use]
pub fn classify(
    content: &str,
    system: NumberSystem,
    talking: bool,
    math: bool,
) -> Attempt {
    if !system.allows_math() {
        return classify_other(content, system, talking);
    }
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
        return system
            .parse(candidate.trim_end_matches('!'))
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
    if literal.len() < candidate.len()
        && let Some(value) = system.parse(literal)
    {
        return match math::evaluate_scaled(candidate, system.scale()) {
            Ok(factorial) if factorial.value != value => {
                Attempt::Either { literal: value, factorial }
            },
            _ => plain(value),
        };
    }

    if !candidate.bytes().any(|b| b.is_ascii_digit())
        || candidate.len() > math::MAX_INPUT_BYTES
    {
        return Attempt::Ignore;
    }

    if system != NumberSystem::Decimal
        && let Some(value) = system.parse(candidate)
    {
        return plain(value);
    }

    match math::evaluate_scaled(candidate, system.scale()) {
        Ok(e) => Attempt::Value(e),
        Err(MathError::TooComplex) => Attempt::Ignore,
        Err(MathError::Syntax | MathError::Irrational) if talking => {
            retry_prefixes(candidate, system.scale())
        },
        Err(e) => Attempt::Error(e),
    }
}
