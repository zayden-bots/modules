use std::fmt::Write as _;

use zayden_app::config::Shown;

use crate::error::RuleError;
use crate::pattern::Pattern;

pub const FREE_RULES: usize = 3;
pub const PRO_RULES: usize = 25;
pub const MIN_EACH_SPAMMY: i64 = 10;
pub const MIN_EACH_PIN: i64 = 100;
pub const MAX_RULE_N: i64 = 1_000_000_000;
pub const MAX_TEMPLATE: usize = 500;
pub const MAX_MESSAGE: usize = 2000;
pub const MAX_SET_COUNT: i64 = 1_000_000;
pub const MAX_PLAN_OPS: usize = 6;
pub const NOTIFY_USER_CAP: i64 = 10;
pub const NOTIFY_CHANNEL_CAP: i64 = 50;
pub const NOTIFY_EACH_MIN: i64 = 10;
pub const NOTIFY_FANOUT: usize = 25;

const EMOJI_MAX_BYTES: usize = 32;
const RULE_PREVIEW: usize = 80;
const PATTERN_PREVIEW: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    Each(i64),
    At(i64),
    AtLeast(i64),
    Score(i64),
    Fail,
    Regex(Pattern),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    AddRole(i64),
    RemoveRole(i64),
    UniqueRole(i64),
    Pin,
    Message(String),
    React(String),
    Lock,
    SetCount(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: i64,
    pub trigger: Trigger,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountEvent<'a> {
    Counted { idx: i64, user_correct: i64, content: &'a str },
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyMode {
    At,
    Each,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notification {
    pub id: i64,
    pub user_id: i64,
    pub mode: NotifyMode,
    pub n: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateVars<'a> {
    pub user_id: u64,
    pub channel_id: u64,
    pub count: &'a str,
    pub idx: i64,
    pub next: &'a str,
}

impl Trigger {
    #[must_use]
    pub fn from_db(kind: &str, n: i64, pattern: Option<&str>) -> Option<Self> {
        match kind {
            "each" => Some(Self::Each(n)),
            "at" => Some(Self::At(n)),
            "at_least" => Some(Self::AtLeast(n)),
            "score" => Some(Self::Score(n)),
            "fail" => Some(Self::Fail),
            "regex" => pattern.and_then(|p| Pattern::new(p).ok()).map(Self::Regex),
            _ => None,
        }
    }

    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Each(_) => "each",
            Self::At(_) => "at",
            Self::AtLeast(_) => "at_least",
            Self::Score(_) => "score",
            Self::Fail => "fail",
            Self::Regex(_) => "regex",
        }
    }

    #[must_use]
    pub const fn n(&self) -> i64 {
        match self {
            Self::Each(n) | Self::At(n) | Self::AtLeast(n) | Self::Score(n) => *n,
            Self::Fail | Self::Regex(_) => 0,
        }
    }

    #[must_use]
    pub fn pattern(&self) -> Option<&str> {
        match self {
            Self::Regex(pattern) => Some(pattern.as_str()),
            Self::Each(_)
            | Self::At(_)
            | Self::AtLeast(_)
            | Self::Score(_)
            | Self::Fail => None,
        }
    }
}

impl Action {
    #[must_use]
    pub fn from_db(
        kind: &str,
        role_id: Option<i64>,
        content: Option<String>,
        target: Option<i64>,
    ) -> Option<Self> {
        match kind {
            "add_role" => role_id.map(Self::AddRole),
            "remove_role" => role_id.map(Self::RemoveRole),
            "unique_role" => role_id.map(Self::UniqueRole),
            "pin" => Some(Self::Pin),
            "message" => content.map(Self::Message),
            "react" => content.map(Self::React),
            "lock" => Some(Self::Lock),
            "set_count" => target.map(Self::SetCount),
            _ => None,
        }
    }

    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::AddRole(_) => "add_role",
            Self::RemoveRole(_) => "remove_role",
            Self::UniqueRole(_) => "unique_role",
            Self::Pin => "pin",
            Self::Message(_) => "message",
            Self::React(_) => "react",
            Self::Lock => "lock",
            Self::SetCount(_) => "set_count",
        }
    }

    #[must_use]
    pub const fn role_id(&self) -> Option<i64> {
        match self {
            Self::AddRole(role)
            | Self::RemoveRole(role)
            | Self::UniqueRole(role) => Some(*role),
            Self::Pin
            | Self::Message(_)
            | Self::React(_)
            | Self::Lock
            | Self::SetCount(_) => None,
        }
    }

    #[must_use]
    pub const fn target(&self) -> Option<i64> {
        match self {
            Self::SetCount(target) => Some(*target),
            Self::AddRole(_)
            | Self::RemoveRole(_)
            | Self::UniqueRole(_)
            | Self::Pin
            | Self::Message(_)
            | Self::React(_)
            | Self::Lock => None,
        }
    }

    #[must_use]
    pub fn content(&self) -> Option<&str> {
        match self {
            Self::Message(content) | Self::React(content) => Some(content),
            Self::AddRole(_)
            | Self::RemoveRole(_)
            | Self::UniqueRole(_)
            | Self::Pin
            | Self::Lock
            | Self::SetCount(_) => None,
        }
    }
}

impl NotifyMode {
    #[must_use]
    pub fn from_db(mode: &str) -> Option<Self> {
        match mode {
            "at" => Some(Self::At),
            "each" => Some(Self::Each),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_db(self) -> &'static str {
        match self {
            Self::At => "at",
            Self::Each => "each",
        }
    }
}

#[must_use]
pub fn fires(trigger: &Trigger, event: CountEvent<'_>) -> bool {
    match (trigger, event) {
        (Trigger::Fail, CountEvent::Failed) => true,
        (Trigger::Each(n), CountEvent::Counted { idx, .. }) => {
            *n > 0 && idx > 0 && idx % n == 0
        },
        (Trigger::At(n), CountEvent::Counted { idx, .. }) => *n > 0 && idx == *n,
        (Trigger::AtLeast(n), CountEvent::Counted { idx, .. }) => {
            *n > 0 && idx >= *n
        },
        (Trigger::Score(n), CountEvent::Counted { user_correct, .. }) => {
            *n > 0 && user_correct == *n
        },
        (Trigger::Regex(pattern), CountEvent::Counted { content, .. }) => {
            pattern.is_match(content)
        },
        (Trigger::Fail, CountEvent::Counted { .. })
        | (
            Trigger::Each(_)
            | Trigger::At(_)
            | Trigger::AtLeast(_)
            | Trigger::Score(_)
            | Trigger::Regex(_),
            CountEvent::Failed,
        ) => false,
    }
}

#[must_use]
pub fn fired<'a>(
    rules: &'a [Rule],
    event: CountEvent<'_>,
    limit: usize,
) -> Vec<&'a Rule> {
    rules.iter().take(limit).filter(|rule| fires(&rule.trigger, event)).collect()
}

pub fn validate(trigger: &Trigger, action: &Action) -> Result<(), RuleError> {
    if !matches!(trigger, Trigger::Fail | Trigger::Regex(_))
        && !(1..=MAX_RULE_N).contains(&trigger.n())
    {
        return Err(RuleError::BadN);
    }
    let too_frequent = match (trigger, action) {
        (
            Trigger::AtLeast(_) | Trigger::Regex(_),
            Action::Message(_)
            | Action::Pin
            | Action::Lock
            | Action::React(_)
            | Action::SetCount(_),
        ) => true,
        (Trigger::Each(n), Action::Message(_) | Action::Lock) => {
            *n < MIN_EACH_SPAMMY
        },
        (Trigger::Each(n), Action::Pin | Action::SetCount(_)) => *n < MIN_EACH_PIN,
        _ => false,
    };
    if too_frequent {
        return Err(RuleError::TooFrequent);
    }
    if let Action::SetCount(target) = action {
        if matches!(trigger, Trigger::Fail) {
            return Err(RuleError::SetCountTrigger);
        }
        if !(0..=MAX_SET_COUNT).contains(target) {
            return Err(RuleError::BadTarget);
        }
    }
    match action {
        Action::Message(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() || text.chars().count() > MAX_TEMPLATE {
                return Err(RuleError::TemplateLength);
            }
        },
        Action::React(emoji) if !valid_emoji(emoji) => {
            return Err(RuleError::BadEmoji);
        },
        Action::React(_)
        | Action::AddRole(_)
        | Action::RemoveRole(_)
        | Action::UniqueRole(_)
        | Action::Pin
        | Action::Lock
        | Action::SetCount(_) => {},
    }
    Ok(())
}

#[must_use]
pub fn valid_emoji(s: &str) -> bool {
    let emoji = s.trim();
    (1..=EMOJI_MAX_BYTES).contains(&emoji.len())
        && !emoji.chars().any(|c| {
            c.is_ascii_alphanumeric()
                || c.is_whitespace()
                || matches!(c, '<' | '>' | ':' | '@' | '#')
        })
        && emoji.chars().any(|c| c >= '\u{a9}')
}

#[must_use]
pub fn render_template(tpl: &str, vars: &TemplateVars<'_>) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(open) = rest.find('{') {
        let (before, tail) = rest.split_at(open);
        out.push_str(before);
        if let Some(after) = tail.strip_prefix("{user}") {
            let _ = write!(out, "<@{}>", vars.user_id);
            rest = after;
        } else if let Some(after) = tail.strip_prefix("{channel}") {
            let _ = write!(out, "<#{}>", vars.channel_id);
            rest = after;
        } else if let Some(after) = tail.strip_prefix("{count}") {
            out.push_str(vars.count);
            rest = after;
        } else if let Some(after) = tail.strip_prefix("{idx}") {
            let _ = write!(out, "{}", vars.idx);
            rest = after;
        } else if let Some(after) = tail.strip_prefix("{next}") {
            out.push_str(vars.next);
            rest = after;
        } else {
            out.push('{');
            rest = tail.get(1..).unwrap_or_default();
        }
    }
    out.push_str(rest);
    if out.chars().count() > MAX_MESSAGE {
        out = out.chars().take(MAX_MESSAGE).collect();
    }
    out
}

#[must_use]
pub const fn is_due(notification: &Notification, idx: i64) -> bool {
    match notification.mode {
        NotifyMode::At => notification.n == idx,
        NotifyMode::Each => {
            notification.n > 0 && idx > 0 && idx % notification.n == 0
        },
    }
}

#[must_use]
pub fn notifications_due(
    list: &[Notification],
    idx: i64,
    skip_user: i64,
) -> Vec<Notification> {
    list.iter()
        .filter(|notification| {
            notification.user_id != skip_user && is_due(notification, idx)
        })
        .copied()
        .collect()
}

#[must_use]
pub fn pattern_preview(source: &str) -> String {
    let cleaned = source.replace('`', "'");
    let preview: String = cleaned.chars().take(PATTERN_PREVIEW).collect();
    if preview.len() < cleaned.len() { format!("{preview}…") } else { preview }
}

#[must_use]
pub fn trigger_text(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Each(n) => format!("every {n} counts"),
        Trigger::At(n) => format!("at count #{n}"),
        Trigger::AtLeast(n) => format!("every count from #{n}"),
        Trigger::Score(n) => format!("when a user reaches {n} correct counts"),
        Trigger::Fail => "when the count is ruined".to_owned(),
        Trigger::Regex(pattern) => {
            format!("when a count matches `{}`", pattern_preview(pattern.as_str()))
        },
    }
}

#[must_use]
pub fn action_text(action: &Action, role: &dyn Fn(i64) -> String) -> String {
    match action {
        Action::AddRole(id) => format!("give {}", role(*id)),
        Action::RemoveRole(id) => format!("remove {}", role(*id)),
        Action::UniqueRole(id) => format!("move {} to them", role(*id)),
        Action::Pin => "pin the count".to_owned(),
        Action::Message(text) => {
            let preview: String = text.chars().take(RULE_PREVIEW).collect();
            if preview.len() < text.len() {
                format!("send \"{preview}…\"")
            } else {
                format!("send \"{preview}\"")
            }
        },
        Action::React(emoji) => format!("react {emoji}"),
        Action::Lock => "lock the channel".to_owned(),
        Action::SetCount(value) => format!("set the count to {value}"),
    }
}

#[must_use]
pub fn log_text(trigger: &Trigger, action: &Action) -> String {
    let when = match trigger {
        Trigger::Regex(pattern) => {
            format!("when a count matches {}", Shown::code(pattern.as_str()))
        },
        Trigger::Each(_)
        | Trigger::At(_)
        | Trigger::AtLeast(_)
        | Trigger::Score(_)
        | Trigger::Fail => trigger_text(trigger),
    };
    let then = match action {
        Action::Message(text) => format!("send {}", Shown::code(text)),
        Action::React(emoji) => format!("react {}", Shown::code(emoji)),
        Action::AddRole(_)
        | Action::RemoveRole(_)
        | Action::UniqueRole(_)
        | Action::Pin
        | Action::Lock
        | Action::SetCount(_) => {
            action_text(action, &|role| Shown::role(Some(role)).to_string())
        },
    };
    format!("{when} → {then}")
}
