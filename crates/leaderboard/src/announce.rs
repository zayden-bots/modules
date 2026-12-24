use std::iter::once;

use contracts::{BoardPeriod, Place, Subject};
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use serenity::all::{
    Colour,
    CreateAllowedMentions,
    CreateEmbed,
    CreateEmbedFooter,
    CreateMessage,
    GenericChannelId,
    GuildId,
    Http,
    UserId,
};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::tasks::{NewTask, ScheduledTasks};
use zayden_core::{as_u64, is_transient};

use crate::error::Result;
use crate::names::Names;
use crate::privacy::{Audience, HIDDEN};
use crate::render::medal;

pub const ANNOUNCE: &str = "leaderboard_announce";

const RETRY: SignedDuration = SignedDuration::from_mins(1);
const MAX_RETRIES: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub user: i64,
    pub text: String,
}

/// The winners of a period, as posted in one channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announcement {
    pub guild: i64,
    pub channel: i64,
    pub title: String,
    pub above: Option<String>,
    pub lines: Vec<Line>,
    pub below: Option<String>,
    /// The role the winners got.
    #[serde(default)]
    pub role: Option<i64>,
    pub footer: String,
    /// The winners can be from other servers, where a mention would show an id.
    pub by_name: bool,
    #[serde(default)]
    pub attempt: u32,
}

#[must_use]
pub fn period_name(period: BoardPeriod, start: Date) -> String {
    match period {
        BoardPeriod::All => String::new(),
        BoardPeriod::Week => format!("Week of {}", start.strftime("%-d %B %Y")),
        BoardPeriod::Month => start.strftime("%B %Y").to_string(),
    }
}

fn key_prefix(guild: i64, rule: &str) -> String {
    format!("leaderboard:announce:{guild}:{rule}:")
}

#[must_use]
pub fn key(guild: i64, rule: &str, start: Date) -> String {
    format!("{}{start}", key_prefix(guild, rule))
}

/// Drops the posts of a rule that are still waiting.
pub async fn withdraw(
    conn: &mut PgConnection,
    guild: i64,
    rule: &str,
) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM scheduled_tasks WHERE kind = $1 AND starts_with(key, $2)",
        ANNOUNCE,
        key_prefix(guild, rule)
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Queues the post for the bot that serves the guild.
pub async fn queue(
    conn: &mut PgConnection,
    slot: Slot,
    key: String,
    announcement: &Announcement,
    run_at: Timestamp,
) -> Result<()> {
    let payload = serde_json::to_value(announcement)?;
    let task = NewTask { kind: ANNOUNCE, key, run_at, payload };
    ScheduledTasks::upsert_for_guild(conn, announcement.guild, slot, &task).await?;
    Ok(())
}

async fn send(
    pool: &PgPool,
    http: &Http,
    names: &Names,
    announcement: &Announcement,
) -> serenity::Result<()> {
    let place = if announcement.by_name {
        Place::Global
    } else {
        Place::Server(GuildId::new(as_u64(announcement.guild)))
    };
    let subjects: Vec<_> = announcement
        .lines
        .iter()
        .map(|line| Subject::User(UserId::new(as_u64(line.user))))
        .collect();
    let labels = names.label(http, pool, Audience::Everyone, place, &subjects).await;
    // Discord lists who has a role behind its mention.
    let role = announcement
        .role
        .filter(|_| labels.iter().all(|label| **label != *HIDDEN))
        .map(|role| format!("They have <@&{role}> until the next winners."));

    let lines: Vec<_> = announcement
        .lines
        .iter()
        .zip(labels)
        .zip(1..)
        .map(|((line, label), position)| {
            format!("{} {label} — {}", medal(position), line.text)
        })
        .collect();
    let description: Vec<_> = announcement
        .above
        .clone()
        .into_iter()
        .chain(once(lines.join("\n")))
        .chain(announcement.below.clone())
        .chain(role)
        .collect();
    let embed = CreateEmbed::new()
        .title(announcement.title.as_str())
        .description(description.join("\n\n"))
        .footer(CreateEmbedFooter::new(announcement.footer.as_str()))
        .colour(Colour::GOLD);
    let message = CreateMessage::new()
        .embed(embed)
        .allowed_mentions(CreateAllowedMentions::new());
    GenericChannelId::new(as_u64(announcement.channel))
        .send_message(http, message)
        .await?;
    Ok(())
}

/// The task poller drops failed tasks, so a passing failure queues itself again.
pub async fn run(
    pool: &PgPool,
    http: &Http,
    names: &Names,
    slot: Slot,
    key: &str,
    mut announcement: Announcement,
) -> Result<()> {
    let Err(error) = send(pool, http, names, &announcement).await else {
        return Ok(());
    };
    if is_transient(&error) && announcement.attempt < MAX_RETRIES {
        announcement.attempt += 1;
        let run_at = Timestamp::now().checked_add(RETRY).unwrap_or(Timestamp::MAX);
        let mut conn = pool.acquire().await?;
        queue(&mut conn, slot, key.to_owned(), &announcement, run_at).await?;
    }
    Err(error.into())
}
