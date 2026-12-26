use std::collections::HashSet;

use contracts::privacy::HIDDEN;
use jiff::civil::Date;
use jiff_sqlx::ToSqlx;
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_core::as_u64;
use zayden_core::paginate::{PAGE_SIZE, Window};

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

/// `month` is the first day of a closed month for `Period::Month`; `None` is the
/// running one. Only `Board::Users` and `Board::Total` read it.
#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
)]
pub async fn page(
    pool: &PgPool,
    board: Board,
    scope: Scope,
    period: Period,
    month: Option<Date>,
    page: u32,
) -> Result<Page> {
    let page = page.clamp(1, MAX_PAGE);
    let window = Window::new(page, PAGE_SIZE);
    let offset = window.offset();
    let limit = window.fetch_limit();
    let guild = scope.guild_id;
    let channel = scope.channel_id;
    let monthly = period == Period::Month;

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
                AND month = COALESCE($5::date, date_trunc('month', now() AT TIME ZONE 'UTC')::date)
            GROUP BY user_id HAVING SUM(correct) > 0
            ORDER BY 2 DESC, 1 LIMIT $3 OFFSET $4"#,
            guild,
            channel,
            limit,
            offset,
            month.map(Date::to_sqlx) as Option<jiff_sqlx::Date>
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
            monthly,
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
                AND month = COALESCE($5::date, date_trunc('month', now() AT TIME ZONE 'UTC')::date)
            GROUP BY channel_id HAVING SUM(correct) > 0
            ORDER BY 2 DESC, 1 LIMIT $3 OFFSET $4"#,
            guild,
            channel,
            limit,
            offset,
            month.map(Date::to_sqlx) as Option<jiff_sqlx::Date>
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

/// 1-based position on the `Board::Users` pages of the same `period` and `month`.
#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
)]
pub async fn user_rank(
    pool: &PgPool,
    scope: Scope,
    period: Period,
    month: Option<Date>,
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
                        AND month = COALESCE($4::date, date_trunc('month', now() AT TIME ZONE 'UTC')::date)
                    GROUP BY user_id HAVING SUM(correct) > 0
                ) ranks WHERE user_id = $3"#,
                scope.guild_id,
                scope.channel_id,
                user_id,
                month.map(Date::to_sqlx) as Option<jiff_sqlx::Date>
            )
            .fetch_optional(pool)
            .await?
        },
    };
    Ok(rank)
}

pub(crate) fn line(
    board: Board,
    position: u64,
    row: &Row,
    named: &HashSet<UserId>,
) -> String {
    let place = match position {
        1 => "🥇".to_owned(),
        2 => "🥈".to_owned(),
        3 => "🥉".to_owned(),
        n => format!("#{n}"),
    };
    let subject = match board {
        Board::Users if named.contains(&UserId::new(as_u64(row.id))) => {
            format!("<@{}>", row.id)
        },
        Board::Users => HIDDEN.to_owned(),
        Board::Current | Board::High | Board::Total => format!("<#{}>", row.id),
    };
    let live = if board == Board::High && row.live { " (live)" } else { "" };
    format!("{place} {subject} — {}{live}", row.value)
}
