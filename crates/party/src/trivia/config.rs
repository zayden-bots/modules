use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::config::{Area, Field, Shown, changes};
use zayden_app::mod_log::Editor;
use zayden_app::parents::ensure_guild;

use super::{reveal_label, validate_reveal_secs};
use crate::error::{PartyError, Result};
use crate::settings::{self, TriviaSettings};

const fn area(slot: Slot) -> Area {
    Area::new("Trivia").slot(slot)
}

fn shown(settings: &TriviaSettings) -> Vec<Field> {
    vec![
        ("Default reveal time", Shown::plain(reveal_label(settings.reveal_secs))),
        ("Staff review channel", Shown::channel(settings.review_channel_id)),
        ("Post auto-correct answers", Shown::switch(settings.review_correct)),
    ]
}

fn require_positive(field: &'static str, id: Option<i64>) -> Result<()> {
    id.filter(|id| *id <= 0).map_or(Ok(()), |id| {
        Err(PartyError::UnknownValue { field, value: id.to_string() })
    })
}

pub async fn save(
    pool: &PgPool,
    guild_id: i64,
    slot: Slot,
    settings: &TriviaSettings,
    by: Editor,
) -> Result<()> {
    validate_reveal_secs(settings.reveal_secs)?;
    require_positive("channel", settings.review_channel_id)?;

    let area = area(slot);
    let mut tx = pool.begin().await?;
    area.lock(&mut tx, guild_id).await?;
    let old = settings::get(&mut *tx, guild_id, slot).await?.trivia;
    ensure_guild(&mut *tx, guild_id).await?;

    sqlx::query!(
        "INSERT INTO party_settings
            (guild_id, slot, trivia_reveal_secs, trivia_review_channel_id,
            trivia_review_correct)
        VALUES ($1, $2, $3, $4, $5)
        ON CONFLICT (guild_id, slot) DO UPDATE SET
            trivia_reveal_secs = EXCLUDED.trivia_reveal_secs,
            trivia_review_channel_id = EXCLUDED.trivia_review_channel_id,
            trivia_review_correct = EXCLUDED.trivia_review_correct",
        guild_id,
        slot.as_str(),
        settings.reveal_secs,
        settings.review_channel_id,
        settings.review_correct
    )
    .execute(&mut *tx)
    .await?;

    area.log(&mut tx, guild_id, by, &changes(&shown(&old), &shown(settings)))
        .await?;
    tx.commit().await?;
    Ok(())
}
