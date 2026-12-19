use serenity::all::Message;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::Capabilities;

use crate::{Award, MessageXp, award_message};

pub async fn message_create(
    message: &Message,
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
) -> sqlx::Result<Option<Award>> {
    let Some(guild_id) = message.guild_id else {
        return Ok(None);
    };

    award_message(pool, caps, slot, guild_id, message.author.id, MessageXp::roll())
        .await
}
