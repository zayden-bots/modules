use std::sync::Arc;

use serenity::all::{
    CommandInteraction,
    CreateInteractionResponseFollowup,
    EditInteractionResponse,
    GuildId,
    Http,
};
use zayden_app::state::AppState;
use zayden_core::{Identity, StaffLevel, as_i64, is_staff};

use crate::activity::reward_helper;
use crate::archive::notice;
use crate::idle::{ThreadActivity, may_act};
use crate::log::{self, TicketRef};
use crate::{
    Result,
    Ticket,
    TicketError,
    TicketGuildRow,
    TicketStores,
    donation,
    solve,
    support_thread,
};

impl Ticket {
    pub(super) async fn solved(
        http: &Arc<Http>,
        interaction: &CommandInteraction,
        stores: TicketStores<'_>,
        app: &Arc<AppState>,
        me: Identity,
        guild_id: GuildId,
    ) -> Result<()> {
        let pool = &app.db;

        interaction.defer(http).await?;

        let row = TicketGuildRow::get(stores, pool, guild_id)
            .await?
            .ok_or(TicketError::NotInSupportChannel)?;
        let support_channel_id =
            row.channel_id().ok_or(TicketError::NotInSupportChannel)?;

        let thread = support_thread(&interaction.channel, support_channel_id)?;

        let op = ThreadActivity::op_id(pool, thread.id).await?;

        let (roles, manage) = interaction.member().map_or_else(
            || (Vec::new(), false),
            |member| {
                (
                    member.roles.to_vec(),
                    is_staff(member.permissions, StaffLevel::Moderator),
                )
            },
        );

        if !may_act(interaction.user().id, op, &roles, row.role_ids(), manage) {
            return Err(TicketError::NotTicketParticipant);
        }

        let deadline = solve::mark_solved(
            http,
            app,
            stores,
            guild_id,
            &row,
            support_channel_id,
            thread.id,
        )
        .await?;

        let replied = interaction
            .edit_response(
                http,
                EditInteractionResponse::new()
                    .content(notice::solved_notice(deadline)),
            )
            .await;
        let entry = TicketRef {
            guild: guild_id,
            thread: thread.id,
            name: thread.base.name.as_deref(),
            opener: op.filter(|id| *id != me.user_id),
        }
        .entry("Ticket solved")
        .member("By", as_i64(interaction.user().id.get()));
        let key = format!("solved:{}", interaction.id);
        log::write(pool, me, guild_id, &key, &entry).await;
        reward_helper(pool, me, guild_id, thread.id).await;
        replied?;

        if let Some(message) =
            donation::message(http, pool, thread.id, guild_id, row.role_ids())
                .await?
        {
            interaction
                .create_followup(
                    http,
                    CreateInteractionResponseFollowup::new().content(message),
                )
                .await?;
        }

        Ok(())
    }
}
