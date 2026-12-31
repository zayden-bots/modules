use serde_json::Value;
use serenity::all::{Permissions, Timestamp, audit_log};
use zayden_core::escape_markdown;

const LONGEST_TEXT: usize = 200;
const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
pub(crate) const DAY: u64 = 24 * HOUR;
const YEAR: u64 = 365 * DAY;

const IGNORED: [&str; 15] = [
    "",
    "application_id",
    "asset",
    "available",
    "flags",
    "format_type",
    "guild_id",
    "id",
    "in_onboarding",
    "inviter_id",
    "permission_overwrites",
    "position",
    "sound_id",
    "user_id",
    "uses",
];

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Switch,
    Number,
    Limit(&'static str),
    Seconds(&'static str),
    Minutes,
    Bitrate,
    Colour,
    Channel,
    Channels,
    Roles,
    User,
    Permissions,
    OneOf(&'static [&'static str]),
    Hidden,
}

const CHANNEL_TYPES: &[&str] = &[
    "text",
    "",
    "voice",
    "",
    "category",
    "announcement",
    "",
    "",
    "",
    "",
    "",
    "",
    "",
    "stage",
    "",
    "forum",
    "media",
];

fn field(key: &str) -> Option<(&'static str, Kind)> {
    Some(match key {
        "name" => ("Name", Kind::Text),
        "title" => ("Title", Kind::Text),
        "description" => ("Description", Kind::Text),
        "topic" => ("Topic", Kind::Text),
        "nick" => ("Nickname", Kind::Text),
        "type" => ("Type", Kind::OneOf(CHANNEL_TYPES)),
        "parent_id" => ("Category", Kind::Channel),
        "channel_id" => ("Channel", Kind::Channel),
        "nsfw" => ("Age-restricted", Kind::Switch),
        "rate_limit_per_user" => ("Slowmode", Kind::Seconds("off")),
        "default_thread_rate_limit_per_user" => {
            ("Slowmode in new threads", Kind::Seconds("off"))
        },
        "default_auto_archive_duration" => ("New threads hide after", Kind::Minutes),
        "bitrate" => ("Bitrate", Kind::Bitrate),
        "user_limit" => ("Member limit", Kind::Limit("none")),
        "rtc_region" => ("Voice region", Kind::Text),
        "video_quality_mode" => {
            ("Video quality", Kind::OneOf(&["", "automatic", "720p"]))
        },
        "available_tags" => ("Forum tags", Kind::Hidden),
        "default_reaction_emoji" => ("Default reaction", Kind::Hidden),
        "color" => ("Colour", Kind::Colour),
        "colors" => ("Colours", Kind::Hidden),
        "hoist" => ("Shown separately", Kind::Switch),
        "mentionable" => ("Anyone can mention it", Kind::Switch),
        "permissions" => ("Permissions", Kind::Permissions),
        "icon_hash" => ("Icon", Kind::Hidden),
        "unicode_emoji" => ("Icon emoji", Kind::Text),
        "avatar_hash" => ("Avatar", Kind::Hidden),
        "banner_hash" => ("Banner", Kind::Hidden),
        "splash_hash" => ("Invite background", Kind::Hidden),
        "discovery_splash_hash" => ("Discovery image", Kind::Hidden),
        "owner_id" => ("Owner", Kind::User),
        "vanity_url_code" => ("Custom invite", Kind::Text),
        "preferred_locale" => ("Language", Kind::Text),
        "afk_channel_id" => ("AFK channel", Kind::Channel),
        "afk_timeout" => ("AFK after", Kind::Seconds("off")),
        "system_channel_id" => ("System messages channel", Kind::Channel),
        "system_channel_flags" => ("System messages", Kind::Hidden),
        "rules_channel_id" => ("Rules channel", Kind::Channel),
        "public_updates_channel_id" => ("Community updates channel", Kind::Channel),
        "widget_channel_id" => ("Widget channel", Kind::Channel),
        "widget_enabled" => ("Widget", Kind::Switch),
        "premium_progress_bar_enabled" => ("Boost progress bar", Kind::Switch),
        "mfa_level" => {
            ("2FA for moderation", Kind::OneOf(&["not needed", "needed"]))
        },
        "verification_level" => (
            "Verification level",
            Kind::OneOf(&["none", "low", "medium", "high", "highest"]),
        ),
        "explicit_content_filter" => (
            "Sensitive content filter",
            Kind::OneOf(&["off", "members without a role", "everyone"]),
        ),
        "default_message_notifications" => (
            "Default notifications",
            Kind::OneOf(&["all messages", "only mentions"]),
        ),
        "code" => ("Code", Kind::Text),
        "max_uses" => ("Uses", Kind::Limit("no limit")),
        "max_age" => ("Expires after", Kind::Seconds("never")),
        "temporary" => ("Only for one visit", Kind::Switch),
        "role_ids" => ("Gives the roles", Kind::Roles),
        "tags" => ("Related emoji", Kind::Text),
        "emoji_id" => ("Custom emoji", Kind::Hidden),
        "emoji_name" => ("Emoji", Kind::Text),
        "volume" => ("Volume", Kind::Number),
        "enabled" => ("Enabled", Kind::Switch),
        "actions" => ("Actions", Kind::Hidden),
        "trigger_metadata" => ("Filter", Kind::Hidden),
        "exempt_roles" => ("Exempt roles", Kind::Roles),
        "exempt_channels" => ("Exempt channels", Kind::Channels),
        "$add_keyword_filter" => ("Blocked words added", Kind::Hidden),
        "$remove_keyword_filter" => ("Blocked words removed", Kind::Hidden),
        "$add_regex_patterns" => ("Patterns added", Kind::Hidden),
        "$remove_regex_patterns" => ("Patterns removed", Kind::Hidden),
        "$add_allow_list" => ("Allowed words added", Kind::Hidden),
        "$remove_allow_list" => ("Allowed words removed", Kind::Hidden),
        "mute" => ("Muted in voice", Kind::Switch),
        "deaf" => ("Deafened in voice", Kind::Switch),
        "bypasses_verification" => ("Skips verification", Kind::Switch),
        _ => return None,
    })
}

pub(crate) struct Change {
    key: String,
    old: Option<Value>,
    new: Option<Value>,
}

#[derive(Clone, Copy)]
pub(crate) enum Side {
    Old,
    New,
}

impl Change {
    pub(crate) fn all(changes: &[audit_log::Change]) -> Vec<Self> {
        changes.iter().filter_map(Self::read).collect()
    }

    fn read(change: &audit_log::Change) -> Option<Self> {
        let mut fields = serde_json::to_value(change).ok()?;
        let mut take = |name| {
            fields.get_mut(name).map(Value::take).filter(|value| !value.is_null())
        };
        let key = take("key").and_then(|key| key.as_str().map(ToOwned::to_owned));
        Some(Self {
            key: key.unwrap_or_default(),
            old: take("old_value"),
            new: take("new_value"),
        })
    }

    pub(crate) fn is(&self, key: &str) -> bool {
        self.key == key
    }

    pub(crate) fn is_ignored(&self) -> bool {
        IGNORED.contains(&self.key.as_str())
    }

    pub(crate) const fn value(&self, side: Side) -> Option<&Value> {
        match side {
            Side::Old => self.old.as_ref(),
            Side::New => self.new.as_ref(),
        }
    }

    pub(crate) fn fact(&self, side: Side) -> Option<String> {
        let (label, kind) = field(&self.key)?;
        let value = printed(kind, self.value(side)?)?;
        Some(format!("**{label}:** {value}"))
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        let Some((label, kind)) = field(&self.key) else {
            let label = self.key.replace(['_', '$'], " ");
            return vec![format!("**{}:** {}", typed(label.trim()), self.verb())];
        };
        if matches!(kind, Kind::Permissions) {
            return self.permissions(label);
        }
        let old = shown(kind, self.old.as_ref());
        let new = shown(kind, self.new.as_ref());
        vec![match (old, new) {
            (Some(old), Some(new)) if old != new => {
                format!("**{label}:** {old} → {new}")
            },
            _ => format!("**{label}:** {}", self.verb()),
        }]
    }

    const fn verb(&self) -> &'static str {
        match (&self.old, &self.new) {
            (None, Some(_)) => "set",
            (Some(_), None) => "removed",
            _ => "changed",
        }
    }

    fn permissions(&self, label: &str) -> Vec<String> {
        let read = |value: &Option<Value>| {
            value.as_ref().and_then(permissions).unwrap_or_default()
        };
        let (old, new) = (read(&self.old), read(&self.new));
        let lines: Vec<_> = [
            permission_line("Permissions added", new - old),
            permission_line("Permissions removed", old - new),
        ]
        .into_iter()
        .flatten()
        .collect();
        // Discord can have permissions that Serenity doesn't know yet.
        if lines.is_empty() { vec![format!("**{label}:** changed")] } else { lines }
    }
}

pub(crate) fn permission_line(label: &str, set: Permissions) -> Option<String> {
    let names = set.get_permission_names();
    (!names.is_empty()).then(|| format!("**{label}:** {}", names.join(", ")))
}

fn permissions(value: &Value) -> Option<Permissions> {
    value.as_str()?.parse().ok().map(Permissions::from_bits_truncate)
}

fn shown(kind: Kind, value: Option<&Value>) -> Option<String> {
    match (value, kind) {
        (Some(value), kind) => printed(kind, value),
        (None, Kind::Switch) => Some("off".to_owned()),
        (None, Kind::Limit(zero) | Kind::Seconds(zero)) => Some(zero.to_owned()),
        (None, Kind::Hidden) => None,
        (None, _) => Some("none".to_owned()),
    }
}

fn printed(kind: Kind, value: &Value) -> Option<String> {
    let mention = |prefix: &str, value: &Value| {
        value
            .as_str()
            .filter(|id| id.bytes().all(|c| c.is_ascii_digit()))
            .map(|id| format!("<{prefix}{id}>"))
    };
    let mentions = |prefix: &str| {
        let ids: Option<Vec<_>> =
            value.as_array()?.iter().map(|id| mention(prefix, id)).collect();
        let ids = ids?;
        Some(if ids.is_empty() { "none".to_owned() } else { ids.join(", ") })
    };
    match kind {
        Kind::Text => value.as_str().map(typed),
        Kind::Switch => {
            value.as_bool().map(|on| if on { "on" } else { "off" }.to_owned())
        },
        Kind::Number => value.as_number().map(ToString::to_string),
        Kind::Limit(zero) => Some(match value.as_u64()? {
            0 => zero.to_owned(),
            limit => limit.to_string(),
        }),
        Kind::Seconds(zero) => Some(match value.as_u64()? {
            0 => zero.to_owned(),
            seconds => duration(seconds),
        }),
        Kind::Minutes => value.as_u64().map(|minutes| duration(minutes * MINUTE)),
        Kind::Bitrate => value.as_u64().map(|bits| format!("{} kbps", bits / 1000)),
        Kind::Colour => Some(match value.as_u64()? {
            0 => "none".to_owned(),
            colour => format!("#{colour:06x}"),
        }),
        Kind::Channel => mention("#", value),
        Kind::User => mention("@", value),
        Kind::Channels => mentions("#"),
        Kind::Roles => mentions("@&"),
        Kind::Permissions => {
            let names = permissions(value)?.get_permission_names();
            (!names.is_empty()).then(|| names.join(", "))
        },
        Kind::OneOf(names) => {
            // An app's type is text, such as "twitch".
            if let Some(text) = value.as_str() {
                return Some(typed(text));
            }
            let name = names.get(usize::try_from(value.as_u64()?).ok()?)?;
            (!name.is_empty()).then(|| (*name).to_owned())
        },
        Kind::Hidden => None,
    }
}

const fn changes_direction(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

pub(crate) fn safe(text: &str) -> String {
    escape_markdown(&text.replace(changes_direction, ""))
}

pub(crate) fn typed(text: &str) -> String {
    let text = text.replace(changes_direction, "");
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return "none".to_owned();
    }
    let mut chars = line.chars();
    let mut short: String = chars.by_ref().take(LONGEST_TEXT).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    escape_markdown(&short)
}

pub(crate) fn duration(seconds: u64) -> String {
    match seconds {
        s if s >= DAY && s.is_multiple_of(DAY) => counted(s / DAY, "day"),
        s if s >= HOUR && s.is_multiple_of(HOUR) => counted(s / HOUR, "hour"),
        s if s >= MINUTE && s.is_multiple_of(MINUTE) => {
            counted(s / MINUTE, "minute")
        },
        s => counted(s, "second"),
    }
}

pub(crate) fn roughly(seconds: u64) -> String {
    match seconds {
        s if s >= YEAR => counted(s / YEAR, "year"),
        s if s >= DAY => counted(s / DAY, "day"),
        s if s >= HOUR => counted(s / HOUR, "hour"),
        s if s >= MINUTE => counted(s / MINUTE, "minute"),
        _ => "less than a minute".to_owned(),
    }
}

fn counted(count: u64, unit: &str) -> String {
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

pub(crate) fn time_between(from: Timestamp, to: Timestamp) -> Option<String> {
    let seconds = to.unix_timestamp().checked_sub(from.unix_timestamp())?;
    let seconds = u64::try_from(seconds).ok().filter(|seconds| *seconds > 0)?;
    let minutes = (seconds + MINUTE / 2) / MINUTE;
    Some(duration(if minutes == 0 { seconds } else { minutes * MINUTE }))
}
