pub const RECENT_CAP: usize = 10;
pub const QUARTERS_PER_SAVE: i32 = 4;
pub const PERSONAL_CAP_QUARTERS: i32 = 12;
pub const GUILD_CAP_MIN: i16 = 1;
pub const GUILD_CAP_MAX: i16 = 5;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CountState {
    pub idx: i64,
    pub current: i64,
    pub best: i64,
    pub fails: i64,
    pub recent: Vec<i64>,
    pub record_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    pub start: i64,
    pub step: i64,
    pub consecutive: u8,
}

impl Default for Rules {
    fn default() -> Self {
        Self { start: 1, step: 1, consecutive: 1 }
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
    Wrong(FailReason),
    WrongStart { expected: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveSource {
    Personal,
    Guild,
}

#[must_use]
pub fn expected(state: &CountState, rules: Rules) -> Option<i64> {
    state
        .idx
        .checked_mul(rules.step)
        .and_then(|offset| rules.start.checked_add(offset))
}

#[must_use]
pub fn judge(
    state: &CountState,
    rules: Rules,
    user_id: i64,
    value: i64,
) -> Judgement {
    if rules.consecutive > 0
        && state
            .recent
            .iter()
            .take(usize::from(rules.consecutive))
            .any(|&u| u == user_id)
    {
        return Judgement::Wrong(FailReason::DoubleCount);
    }
    let Some(expected) = expected(state, rules) else {
        return Judgement::WrongStart { expected: state.current };
    };
    if value == expected {
        let idx = state.idx.saturating_add(1);
        let mut recent = Vec::with_capacity(RECENT_CAP);
        recent.push(user_id);
        recent.extend_from_slice(&state.recent);
        recent.truncate(RECENT_CAP);
        return Judgement::Correct {
            next: CountState {
                idx,
                current: value,
                best: state.best.max(idx),
                fails: state.fails,
                recent,
                record_run: state.record_run || idx > state.best,
            },
            new_record: !state.record_run && state.best > 0 && idx > state.best,
        };
    }
    if state.idx == 0 {
        return Judgement::WrongStart { expected };
    }
    Judgement::Wrong(FailReason::WrongNumber { expected })
}

#[must_use]
pub const fn after_fail(state: &CountState) -> CountState {
    CountState {
        idx: 0,
        current: 0,
        best: state.best,
        fails: state.fails.saturating_add(1),
        recent: Vec::new(),
        record_run: false,
    }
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
