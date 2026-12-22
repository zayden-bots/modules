use serenity::all::{Colour, CreateComponent, CreateEmbed, CreateEmbedFooter};
use sqlx::PgPool;
use zayden_core::paginate::{Nav, PAGE_SIZE, Window, nav_row};

use crate::custom_id::{CountingId, LbNav};
use crate::error::Result;

pub const MAX_PAGE: u32 = contracts::board::MAX_PAGE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Board {
    Users,
    Current,
    High,
    Total,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Period {
    All,
    Month,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    pub guild_id: i64,
    pub channel_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: i64,
    pub value: i64,
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub rows: Vec<Row>,
    pub has_next: bool,
}

impl Board {
    pub const ALL: [Self; 4] = [Self::Users, Self::Current, Self::High, Self::Total];

    #[must_use]
    pub const fn code(self) -> char {
        match self {
            Self::Users => 'u',
            Self::Current => 'c',
            Self::High => 'h',
            Self::Total => 't',
        }
    }

    #[must_use]
    pub const fn from_code(c: char) -> Option<Self> {
        match c {
            'u' => Some(Self::Users),
            'c' => Some(Self::Current),
            'h' => Some(Self::High),
            't' => Some(Self::Total),
            _ => None,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Users => "Top counters",
            Self::Current => "Current count",
            Self::High => "High scores",
            Self::Total => "Total counts",
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Users => "users",
            Self::Current => "current",
            Self::High => "high",
            Self::Total => "total",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|board| board.as_str() == s)
    }
}

impl Period {
    #[must_use]
    pub const fn code(self) -> char {
        match self {
            Self::All => 'a',
            Self::Month => 'm',
        }
    }

    #[must_use]
    pub const fn from_code(c: char) -> Option<Self> {
        match c {
            'a' => Some(Self::All),
            'm' => Some(Self::Month),
            _ => None,
        }
    }
}

pub async fn page(
    pool: &PgPool,
    board: Board,
    scope: Scope,
    period: Period,
    page: u32,
) -> Result<Page> {
    let page = page.clamp(1, MAX_PAGE);
    let window = Window::new(page, PAGE_SIZE);
    let offset = window.offset();
    let limit = window.fetch_limit();
    let guild = scope.guild_id;
    let channel = scope.channel_id;
    let month = period == Period::Month;

    let rows: Vec<Row> = match (board, period) {
        (Board::Users, Period::All) => sqlx::query!(
            r#"SELECT user_id AS "id!", SUM(correct)::bigint AS "value!"
            FROM counting_user_stats
            WHERE guild_id = $1 AND ($2::bigint IS NULL OR channel_id = $2)
            GROUP BY user_id HAVING SUM(correct) > 0
            ORDER BY 2 DESC, 1 LIMIT $3 OFFSET $4"#,
            guild,
            channel,
            limit,
            offset
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| Row { id: row.id, value: row.value, live: false })
        .collect(),
        (Board::Users, Period::Month) => sqlx::query!(
            r#"SELECT user_id AS "id!", SUM(correct)::bigint AS "value!"
            FROM counting_monthly
            WHERE guild_id = $1 AND ($2::bigint IS NULL OR channel_id = $2)
                AND month = date_trunc('month', now() AT TIME ZONE 'UTC')::date
            GROUP BY user_id HAVING SUM(correct) > 0
            ORDER BY 2 DESC, 1 LIMIT $3 OFFSET $4"#,
            guild,
            channel,
            limit,
            offset
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| Row { id: row.id, value: row.value, live: false })
        .collect(),
        (Board::Current, Period::All | Period::Month) => sqlx::query!(
            r#"SELECT channel_id AS "id!", idx AS "value!"
            FROM counting_channels
            WHERE guild_id = $1 AND enabled AND ($2::bigint IS NULL OR channel_id = $2)
                AND idx > 0
            ORDER BY 2 DESC, 1 LIMIT $3 OFFSET $4"#,
            guild,
            channel,
            limit,
            offset
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| Row { id: row.id, value: row.value, live: false })
        .collect(),
        (Board::High, Period::All | Period::Month) => sqlx::query!(
            r#"SELECT channel_id AS "id!", reached AS "value!", FALSE AS "live!"
            FROM counting_runs
            WHERE guild_id = $1 AND ($2::bigint IS NULL OR channel_id = $2)
                AND reached > 0
                AND (NOT $3::bool OR ended_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC')
            UNION ALL
            SELECT channel_id, idx, TRUE
            FROM counting_channels
            WHERE guild_id = $1 AND enabled AND ($2::bigint IS NULL OR channel_id = $2)
                AND idx > 0
                AND (NOT $3::bool OR run_started_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC')
            ORDER BY 2 DESC, 1 LIMIT $4 OFFSET $5"#,
            guild,
            channel,
            month,
            limit,
            offset
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| Row { id: row.id, value: row.value, live: row.live })
        .collect(),
        (Board::Total, Period::All) => sqlx::query!(
            r#"SELECT channel_id AS "id!", SUM(correct)::bigint AS "value!"
            FROM counting_user_stats
            WHERE guild_id = $1 AND ($2::bigint IS NULL OR channel_id = $2)
            GROUP BY channel_id HAVING SUM(correct) > 0
            ORDER BY 2 DESC, 1 LIMIT $3 OFFSET $4"#,
            guild,
            channel,
            limit,
            offset
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| Row { id: row.id, value: row.value, live: false })
        .collect(),
        (Board::Total, Period::Month) => sqlx::query!(
            r#"SELECT channel_id AS "id!", SUM(correct)::bigint AS "value!"
            FROM counting_monthly
            WHERE guild_id = $1 AND ($2::bigint IS NULL OR channel_id = $2)
                AND month = date_trunc('month', now() AT TIME ZONE 'UTC')::date
            GROUP BY channel_id HAVING SUM(correct) > 0
            ORDER BY 2 DESC, 1 LIMIT $3 OFFSET $4"#,
            guild,
            channel,
            limit,
            offset
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| Row { id: row.id, value: row.value, live: false })
        .collect(),
    };

    let (rows, has_next) = window.split(rows);
    Ok(Page { rows, has_next })
}

/// 1-based position on the `Board::Users` pages.
pub async fn user_rank(
    pool: &PgPool,
    scope: Scope,
    period: Period,
    user_id: i64,
) -> Result<Option<i64>> {
    let rank = match period {
        Period::All => {
            sqlx::query_scalar!(
                r#"SELECT position AS "position!" FROM (
                    SELECT user_id, ROW_NUMBER() OVER (ORDER BY SUM(correct) DESC, user_id) AS position
                    FROM counting_user_stats
                    WHERE guild_id = $1 AND ($2::bigint IS NULL OR channel_id = $2)
                    GROUP BY user_id HAVING SUM(correct) > 0
                ) ranks WHERE user_id = $3"#,
                scope.guild_id,
                scope.channel_id,
                user_id
            )
            .fetch_optional(pool)
            .await?
        },
        Period::Month => {
            sqlx::query_scalar!(
                r#"SELECT position AS "position!" FROM (
                    SELECT user_id, ROW_NUMBER() OVER (ORDER BY SUM(correct) DESC, user_id) AS position
                    FROM counting_monthly
                    WHERE guild_id = $1 AND ($2::bigint IS NULL OR channel_id = $2)
                        AND month = date_trunc('month', now() AT TIME ZONE 'UTC')::date
                    GROUP BY user_id HAVING SUM(correct) > 0
                ) ranks WHERE user_id = $3"#,
                scope.guild_id,
                scope.channel_id,
                user_id
            )
            .fetch_optional(pool)
            .await?
        },
    };
    Ok(rank)
}

pub(crate) fn line(board: Board, position: u64, row: &Row) -> String {
    let place = match position {
        1 => "🥇".to_owned(),
        2 => "🥈".to_owned(),
        3 => "🥉".to_owned(),
        n => format!("#{n}"),
    };
    let subject = match board {
        Board::Users => format!("<@{}>", row.id),
        Board::Current | Board::High | Board::Total => format!("<#{}>", row.id),
    };
    let live = if board == Board::High && row.live { " (live)" } else { "" };
    format!("{place} {subject} — {}{live}", row.value)
}

pub fn render(
    board: Board,
    scope: Scope,
    period: Period,
    page_no: u32,
    page: &Page,
) -> (CreateEmbed<'static>, Vec<CreateComponent<'static>>) {
    let place =
        if scope.channel_id.is_some() { "This channel" } else { "This server" };
    let suffix = match period {
        Period::All => "",
        Period::Month => " · This month",
    };
    let first = u64::from(page_no.saturating_sub(1)) * u64::from(PAGE_SIZE);
    let lines = page
        .rows
        .iter()
        .zip(first + 1..)
        .map(|(row, position)| line(board, position, row))
        .collect::<Vec<_>>()
        .join("\n");
    let description =
        if lines.is_empty() { "No counts yet.".to_owned() } else { lines };

    let embed = CreateEmbed::new()
        .title(format!("🔢 {} · {place}{suffix}", board.label()))
        .description(description)
        .footer(CreateEmbedFooter::new(format!("Page {page_no}")))
        .colour(Colour::TEAL);

    let channel_id = scope.channel_id.map_or(0, |id| u64::try_from(id).unwrap_or(0));
    let id =
        |page, nav| CountingId::Leaderboard { board, period, channel_id, page, nav };
    let prev = id(page_no.saturating_sub(1).max(1), LbNav::Prev);
    let next = id(page_no.saturating_add(1).min(MAX_PAGE), LbNav::Next);
    let nav = Nav {
        prev: prev.to_string(),
        me: None,
        next: next.to_string(),
        page: page_no,
        has_next: page.has_next,
    };
    (embed, vec![CreateComponent::ActionRow(nav_row(nav))])
}
