use sqlx::{PgExecutor, PgPool};
use zayden_app::config::{Area, Field, Shown, added, changes, edited, removed};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;

const AREA: Area = Area::new("Server rules");
const DEFAULT_TITLE: &str = "Server Rules";
const DEFAULT_COLOUR: i32 = 0x00ff_0000; // red

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reordered {
    NoRules,
    AlreadyThere,
    NoSuchRule,
    Moved { to: i32 },
}

pub(crate) struct RulesConfig {
    pub(crate) channel_id: Option<i64>,
    pub(crate) message_id: Option<i64>,
    pub(crate) title: String,
    pub(crate) description: Option<String>,
    pub(crate) colour: i32,
}

pub(crate) async fn fetch_config(
    executor: impl PgExecutor<'_>,
    guild: i64,
) -> sqlx::Result<Option<RulesConfig>> {
    sqlx::query_as!(
        RulesConfig,
        "SELECT channel_id, message_id, title, description, colour
         FROM guild_rules WHERE guild_id = $1",
        guild,
    )
    .fetch_optional(executor)
    .await
}

fn shown_config(config: Option<RulesConfig>) -> [Field; 4] {
    let (channel, title, description, colour) = config.map_or_else(
        || (None, DEFAULT_TITLE.to_owned(), None, DEFAULT_COLOUR),
        |c| (c.channel_id, c.title, c.description, c.colour),
    );
    [
        ("Channel", Shown::channel(channel)),
        ("Title", Shown::code(&title)),
        ("Description", Shown::hidden(description)),
        ("Colour", Shown::plain(format_args!("#{colour:06X}"))),
    ]
}

fn shown_rule(title: &str, body: &str) -> [Field; 2] {
    [("Title", Shown::code(title)), ("Text", Shown::hidden(Some(body)))]
}

fn named(position: i32, title: &str) -> String {
    format!("rule {position} {}", Shown::code(title))
}

pub async fn configure(
    pool: &PgPool,
    guild: i64,
    channel_id: i64,
    title: Option<&str>,
    description: Option<&str>,
    colour: Option<i32>,
    by: Editor,
) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild).await?;
    let old = fetch_config(&mut *tx, guild).await?;
    ensure_guild(&mut *tx, guild).await?;

    sqlx::query!(
        "INSERT INTO guild_rules (guild_id, channel_id, title, description, colour)
         VALUES ($1, $2, COALESCE($3, $6), $4, COALESCE($5::integer, $7::integer))
         ON CONFLICT (guild_id) DO UPDATE SET
             channel_id = $2,
             title = COALESCE($3, guild_rules.title),
             description = COALESCE($4, guild_rules.description),
             colour = COALESCE($5, guild_rules.colour)",
        guild,
        channel_id,
        title,
        description,
        colour,
        DEFAULT_TITLE,
        DEFAULT_COLOUR,
    )
    .execute(&mut *tx)
    .await?;

    let new = fetch_config(&mut *tx, guild).await?;
    let lines = changes(&shown_config(old), &shown_config(new));
    AREA.log(&mut tx, guild, by, &lines).await?;
    tx.commit().await
}

pub async fn add(
    pool: &PgPool,
    guild: i64,
    title: &str,
    body: &str,
    by: Editor,
) -> sqlx::Result<i32> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild).await?;
    ensure_guild(&mut *tx, guild).await?;

    sqlx::query!(
        "INSERT INTO guild_rules (guild_id) VALUES ($1) ON CONFLICT DO NOTHING",
        guild,
    )
    .execute(&mut *tx)
    .await?;

    let position = sqlx::query_scalar!(
        "INSERT INTO guild_rule (guild_id, position, title, body)
         VALUES (
             $1,
             (SELECT COALESCE(MAX(position), 0) + 1
              FROM guild_rule WHERE guild_id = $1),
             $2,
             $3
         )
         RETURNING position",
        guild,
        title,
        body,
    )
    .fetch_one(&mut *tx)
    .await?;

    AREA.log(&mut tx, guild, by, &[added(named(position, title))]).await?;
    tx.commit().await?;
    Ok(position)
}

pub async fn edit(
    pool: &PgPool,
    guild: i64,
    position: i32,
    title: Option<&str>,
    body: Option<&str>,
    by: Editor,
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild).await?;
    let old = sqlx::query!(
        "SELECT title, body FROM guild_rule WHERE guild_id = $1 AND position = $2",
        guild,
        position,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(old) = old else {
        return Ok(false);
    };

    sqlx::query!(
        "UPDATE guild_rule
         SET title = COALESCE($3, title), body = COALESCE($4, body)
         WHERE guild_id = $1 AND position = $2",
        guild,
        position,
        title,
        body,
    )
    .execute(&mut *tx)
    .await?;

    let new_title = title.unwrap_or(&old.title);
    let mut lines = changes(
        &shown_rule(&old.title, &old.body),
        &shown_rule(new_title, body.unwrap_or(&old.body)),
    );
    if !lines.is_empty() {
        lines.insert(0, edited(named(position, new_title)));
    }
    AREA.log(&mut tx, guild, by, &lines).await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn remove(
    pool: &PgPool,
    guild: i64,
    position: i32,
    by: Editor,
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild).await?;

    let titles = sqlx::query_scalar!(
        "DELETE FROM guild_rule WHERE guild_id = $1 AND position = $2
         RETURNING title",
        guild,
        position,
    )
    .fetch_all(&mut *tx)
    .await?;
    if titles.is_empty() {
        return Ok(false);
    }

    sqlx::query!(
        "UPDATE guild_rule SET position = position - 1
         WHERE guild_id = $1 AND position > $2",
        guild,
        position,
    )
    .execute(&mut *tx)
    .await?;

    let lines: Vec<_> =
        titles.iter().map(|title| removed(named(position, title))).collect();
    AREA.log(&mut tx, guild, by, &lines).await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn reorder(
    pool: &PgPool,
    guild: i64,
    from: i32,
    to: i32,
    by: Editor,
) -> sqlx::Result<Reordered> {
    let mut tx = pool.begin().await?;
    AREA.lock(&mut tx, guild).await?;

    let count = sqlx::query_scalar!(
        "SELECT COUNT(*) FROM guild_rule WHERE guild_id = $1",
        guild,
    )
    .fetch_one(&mut *tx)
    .await?
    .unwrap_or(0);

    let count = i32::try_from(count).unwrap_or(i32::MAX);
    if count == 0 {
        return Ok(Reordered::NoRules);
    }

    let to = to.clamp(1, count);
    if from == to {
        return Ok(Reordered::AlreadyThere);
    }

    let parked = sqlx::query_scalar!(
        "UPDATE guild_rule SET position = 0 WHERE guild_id = $1 AND position = $2
         RETURNING title",
        guild,
        from,
    )
    .fetch_all(&mut *tx)
    .await?;

    if parked.is_empty() {
        return Ok(Reordered::NoSuchRule);
    }

    if from < to {
        sqlx::query!(
            "UPDATE guild_rule SET position = position - 1
             WHERE guild_id = $1 AND position > $2 AND position <= $3",
            guild,
            from,
            to,
        )
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query!(
            "UPDATE guild_rule SET position = position + 1
             WHERE guild_id = $1 AND position >= $2 AND position < $3",
            guild,
            to,
            from,
        )
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query!(
        "UPDATE guild_rule SET position = $2 WHERE guild_id = $1 AND position = 0",
        guild,
        to,
    )
    .execute(&mut *tx)
    .await?;

    let lines: Vec<_> = parked
        .iter()
        .map(|title| {
            format!("**Moved:** rule {} from {from} to {to}", Shown::code(title))
        })
        .collect();
    AREA.log(&mut tx, guild, by, &lines).await?;
    tx.commit().await?;
    Ok(Reordered::Moved { to })
}
