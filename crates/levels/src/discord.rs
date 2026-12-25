use std::sync::Arc;

use async_trait::async_trait;
use contracts::umbrella::ME;
use contracts::{
    ActivitySink,
    BoardProvider,
    LevelReader,
    ProfileSection,
    StatSource,
};
use serenity::all::{
    CreateCommandOption,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    FullEvent,
    Message,
};
use zayden_core::{
    CapabilityBuilder,
    CommandFragment,
    EventCtx,
    EventKind,
    HandlerError,
    InvocationCtx,
    Module,
    OverlapError,
    RegistryBuilder,
    StartCtx,
    Umbrella,
};

use crate::activity::LevelsActivity;
use crate::blocked::BlockedChannels;
use crate::{
    LevelsBoards,
    LevelsReader,
    LevelsSection,
    LevelsStats,
    may_see_level,
    voice,
};

pub struct LevelsModule {
    blocked: Arc<BlockedChannels>,
}

impl Default for LevelsModule {
    fn default() -> Self {
        Self::new()
    }
}

impl LevelsModule {
    #[must_use]
    pub fn new() -> Self {
        Self { blocked: Arc::new(BlockedChannels::new()) }
    }

    async fn xp_blocked(&self, cx: &EventCtx<'_>, msg: &Message) -> bool {
        let Some(guild) = msg.guild_id else {
            return false;
        };
        self.blocked.covers(&cx.app.db, &cx.ctx.http, guild, msg.channel_id).await
    }
}

#[async_trait]
impl Module for LevelsModule {
    fn id(&self) -> &'static str {
        "levels"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_fragment(Rank)?.add_fragment(Xp)?;
        Ok(())
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn BoardProvider>("levels", Arc::new(LevelsBoards));
        caps.offer::<dyn StatSource>("levels", Arc::new(LevelsStats));
        caps.offer::<dyn LevelReader>("levels", Arc::new(LevelsReader));
        caps.offer::<dyn ProfileSection>("levels", Arc::new(LevelsSection));
        let activity = LevelsActivity::new(Arc::clone(&self.blocked));
        caps.offer::<dyn ActivitySink>("levels", Arc::new(activity));
    }

    fn on_start(&self, cx: &StartCtx<'_>) {
        voice::spawn(cx);
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::Message]
    }

    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        let FullEvent::Message { new_message, .. } = ev else {
            return Ok(());
        };
        if new_message.author.bot() {
            return Ok(());
        }
        if self.xp_blocked(cx, new_message).await {
            return Ok(());
        }
        crate::message_create(new_message, &cx.app.db, &cx.caps, cx.me.slot).await?;
        Ok(())
    }
}

struct Rank;

#[async_trait]
impl CommandFragment for Rank {
    fn umbrella(&self) -> &'static Umbrella {
        &ME
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        crate::Rank::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        let viewer = cx.interaction.user().id;
        if let Some(target) = crate::Rank::target(&options)
            && !may_see_level(&cx.app.db, viewer, target)
                .await
                .map_err(HandlerError::new)?
        {
            let refusal = CreateInteractionResponseMessage::new()
                .content("They keep their level private.")
                .ephemeral(true);
            cx.interaction
                .create_response(
                    &cx.ctx.http,
                    CreateInteractionResponse::Message(refusal),
                )
                .await?;
            return Ok(());
        }
        crate::Rank::rank(
            &cx.ctx.http,
            cx.interaction,
            options,
            &cx.app.db,
            cx.me.slot,
        )
        .await?;
        Ok(())
    }
}

struct Xp;

#[async_trait]
impl CommandFragment for Xp {
    fn umbrella(&self) -> &'static Umbrella {
        &ME
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        crate::Xp::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.options();
        crate::Xp::xp(&cx.ctx.http, cx.interaction, options, &cx.app.db, cx.me.slot)
            .await?;
        Ok(())
    }
}
