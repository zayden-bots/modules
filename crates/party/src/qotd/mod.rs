use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serenity::all::Permissions;

use crate::kind::PromptKind;
use crate::settings::PartySettings;

pub(crate) mod cron;
pub(crate) mod post;

#[must_use]
pub fn today(now: Timestamp) -> Date {
    TimeZone::UTC.to_datetime(now).date()
}

#[must_use]
pub fn is_due(settings: &PartySettings, now: Timestamp) -> bool {
    if settings.qotd_channel_id.is_none_or(|id| id <= 0) {
        return false;
    }
    let Some(hour) = settings.qotd_hour_utc.filter(|h| (0..=23).contains(h)) else {
        return false;
    };
    settings.is_enabled(PromptKind::Qotd)
        && i16::from(TimeZone::UTC.to_datetime(now).hour()) >= hour
        && settings.qotd_last_posted.is_none_or(|d| d < today(now))
}

#[must_use]
pub fn can_manage(permissions: Option<Permissions>) -> bool {
    permissions.is_some_and(|p| {
        p.intersects(Permissions::MANAGE_GUILD | Permissions::ADMINISTRATOR)
    })
}
