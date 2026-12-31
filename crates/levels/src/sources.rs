use std::collections::{BTreeMap, HashMap};

use contracts::{Activity, Game};
use sqlx::{Connection, PgConnection, PgExecutor};
use zayden_app::config::{Area, Field, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;

const FULL: i16 = 100;

const AREA: Area = Area::new("Levels");

/// A server hands out this much a day per active member before grants halve.
const XP_PER_ACTIVE_MEMBER: i64 = 150;
const MIN_ACTIVE_MEMBERS: i64 = 3;

/// What earns XP besides messages.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum XpSource {
    Trivia,
    Arcade,
    Jellyfin,
    Chess,
    Counting,
    Voice,
    Ticket,
    Suggestion,
}

impl XpSource {
    pub const ALL: [Self; 8] = [
        Self::Trivia,
        Self::Arcade,
        Self::Jellyfin,
        Self::Chess,
        Self::Counting,
        Self::Voice,
        Self::Ticket,
        Self::Suggestion,
    ];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Trivia => "trivia",
            Self::Arcade => "arcade",
            Self::Jellyfin => "jellyfin",
            Self::Chess => "chess",
            Self::Counting => "counting",
            Self::Voice => "voice",
            Self::Ticket => "ticket",
            Self::Suggestion => "suggestion",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Trivia => "Trivia answers",
            Self::Arcade => "Arcade games",
            Self::Jellyfin => "Guess the title",
            Self::Chess => "Daily chess",
            Self::Counting => "Counting",
            Self::Voice => "Voice time",
            Self::Ticket => "Solved tickets",
            Self::Suggestion => "Accepted suggestions",
        }
    }

    #[must_use]
    pub const fn xp(self) -> i64 {
        match self {
            Self::Trivia => 20,
            Self::Arcade | Self::Jellyfin => 15,
            Self::Chess | Self::Ticket => 40,
            Self::Counting => 3,
            Self::Voice => 2,
            Self::Suggestion => 50,
        }
    }

    #[must_use]
    pub const fn allowance(self) -> i64 {
        match self {
            Self::Trivia | Self::Arcade | Self::Jellyfin => 10,
            Self::Chess => 1,
            Self::Counting => 50,
            Self::Voice => 120,
            Self::Ticket => 5,
            Self::Suggestion => 3,
        }
    }

    #[must_use]
    pub const fn of(kind: Activity) -> (Self, i64) {
        match kind {
            Activity::AnswerCorrect => (Self::Trivia, 1),
            Activity::GameWon(Game::Arcade) => (Self::Arcade, 1),
            Activity::GameWon(Game::Jellyfin) => (Self::Jellyfin, 1),
            Activity::GameWon(Game::Chess) => (Self::Chess, 1),
            Activity::Counted => (Self::Counting, 1),
            Activity::VoiceTime { minutes } => (Self::Voice, minutes as i64),
            Activity::TicketSolved => (Self::Ticket, 1),
            Activity::SuggestionAccepted => (Self::Suggestion, 1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    pub units: i64,
    /// Units the member already took from this source today, over all servers.
    pub taken: i64,
    /// Activity XP the server already gave out today.
    pub earned: i64,
    /// Members who earned message XP in the server in the last week.
    pub active: i64,
    /// The server's setting for the source.
    pub percent: i16,
}

#[must_use]
pub fn activity_xp(source: XpSource, terms: Terms) -> i64 {
    if terms.percent <= 0 || terms.units <= 0 {
        return 0;
    }
    let allowance = i128::from(source.allowance());
    let budget = i128::from(XP_PER_ACTIVE_MEMBER)
        * i128::from(terms.active.max(MIN_ACTIVE_MEMBERS));

    let paid = i128::from(source.xp())
        * i128::from(terms.units)
        * allowance
        * budget
        * i128::from(terms.percent);
    let share = (allowance + i128::from(terms.taken.max(0)))
        * (budget + i128::from(terms.earned.max(0)))
        * i128::from(FULL);
    let rounded = (2 * paid + share) / (2 * share);
    i64::try_from(rounded).unwrap_or(i64::MAX).max(1)
}

pub async fn percentages(
    executor: impl PgExecutor<'_>,
    guild: i64,
) -> sqlx::Result<Vec<(XpSource, i16)>> {
    let saved: HashMap<String, i16> = sqlx::query!(
        "SELECT source, percent FROM guild_xp_sources WHERE guild_id = $1",
        guild
    )
    .fetch_all(executor)
    .await?
    .into_iter()
    .map(|row| (row.source, row.percent))
    .collect();

    Ok(XpSource::ALL
        .into_iter()
        .map(|source| (source, saved.get(source.key()).copied().unwrap_or(FULL)))
        .collect())
}

fn shown(percentages: &[(XpSource, i16)]) -> Vec<Field> {
    percentages
        .iter()
        .map(|(source, percent)| {
            (source.label(), Shown::plain(format_args!("{percent}%")))
        })
        .collect()
}

pub async fn save_percentages(
    conn: &mut PgConnection,
    guild: i64,
    rows: &[(XpSource, i16)],
    by: Editor,
) -> sqlx::Result<()> {
    // By key, so two saves at once lock rows in the same order.
    let rows: BTreeMap<&str, i16> =
        rows.iter().map(|(source, percent)| (source.key(), *percent)).collect();

    let mut tx = conn.begin().await?;
    AREA.lock(&mut tx, guild).await?;
    ensure_guild(&mut *tx, guild).await?;
    let old = percentages(&mut *tx, guild).await?;
    for (source, percent) in rows {
        if percent == FULL {
            sqlx::query!(
                "DELETE FROM guild_xp_sources WHERE guild_id = $1 AND source = $2",
                guild,
                source
            )
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query!(
                "INSERT INTO guild_xp_sources (guild_id, source, percent)
                VALUES ($1, $2, $3)
                ON CONFLICT (guild_id, source) DO UPDATE SET percent = EXCLUDED.percent",
                guild,
                source,
                percent
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    let new = percentages(&mut *tx, guild).await?;
    AREA.log(&mut tx, guild, by, &changes(&shown(&old), &shown(&new))).await?;
    tx.commit().await
}
