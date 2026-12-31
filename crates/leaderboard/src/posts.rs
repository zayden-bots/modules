use std::hash::{DefaultHasher, Hash, Hasher};

use contracts::{
    BoardDef,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    Place,
    ScopeKind,
};
use serde::{Deserialize, Serialize};
use serenity::all::{
    Colour,
    CreateAllowedMentions,
    CreateEmbed,
    CreateEmbedFooter,
    CreateMessage,
    EditMessage,
    GenericChannelId,
    GuildId,
    Http,
    HttpError,
    MessageId,
    StatusCode,
    Timestamp,
};
use sqlx::{Connection, PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::config::{Shown, added, edited, removed};
use zayden_app::mod_log::Editor;
use zayden_core::{EmojiCache, as_i64, as_u64};

use crate::error::Result;
use crate::names::Names;
use crate::options::{cadence, stored_cadence};
use crate::podium::{Added, area, lock_guild};
use crate::privacy::Audience;
use crate::render::{self, LiveText};
use crate::tasks;

pub const MAX_LIVE: i64 = 3;

/// Pages of a board that a live post shows.
const PAGES: u32 = 2;
const RESULTS: &str = "results";
const LIVE: &str = "live";

/// A board that stays in a channel and follows the scores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePost {
    pub id: i64,
    pub board: String,
    pub place: Place,
    pub period: BoardPeriod,
    pub channel_id: i64,
    pub message_id: Option<i64>,
    pub content_hash: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct NewLive {
    pub board: &'static BoardDef,
    pub scope: ScopeKind,
    /// The channel to rank, for `ScopeKind::Channel` only.
    pub scope_channel_id: Option<i64>,
    pub period: BoardPeriod,
    pub channel_id: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct Payout<'a> {
    pub key: &'a str,
    pub period: BoardPeriod,
    pub name: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultsPost {
    pub id: i64,
    /// The `PeriodClose::key`.
    pub payout: String,
    pub channel_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRef {
    pub guild: i64,
    pub channel: i64,
    pub message: i64,
}

fn place(scope: &str, guild: GuildId, channel: Option<i64>) -> Place {
    match (scope, channel) {
        ("global", _) => Place::Global,
        (_, Some(channel)) => {
            let channel = GenericChannelId::new(as_u64(channel));
            Place::Channel { guild, channel }
        },
        (_, None) => Place::Server(guild),
    }
}

fn live_text(
    board: &str,
    period: &str,
    channel: i64,
    scope: &str,
    ranked_in: Option<i64>,
) -> String {
    let scope = match (scope, ranked_in) {
        ("global", _) => ", global".to_owned(),
        (_, Some(ranked)) => format!(", ranked in {}", Shown::channel(Some(ranked))),
        (_, None) => String::new(),
    };
    let channel = Shown::channel(Some(channel));
    format!("live board {board} ({period}) in {channel}{scope}")
}

pub async fn live(
    pool: &PgPool,
    guild: i64,
    slot: Slot,
) -> sqlx::Result<Vec<LivePost>> {
    let rows = sqlx::query!(
        "SELECT id, board, scope, scope_channel_id, period, channel_id, message_id,
                content_hash
         FROM board_posts
         WHERE guild_id = $1 AND slot = $2 AND kind = $3
         ORDER BY id",
        guild,
        slot.as_str(),
        LIVE
    )
    .fetch_all(pool)
    .await?;
    let guild = GuildId::new(as_u64(guild));
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            Some(LivePost {
                id: row.id,
                board: row.board,
                place: place(&row.scope, guild, row.scope_channel_id),
                period: BoardPeriod::parse(&row.period)?,
                channel_id: row.channel_id,
                message_id: row.message_id,
                content_hash: row.content_hash,
            })
        })
        .collect())
}

pub async fn results(
    pool: &PgPool,
    guild: i64,
    slot: Slot,
) -> sqlx::Result<Vec<ResultsPost>> {
    sqlx::query_as!(
        ResultsPost,
        "SELECT id, board AS payout, channel_id FROM board_posts
         WHERE guild_id = $1 AND slot = $2 AND kind = $3
         ORDER BY board, period",
        guild,
        slot.as_str(),
        RESULTS
    )
    .fetch_all(pool)
    .await
}

/// `(guild, channel)` of everyone who hears about the payout.
pub(crate) async fn audience(
    pool: &PgPool,
    slot: Slot,
    payout: &str,
) -> sqlx::Result<Vec<(i64, i64)>> {
    let rows = sqlx::query!(
        "SELECT guild_id, channel_id FROM board_posts
         WHERE slot = $1 AND kind = $2 AND board = $3
         ORDER BY guild_id",
        slot.as_str(),
        RESULTS,
        payout
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.guild_id, row.channel_id)).collect())
}

/// Saves a live board and queues its first post. The caller has checked the
/// channels.
pub async fn add_live(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    post: &NewLive,
    by: Editor,
) -> sqlx::Result<Added> {
    let served = post.board.scopes.contains(&post.scope)
        && post.board.periods.contains(&post.period)
        && (post.scope == ScopeKind::Channel) == post.scope_channel_id.is_some();
    if !served {
        return Ok(Added::Invalid);
    }
    let area = area(slot);
    let mut tx = conn.begin().await?;
    area.lock(&mut tx, guild).await?;
    lock_guild(&mut tx, guild).await?;

    let saved = sqlx::query!(
        r#"SELECT count(*) AS "count!",
                  COALESCE(bool_or(board = $4 AND scope = $5
                      AND scope_channel_id IS NOT DISTINCT FROM $6
                      AND period = $7), FALSE) AS "exists!"
           FROM board_posts WHERE guild_id = $1 AND slot = $2 AND kind = $3"#,
        guild,
        slot.as_str(),
        LIVE,
        post.board.key,
        post.scope.as_str(),
        post.scope_channel_id,
        post.period.as_str()
    )
    .fetch_one(&mut *tx)
    .await?;
    if saved.exists {
        return Ok(Added::Exists);
    }
    if saved.count >= MAX_LIVE {
        return Ok(Added::Full);
    }

    let id = sqlx::query_scalar!(
        "INSERT INTO board_posts
             (guild_id, slot, kind, board, scope, scope_channel_id, period, channel_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id",
        guild,
        slot.as_str(),
        LIVE,
        post.board.key,
        post.scope.as_str(),
        post.scope_channel_id,
        post.period.as_str(),
        post.channel_id
    )
    .fetch_one(&mut *tx)
    .await?;
    tasks::queue_guild(&mut tx, guild, slot).await?;
    let line = added(live_text(
        post.board.label,
        cadence(post.period),
        post.channel_id,
        post.scope.as_str(),
        post.scope_channel_id,
    ));
    area.log(&mut tx, guild, by, &[line]).await?;
    tx.commit().await?;
    Ok(Added::Saved(id))
}

pub async fn set_results(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    payout: Payout<'_>,
    channel: i64,
    by: Editor,
) -> sqlx::Result<()> {
    let area = area(slot);
    let mut tx = conn.begin().await?;
    area.lock(&mut tx, guild).await?;
    lock_guild(&mut tx, guild).await?;
    let changed = sqlx::query!(
        "INSERT INTO board_posts (guild_id, slot, kind, board, scope, period, channel_id)
         VALUES ($1, $2, $3, $4, 'global', $5, $6)
         ON CONFLICT (guild_id, slot, kind, board, scope, scope_channel_id, period)
         DO UPDATE SET channel_id = EXCLUDED.channel_id
         WHERE board_posts.channel_id <> EXCLUDED.channel_id",
        guild,
        slot.as_str(),
        RESULTS,
        payout.key,
        payout.period.as_str(),
        channel
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed > 0 {
        let channel = Shown::channel(Some(channel));
        let line =
            edited(format_args!("results of {} go to {channel}", payout.name));
        area.log(&mut tx, guild, by, &[line]).await?;
    }
    tx.commit().await
}

pub async fn remove(
    conn: &mut PgConnection,
    guild: i64,
    slot: Slot,
    id: i64,
    names: &[(&str, &str)],
    by: Editor,
) -> sqlx::Result<bool> {
    let area = area(slot);
    let mut tx = conn.begin().await?;
    area.lock(&mut tx, guild).await?;
    let post = sqlx::query!(
        "DELETE FROM board_posts WHERE id = $1 AND guild_id = $2 AND slot = $3
         RETURNING kind, board, scope, scope_channel_id, period, channel_id,
             message_id",
        id,
        guild,
        slot.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(post) = post else {
        return Ok(false);
    };
    if let Some(message) = post.message_id {
        let message = MessageRef { guild, channel: post.channel_id, message };
        tasks::queue_removal(&mut tx, slot, message).await?;
    }
    let name = names.iter().find(|(key, _)| *key == post.board).map_or_else(
        || Shown::code(&post.board).to_string(),
        |(_, name)| (*name).to_owned(),
    );
    let line = if post.kind == RESULTS {
        let channel = Shown::channel(Some(post.channel_id));
        removed(format_args!("results of {name} in {channel}"))
    } else {
        removed(live_text(
            &name,
            stored_cadence(&post.period),
            post.channel_id,
            &post.scope,
            post.scope_channel_id,
        ))
    };
    area.log(&mut tx, guild, by, &[line]).await?;
    tx.commit().await?;
    Ok(true)
}

fn status(error: &serenity::Error) -> Option<StatusCode> {
    if let serenity::Error::Http(HttpError::UnsuccessfulRequest(response)) = error {
        Some(response.status_code)
    } else {
        None
    }
}

pub(crate) fn is_out_of_reach(error: &serenity::Error) -> bool {
    matches!(status(error), Some(StatusCode::NOT_FOUND | StatusCode::FORBIDDEN))
}

pub async fn take_down(http: &Http, message: MessageRef) -> serenity::Result<()> {
    let result = GenericChannelId::new(as_u64(message.channel))
        .delete_message(http, MessageId::new(as_u64(message.message)))
        .await;
    match result {
        Err(error) if is_out_of_reach(&error) => Ok(()),
        other => other,
    }
}

fn hash(text: &LiveText) -> i64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish().cast_signed()
}

fn embed(text: &LiveText) -> CreateEmbed<'_> {
    CreateEmbed::new()
        .title(text.title.as_str())
        .description(text.description.as_str())
        .footer(CreateEmbedFooter::new("Checked every 10 minutes · Last change"))
        .timestamp(Timestamp::now())
        .colour(Colour::TEAL)
}

async fn publish(
    http: &Http,
    post: &LivePost,
    text: &LiveText,
) -> serenity::Result<MessageId> {
    let channel = GenericChannelId::new(as_u64(post.channel_id));
    if let Some(message) = post.message_id {
        let edit = EditMessage::new()
            .embed(embed(text))
            .allowed_mentions(CreateAllowedMentions::new());
        let id = MessageId::new(as_u64(message));
        match channel.edit_message(http, id, edit).await {
            Ok(_) => return Ok(id),
            Err(error) if status(&error) == Some(StatusCode::NOT_FOUND) => {},
            Err(error) => return Err(error),
        }
    }
    let message = CreateMessage::new()
        .embed(embed(text))
        .allowed_mentions(CreateAllowedMentions::new());
    Ok(channel.send_message(http, message).await?.id)
}

pub struct Publisher<'a> {
    pub http: &'a Http,
    pub pool: &'a PgPool,
    pub names: &'a Names,
    pub emojis: &'a EmojiCache,
    pub slot: Slot,
}

impl Publisher<'_> {
    pub async fn refresh(
        &self,
        post: &LivePost,
        provider: &dyn BoardProvider,
        board: &'static BoardDef,
    ) -> Result<()> {
        let mut query = BoardQuery {
            slot: self.slot,
            board,
            place: post.place,
            period: post.period,
            start: None,
            page: 1,
        };
        let mut entries = Vec::new();
        for page in 1..=PAGES {
            query.page = page;
            let page = provider.page(self.pool, &query).await?;
            entries.extend(page.entries);
            if !page.has_next {
                break;
            }
        }

        let labels = self
            .names
            .resolve(self.http, self.pool, Audience::Everyone, post.place, &entries)
            .await;
        let text = render::live(&query, &entries, &labels, self.emojis);
        let hash = hash(&text);
        if post.message_id.is_some() && post.content_hash == Some(hash) {
            return Ok(());
        }

        let message = publish(self.http, post, &text).await?;
        let kept = sqlx::query!(
            "UPDATE board_posts
             SET message_id = $2, content_hash = $3, refreshed_at = now()
             WHERE id = $1 AND message_id IS NOT DISTINCT FROM $4",
            post.id,
            as_i64(message.get()),
            hash,
            post.message_id
        )
        .execute(self.pool)
        .await?
        .rows_affected();
        // Removed meanwhile, or posted by a bot process that is being replaced.
        if kept == 0 {
            let message = MessageRef {
                guild: post.place.guild().map_or(0, |guild| as_i64(guild.get())),
                channel: post.channel_id,
                message: as_i64(message.get()),
            };
            take_down(self.http, message).await?;
        }
        Ok(())
    }
}
