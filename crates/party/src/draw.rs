use sqlx::PgPool;

use crate::deck;
use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::prompt::Prompt;
use crate::recent::RecentKey;
use crate::state::PartyState;

pub async fn ensure_enabled(
    state: &PartyState,
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    kind: PromptKind,
) -> Result<()> {
    let settings = state.settings.get(pool, guild_id, application_id).await?;
    if settings.is_enabled(kind) {
        Ok(())
    } else {
        Err(PartyError::KindDisabled(kind))
    }
}

pub async fn draw(
    state: &PartyState,
    pool: &PgPool,
    guild_id: i64,
    application_id: i64,
    kind: PromptKind,
) -> Result<Prompt> {
    ensure_enabled(state, pool, guild_id, application_id, kind).await?;

    let key = RecentKey { guild_id: Some(guild_id), application_id, kind };
    let prompt = deck::draw(
        pool,
        Some(guild_id),
        state.rating,
        kind,
        &state.recent.exclusions(key),
    )
    .await?
    .ok_or(PartyError::EmptyDeck(kind))?;

    state.recent.record(key, prompt.id);
    Ok(prompt)
}
