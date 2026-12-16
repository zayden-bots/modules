use std::sync::Arc;

use regex::{Regex, RegexBuilder};

use crate::error::PatternError;

pub const MAX_PATTERN_CHARS: usize = 200;

const SIZE_LIMIT: usize = 1 << 16;
const NEST_LIMIT: u32 = 32;

#[derive(Debug)]
struct Compiled {
    source: String,
    regex: Regex,
}

#[derive(Debug, Clone)]
pub struct Pattern(Arc<Compiled>);

impl Pattern {
    pub fn new(source: &str) -> Result<Self, PatternError> {
        if source.trim().is_empty() {
            return Err(PatternError::Empty);
        }
        if source.chars().count() > MAX_PATTERN_CHARS {
            return Err(PatternError::TooLong);
        }
        let regex = RegexBuilder::new(source)
            .size_limit(SIZE_LIMIT)
            .dfa_size_limit(SIZE_LIMIT)
            .nest_limit(NEST_LIMIT)
            .build()
            .map_err(|e| {
                if matches!(e, regex::Error::CompiledTooBig(_)) {
                    PatternError::TooComplex
                } else {
                    PatternError::Invalid
                }
            })?;
        Ok(Self(Arc::new(Compiled { source: source.to_owned(), regex })))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0.source
    }

    #[must_use]
    pub fn is_match(&self, text: &str) -> bool {
        self.0.regex.is_match(text)
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.0.source == other.0.source
    }
}

impl Eq for Pattern {}
