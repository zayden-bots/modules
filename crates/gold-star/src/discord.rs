use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::ProfileSection;
use contracts::umbrella::ME;
use serenity::all::{CreateCommand, CreateCommandOption};
use zayden_core::{
    CapabilityBuilder,
    CommandFragment,
    HandlerError,
    InvocationCtx,
    Module,
    ModuleCommand,
    OverlapError,
    RegistryBuilder,
    Umbrella,
};

use crate::{GiveStar, GoldStarSection, Stars};

pub struct GoldStarModule;

impl GoldStarModule {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for GoldStarModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for GoldStarModule {
    fn id(&self) -> &'static str {
        "gold_star"
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn ProfileSection>("gold_star", Arc::new(GoldStarSection));
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(GiveStarCmd);
        b.add_fragment(StarsCmd)?;
        Ok(())
    }
}

struct GiveStarCmd;

#[async_trait]
impl ModuleCommand for GiveStarCmd {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("give_star")
    }

    fn definition(&self) -> CreateCommand<'static> {
        GiveStar::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        GiveStar::run(
            &cx.ctx.http,
            cx.interaction,
            cx.interaction.data.options(),
            &cx.app.db,
            cx.me.slot,
        )
        .await?;
        Ok(())
    }
}

struct StarsCmd;

#[async_trait]
impl CommandFragment for StarsCmd {
    fn umbrella(&self) -> &'static Umbrella {
        &ME
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        Stars::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        Stars::run(
            &cx.ctx.http,
            cx.interaction,
            cx.options(),
            &cx.app.db,
            cx.me.slot,
        )
        .await?;
        Ok(())
    }
}
