pub const RECENT_CAP: usize = 10;
pub const QUARTERS_PER_SAVE: i32 = 4;
pub const PERSONAL_CAP_QUARTERS: i32 = 12;
pub const GUILD_CAP_MIN: i16 = 1;
pub const GUILD_CAP_MAX: i16 = 5;
pub const DEFAULT_GUILD_CAP: i16 = 2;
pub const SAVE_PRICE_COINS: i64 = 5_000;

use crate::error::CountingError;
use crate::sequence::{PRIME_INDEX_CAP, Sequence};
use crate::system::NumberSystem;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CountState {
    pub idx: i64,
    pub current: i64,
    pub best: i64,
    pub fails: i64,
    pub recent: Vec<i64>,
    pub record_run: bool,
    pub checkpoint_idx: i64,
    pub checkpoint_value: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    pub system: NumberSystem,
    pub sequence: Sequence,
    pub consecutive: u8,
    pub checkpoint_every: i64,
    pub cooldown_secs: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    pub user_id: i64,
    pub value: i64,
    pub since_last_secs: Option<i64>,
    pub lenient: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            system: NumberSystem::default(),
            sequence: Sequence::default(),
            consecutive: 1,
            checkpoint_every: 0,
            cooldown_secs: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailReason {
    WrongNumber { expected: i64 },
    DoubleCount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judgement {
    Correct { next: CountState, new_record: bool },
    Completed { next: CountState, reached: i64, new_record: bool },
    Wrong(FailReason),
    WrongStart { expected: i64 },
    Cooldown { remaining_secs: i64 },
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveSource {
    Personal,
    Guild,
}

#[must_use]
pub fn next_valid(rules: Rules, idx: i64, current: i64) -> Option<i64> {
    rules
        .sequence
        .successor(idx, current)
        .filter(|&next| rules.system.represents(next))
}

pub fn set_count_target(
    system: NumberSystem,
    sequence: Sequence,
    value: i64,
) -> Result<i64, CountingError> {
    if matches!(sequence, Sequence::Primes) && value > PRIME_INDEX_CAP {
        return Err(CountingError::CountTooLarge);
    }
    let idx = sequence.index_of(value).ok_or(CountingError::NotInSequence)?;
    let rules = Rules { system, sequence, ..Rules::default() };
    if !system.represents(value) || next_valid(rules, idx, value).is_none() {
        return Err(CountingError::Unrepresentable);
    }
    Ok(idx)
}

#[must_use]
pub fn expected(state: &CountState, rules: Rules) -> Option<i64> {
    next_valid(rules, state.idx, state.current)
}

#[must_use]
pub fn judge(state: &CountState, rules: Rules, turn: Turn) -> Judgement {
    let Turn { user_id, value, since_last_secs, lenient } = turn;
    let Some(expected) = expected(state, rules) else {
        return Judgement::WrongStart { expected: state.current };
    };
    if lenient && value != expected {
        return Judgement::Ignored;
    }
    let cooldown = i64::from(rules.cooldown_secs);
    if cooldown > 0
        && let Some(since) = since_last_secs
        && since.max(0) < cooldown
    {
        return Judgement::Cooldown { remaining_secs: cooldown - since.max(0) };
    }
    if rules.consecutive > 0
        && state
            .recent
            .iter()
            .take(usize::from(rules.consecutive))
            .any(|&u| u == user_id)
    {
        return if lenient {
            Judgement::Ignored
        } else {
            Judgement::Wrong(FailReason::DoubleCount)
        };
    }
    if value == expected {
        let idx = state.idx.saturating_add(1);
        let mut recent = Vec::with_capacity(RECENT_CAP);
        recent.push(user_id);
        recent.extend_from_slice(&state.recent);
        recent.truncate(RECENT_CAP);
        let on_checkpoint =
            rules.checkpoint_every > 0 && idx % rules.checkpoint_every == 0;
        let (checkpoint_idx, checkpoint_value) = if on_checkpoint {
            (idx, value)
        } else {
            (state.checkpoint_idx, state.checkpoint_value)
        };
        let next = CountState {
            idx,
            current: value,
            best: state.best.max(idx),
            fails: state.fails,
            recent,
            record_run: state.record_run || idx > state.best,
            checkpoint_idx,
            checkpoint_value,
        };
        let new_record = !state.record_run && state.best > 0 && idx > state.best;
        if next_valid(rules, idx, value).is_none() {
            return Judgement::Completed {
                reached: idx,
                new_record,
                next: CountState {
                    best: next.best,
                    fails: state.fails,
                    ..CountState::default()
                },
            };
        }
        return Judgement::Correct { next, new_record };
    }
    if state.idx == 0 {
        return Judgement::WrongStart { expected };
    }
    Judgement::Wrong(FailReason::WrongNumber { expected })
}

#[must_use]
pub const fn after_fail(state: &CountState, rules: Rules) -> CountState {
    let (idx, current, checkpoint_idx, checkpoint_value) = if rules.checkpoint_every
        > 0
        && 0 < state.checkpoint_idx
        && state.checkpoint_idx <= state.idx
    {
        (
            state.checkpoint_idx,
            state.checkpoint_value,
            state.checkpoint_idx,
            state.checkpoint_value,
        )
    } else {
        (0, 0, 0, 0)
    };
    CountState {
        idx,
        current,
        best: state.best,
        fails: state.fails.saturating_add(1),
        recent: Vec::new(),
        record_run: false,
        checkpoint_idx,
        checkpoint_value,
    }
}

#[must_use]
pub fn is_bypass(content: &str, member_roles: &[i64], bypass_roles: &[i64]) -> bool {
    !bypass_roles.is_empty()
        && content.trim_start().starts_with('!')
        && member_roles.iter().any(|role| bypass_roles.contains(role))
}

#[must_use]
pub const fn pick_save(
    personal_quarters: i32,
    guild_quarters: i32,
    guild_allowed: bool,
) -> Option<SaveSource> {
    if personal_quarters >= QUARTERS_PER_SAVE {
        Some(SaveSource::Personal)
    } else if guild_allowed && guild_quarters >= QUARTERS_PER_SAVE {
        Some(SaveSource::Guild)
    } else {
        None
    }
}

#[must_use]
pub fn format_saves(quarters: i32) -> String {
    let whole = quarters / QUARTERS_PER_SAVE;
    match quarters % QUARTERS_PER_SAVE {
        0 => format!("{whole}"),
        1 => format!("{whole}.25"),
        2 => format!("{whole}.5"),
        _ => format!("{whole}.75"),
    }
}

#[must_use]
pub fn coins_text(amount: i64) -> String {
    let digits = amount.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if amount < 0 {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
