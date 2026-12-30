use std::sync::Arc;

use async_trait::async_trait;
use contracts::umbrella::ADMIN;
use moderation::{InfractionKind, NewInfraction};
use serenity::all::{CreateCommandOption, Message, Permissions, UserId};
use zayden_app::applications::Slot;
use zayden_app::mod_log::Source;
use zayden_app::state::AppState;
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    EventCtx,
    EventKind,
    HandlerError,
    InvocationCtx,
    Module,
    OverlapError,
    RegistryBuilder,
    Screen,
    Umbrella,
    as_i64,
};

use crate::{BAN_REASON, Honeypot, HoneypotHit, HoneypotOutcome, message_create};

const HONEYPOT_MODERATOR: &str = "Zayden (Honeypot)";

pub struct HoneypotModule;

impl HoneypotModule {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for HoneypotModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for HoneypotModule {
    fn id(&self) -> &'static str {
        "honeypot"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_fragment(HoneypotCmd)?;
        Ok(())
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::Message]
    }

    async fn screen_message(
        &self,
        cx: &EventCtx<'_>,
        msg: &Message,
    ) -> Result<Screen, HandlerError> {
        let Some(guild_id) = msg.guild_id else {
            return Ok(Screen::Pass);
        };

        let settings = cx.app.settings.honeypot.get(as_i64(guild_id.get())).await?;

        if let Some(hit) = message_create(cx.ctx, msg, &settings, &cx.app.db).await?
        {
            record_hit(&cx.app, cx.me.slot, cx.me.user_id, &hit).await?;
            return Ok(Screen::Consumed);
        }

        Ok(Screen::Pass)
    }
}

struct HoneypotCmd;

#[async_trait]
impl CommandFragment for HoneypotCmd {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn module(&self) -> Option<&'static str> {
        Some("honeypot")
    }

    fn metadata(&self) -> CommandMetadata {
        CommandMetadata {
            required_perms: Permissions::MANAGE_GUILD,
            ..CommandMetadata::default()
        }
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        Honeypot::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        Honeypot::run(cx).await?;
        Ok(())
    }
}

async fn record_hit(
    app: &Arc<AppState>,
    slot: Slot,
    moderator_id: UserId,
    hit: &HoneypotHit,
) -> sqlx::Result<()> {
    let kind = match hit.outcome {
        HoneypotOutcome::SoftBanned => InfractionKind::SoftBan,
        HoneypotOutcome::BanStanding | HoneypotOutcome::UnbanFailed => {
            InfractionKind::Ban
        },
    };

    NewInfraction {
        guild_id: hit.guild_id,
        target_id: hit.user_id,
        target_username: &hit.username,
        kind,
        moderator_id,
        moderator_username: HONEYPOT_MODERATOR,
        points: hit.points,
        reason: BAN_REASON,
        slot,
        source: Source::Honeypot,
        lasts: None,
        note: Some(hit.outcome.note()),
    }
    .record(&app.db)
    .await
}
