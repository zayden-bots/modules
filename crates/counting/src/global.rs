use std::sync::Arc;

use serenity::all::{
    Colour,
    CreateComponent,
    CreateEmbed,
    CreateEmbedFooter,
    GuildId,
    Http,
    UserId,
};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::paginate::{Nav, PAGE_SIZE, Window, nav_row};

use crate::custom_id::{CountingId, LbNav};
use crate::error::Result;
use crate::leaderboard::{Board, MAX_PAGE, Period};
use crate::state::CountingState;

const NAME_CHARS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalStatus {
    Ranked,
    Solo,
    NoFail,
    SoloNoFail,
    Unlisted,
}

impl GlobalStatus {
    #[must_use]
    pub const fn of(run_solo: bool, run_no_fail: bool, listed: bool) -> Self {
        match (run_solo, run_no_fail, listed) {
            (true, true, _) => Self::SoloNoFail,
            (true, false, _) => Self::Solo,
            (false, true, _) => Self::NoFail,
            (false, false, false) => Self::Unlisted,
            (false, false, true) => Self::Ranked,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ranked => "Ranked on global boards",
            Self::Solo => "Not ranked: solo run (consecutive is 0)",
            Self::NoFail => "Not ranked: no-fail run (checkpoints or a set count)",
            Self::SoloNoFail => "Not ranked: solo and no-fail run",
            Self::Unlisted => "Hidden from global channel boards",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalRow {
    pub id: i64,
    pub guild_id: i64,
    pub value: i64,
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalPage {
    pub rows: Vec<GlobalRow>,
    pub has_next: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameKey {
    Guild(i64),
    User(i64),
}

pub async fn global_page(
    pool: &PgPool,
    slot: Slot,
    board: Board,
    period: Period,
    page: u32,
) -> Result<GlobalPage> {
    let page = page.clamp(1, MAX_PAGE);
    let window = Window::new(page, PAGE_SIZE);
    let offset = window.offset();
    let limit = window.fetch_limit();
    let month = period == Period::Month;
    let slot = slot.as_str();

    let rows: Vec<GlobalRow> = match (board, period) {
        (Board::Users, Period::All) => sqlx::query!(
            r#"SELECT s.user_id AS "id!", 0::bigint AS "guild_id!", SUM(s.ranked)::bigint AS "value!"
            FROM counting_user_stats s
            JOIN counting_channels c ON c.channel_id = s.channel_id
            WHERE c.slot = $3
            GROUP BY s.user_id HAVING SUM(s.ranked) > 0
            ORDER BY 3 DESC, 1 LIMIT $1 OFFSET $2"#,
            limit,
            offset,
            slot
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| GlobalRow {
            id: row.id,
            guild_id: row.guild_id,
            value: row.value,
            live: false,
        })
        .collect(),
        (Board::Users, Period::Month) => sqlx::query!(
            r#"SELECT s.user_id AS "id!", 0::bigint AS "guild_id!", SUM(s.ranked)::bigint AS "value!"
            FROM counting_monthly s
            JOIN counting_channels c ON c.channel_id = s.channel_id
            WHERE c.slot = $3
                AND s.month = date_trunc('month', now() AT TIME ZONE 'UTC')::date AND s.ranked > 0
            GROUP BY s.user_id HAVING SUM(s.ranked) > 0
            ORDER BY 3 DESC, 1 LIMIT $1 OFFSET $2"#,
            limit,
            offset,
            slot
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| GlobalRow {
            id: row.id,
            guild_id: row.guild_id,
            value: row.value,
            live: false,
        })
        .collect(),
        (Board::Current, Period::All | Period::Month) => sqlx::query!(
            r#"SELECT channel_id AS "id!", guild_id AS "guild_id!", idx AS "value!"
            FROM counting_channels
            WHERE slot = $3 AND enabled AND global_listed AND NOT run_solo AND NOT run_no_fail AND idx > 0
            ORDER BY 3 DESC, 1 LIMIT $1 OFFSET $2"#,
            limit,
            offset,
            slot
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| GlobalRow {
            id: row.id,
            guild_id: row.guild_id,
            value: row.value,
            live: false,
        })
        .collect(),
        (Board::High, Period::All | Period::Month) => sqlx::query!(
            r#"SELECT c.channel_id AS "id!", c.guild_id AS "guild_id!", b.value AS "value!", b.live AS "live!"
            FROM counting_channels c
            CROSS JOIN LATERAL (
                SELECT r.reached AS value, FALSE AS live FROM counting_runs r
                WHERE r.channel_id = c.channel_id AND NOT r.solo AND NOT r.no_fail AND r.reached > 0
                    AND (NOT $1::bool OR r.ended_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC')
                UNION ALL
                SELECT c.idx, TRUE
                WHERE c.enabled AND NOT c.run_solo AND NOT c.run_no_fail AND c.idx > 0
                    AND (NOT $1::bool OR c.run_started_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC')
                ORDER BY 1 DESC, 2 DESC LIMIT 1
            ) b
            WHERE c.slot = $4 AND c.global_listed
            ORDER BY 3 DESC, 1 LIMIT $2 OFFSET $3"#,
            month,
            limit,
            offset,
            slot
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| GlobalRow {
            id: row.id,
            guild_id: row.guild_id,
            value: row.value,
            live: row.live,
        })
        .collect(),
        (Board::Total, Period::All) => sqlx::query!(
            r#"SELECT s.channel_id AS "id!", c.guild_id AS "guild_id!", SUM(s.ranked)::bigint AS "value!"
            FROM counting_user_stats s
            JOIN counting_channels c ON c.channel_id = s.channel_id
            WHERE c.slot = $3 AND c.global_listed
            GROUP BY s.channel_id, c.guild_id HAVING SUM(s.ranked) > 0
            ORDER BY 3 DESC, 1 LIMIT $1 OFFSET $2"#,
            limit,
            offset,
            slot
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| GlobalRow {
            id: row.id,
            guild_id: row.guild_id,
            value: row.value,
            live: false,
        })
        .collect(),
        (Board::Total, Period::Month) => sqlx::query!(
            r#"SELECT s.channel_id AS "id!", c.guild_id AS "guild_id!", SUM(s.ranked)::bigint AS "value!"
            FROM counting_monthly s
            JOIN counting_channels c ON c.channel_id = s.channel_id
            WHERE c.slot = $3 AND c.global_listed
                AND s.month = date_trunc('month', now() AT TIME ZONE 'UTC')::date
            GROUP BY s.channel_id, c.guild_id HAVING SUM(s.ranked) > 0
            ORDER BY 3 DESC, 1 LIMIT $1 OFFSET $2"#,
            limit,
            offset,
            slot
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|row| GlobalRow {
            id: row.id,
            guild_id: row.guild_id,
            value: row.value,
            live: false,
        })
        .collect(),
    };

    let (rows, has_next) = window.split(rows);
    Ok(GlobalPage { rows, has_next })
}

/// 1-based position on the `Board::Users` pages; never cached, unlike the pages.
pub async fn user_rank(
    pool: &PgPool,
    slot: Slot,
    period: Period,
    user_id: i64,
) -> Result<Option<i64>> {
    let slot = slot.as_str();
    let rank = match period {
        Period::All => {
            sqlx::query_scalar!(
                r#"SELECT position AS "position!" FROM (
                    SELECT s.user_id, ROW_NUMBER() OVER (ORDER BY SUM(s.ranked) DESC, s.user_id) AS position
                    FROM counting_user_stats s
                    JOIN counting_channels c ON c.channel_id = s.channel_id
                    WHERE c.slot = $1
                    GROUP BY s.user_id HAVING SUM(s.ranked) > 0
                ) ranks WHERE user_id = $2"#,
                slot,
                user_id
            )
            .fetch_optional(pool)
            .await?
        },
        Period::Month => {
            sqlx::query_scalar!(
                r#"SELECT position AS "position!" FROM (
                    SELECT s.user_id, ROW_NUMBER() OVER (ORDER BY SUM(s.ranked) DESC, s.user_id) AS position
                    FROM counting_monthly s
                    JOIN counting_channels c ON c.channel_id = s.channel_id
                    WHERE c.slot = $1
                        AND s.month = date_trunc('month', now() AT TIME ZONE 'UTC')::date AND s.ranked > 0
                    GROUP BY s.user_id HAVING SUM(s.ranked) > 0
                ) ranks WHERE user_id = $2"#,
                slot,
                user_id
            )
            .fetch_optional(pool)
            .await?
        },
    };
    Ok(rank)
}

pub async fn listed_subset(
    pool: &PgPool,
    slot: Slot,
    ids: &[i64],
) -> Result<Vec<i64>> {
    let listed = sqlx::query_scalar!(
        "SELECT channel_id FROM counting_channels
        WHERE channel_id = ANY($1) AND slot = $2 AND global_listed",
        ids,
        slot.as_str()
    )
    .fetch_all(pool)
    .await?;
    Ok(listed)
}

#[must_use]
pub fn display_safe(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return "Unknown".to_owned();
    }
    let mut chars = trimmed.chars();
    let mut text: String = chars.by_ref().take(NAME_CHARS).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | '*' | '_' | '~' | '`' | '|' | '>' | '<' | '#' | '[' | ']'
            | '(' | ')' | '-' => {
                out.push('\\');
                out.push(c);
            },
            '@' => out.push_str("@\u{200B}"),
            c => out.push(c),
        }
    }
    out
}

async fn fetch_name(http: &Http, key: NameKey) -> Option<String> {
    match key {
        NameKey::Guild(id) => {
            let id = u64::try_from(id).ok().filter(|id| *id != 0)?;
            match http.get_guild(GuildId::new(id)).await {
                Ok(guild) => Some(guild.name.to_string()),
                Err(error) => {
                    tracing::debug!(?error, id, "global board guild lookup failed");
                    None
                },
            }
        },
        NameKey::User(id) => {
            let id = u64::try_from(id).ok().filter(|id| *id != 0)?;
            match http.get_user(UserId::new(id)).await {
                Ok(user) => Some(
                    user.global_name
                        .as_ref()
                        .map_or_else(|| user.name.to_string(), ToString::to_string),
                ),
                Err(error) => {
                    tracing::debug!(?error, id, "global board user lookup failed");
                    None
                },
            }
        },
    }
}

pub(crate) async fn label(
    state: &CountingState,
    http: &Http,
    key: NameKey,
) -> Arc<str> {
    if let Some(name) = state.names.get(&key).await {
        return name;
    }
    let name = fetch_name(http, key).await.map_or_else(
        || match key {
            NameKey::Guild(_) => "Unknown server".to_owned(),
            NameKey::User(_) => "Unknown user".to_owned(),
        },
        |raw| display_safe(&raw),
    );
    let name: Arc<str> = Arc::from(name);
    state.names.insert(key, Arc::clone(&name)).await;
    name
}

pub fn render_global(
    board: Board,
    period: Period,
    page_no: u32,
    lines: &[(String, i64, bool)],
    has_next: bool,
) -> (CreateEmbed<'static>, Vec<CreateComponent<'static>>) {
    let suffix = match period {
        Period::All => "",
        Period::Month => " · This month",
    };
    let first = u64::from(page_no.saturating_sub(1)) * u64::from(PAGE_SIZE);
    let body = lines
        .iter()
        .zip(first + 1..)
        .map(|((label, value, live), position)| {
            let place = match position {
                1 => "🥇".to_owned(),
                2 => "🥈".to_owned(),
                3 => "🥉".to_owned(),
                n => format!("#{n}"),
            };
            let live = if board == Board::High && *live { " (live)" } else { "" };
            format!("{place} {label} — {value}{live}")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let description =
        if body.is_empty() { "No ranked counts yet.".to_owned() } else { body };

    let embed = CreateEmbed::new()
        .title(format!("🌍 {} · Global{suffix}", board.label()))
        .description(description)
        .footer(CreateEmbedFooter::new(format!(
            "Page {page_no} · Solo and no-fail runs are not ranked"
        )))
        .colour(Colour::TEAL);

    let id = |page, nav| CountingId::GlobalLeaderboard { board, period, page, nav };
    let prev = id(page_no.saturating_sub(1).max(1), LbNav::Prev);
    let next = id(page_no.saturating_add(1).min(MAX_PAGE), LbNav::Next);
    let nav = Nav {
        prev: prev.to_string(),
        me: None,
        next: next.to_string(),
        page: page_no,
        has_next,
    };
    (embed, vec![CreateComponent::ActionRow(nav_row(nav))])
}

async fn cached_page(
    state: &CountingState,
    pool: &PgPool,
    slot: Slot,
    board: Board,
    period: Period,
    page: u32,
) -> Result<Arc<GlobalPage>> {
    let page = page.clamp(1, MAX_PAGE);
    let key = (slot, board, period, page);
    if let Some(hit) = state.global_pages.get(&key).await {
        return Ok(hit);
    }
    let fresh = Arc::new(global_page(pool, slot, board, period, page).await?);
    // Page numbers past the end are arbitrary, so they must not fill the cache.
    if page == 1 || !fresh.rows.is_empty() {
        state.global_pages.insert(key, Arc::clone(&fresh)).await;
    }
    Ok(fresh)
}

/// The cached page without channels delisted or removed since it was cached.
pub(crate) async fn listed_page(
    state: &CountingState,
    pool: &PgPool,
    slot: Slot,
    board: Board,
    period: Period,
    page: u32,
) -> Result<GlobalPage> {
    let cached = cached_page(state, pool, slot, board, period, page).await?;
    let mut page = GlobalPage::clone(&cached);
    if board != Board::Users {
        let ids: Vec<i64> = page.rows.iter().map(|row| row.id).collect();
        let listed = listed_subset(pool, slot, &ids).await?;
        page.rows.retain(|row| listed.contains(&row.id));
    }
    Ok(page)
}

pub(crate) async fn view(
    state: &CountingState,
    http: &Http,
    pool: &PgPool,
    slot: Slot,
    board: Board,
    period: Period,
    page: u32,
) -> Result<(CreateEmbed<'static>, Vec<CreateComponent<'static>>)> {
    let page = page.clamp(1, MAX_PAGE);
    let data = listed_page(state, pool, slot, board, period, page).await?;
    let mut lines = Vec::with_capacity(data.rows.len());
    for row in &data.rows {
        let key = if board == Board::Users {
            NameKey::User(row.id)
        } else {
            NameKey::Guild(row.guild_id)
        };
        let name = label(state, http, key).await;
        lines.push((name.to_string(), row.value, row.live));
    }
    Ok(render_global(board, period, page, &lines, data.has_next))
}
