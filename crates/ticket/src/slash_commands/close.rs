use std::collections::HashMap;

use serenity::all::{
    CommandInteraction,
    EditInteractionResponse,
    GuildId,
    Http,
    ResolvedValue,
};
use sqlx::PgPool;
use tracing::warn;
use zayden_core::{Identity, as_i64};

use crate::idle::ThreadActivity;
use crate::log::{self, TicketRef};
use crate::{
    Result,
    Ticket,
    TicketError,
    TicketGuildRow,
    TicketStores,
    state,
    support_thread,
};

impl Ticket {
    pub(super) async fn close(
        http: &Http,
        interaction: &CommandInteraction,
        stores: TicketStores<'_>,
        pool: &PgPool,
        mut options: HashMap<&str, ResolvedValue<'_>>,
        me: Identity,
        guild_id: GuildId,
    ) -> Result<()> {
        let message = match options.remove("message") {
            Some(ResolvedValue::String(message)) => message,
            _ => "",
        };

        if message.is_empty() {
            interaction.defer_ephemeral(http).await?;
        } else {
            interaction.defer(http).await?;
        }

        let row = TicketGuildRow::get(stores, pool, guild_id)
            .await?
            .ok_or(TicketError::NotInSupportChannel)?;
        let support_channel_id =
            row.channel_id().ok_or(TicketError::NotInSupportChannel)?;

        let thread = support_thread(&interaction.channel, support_channel_id)?;

        ThreadActivity::pause(pool, thread.id).await?;

        state::mark(
            http,
            guild_id,
            support_channel_id,
            thread.id,
            row.closed_tag_id(),
            state::CLOSED,
        )
        .await?;

        let opener =
            ThreadActivity::op_id(pool, thread.id).await.unwrap_or_else(|error| {
                warn!(?error, thread = %thread.id, "ticket opener not read");
                None
            });
        let entry = TicketRef {
            guild: guild_id,
            thread: thread.id,
            name: thread.base.name.as_deref(),
            opener: opener.filter(|id| *id != me.user_id),
        }
        .entry("Ticket closed")
        .member("By", as_i64(interaction.user().id.get()));
        let key = format!("closed:{}", interaction.id);
        log::write(pool, me, guild_id, &key, &entry).await;

        interaction
            .edit_response(
                http,
                EditInteractionResponse::new()
                    .content(format!("Ticket marked as closed\n\n{message}")),
            )
            .await?;

        Ok(())
    }
}
