use std::borrow::Cow;

use async_trait::async_trait;
use contracts::umbrella::PLAY;
use jellyfin::RuntimeHandle;
use serenity::all::{CreateCommand, CreateCommandOption};
use sqlx::PgPool;
use zayden_core::ctx::{AutocompleteCtx, InvocationCtx};
use zayden_core::error::HandlerError;
use zayden_core::module::{ModuleAutocomplete, ModuleCommand};
use zayden_core::{CommandFragment, Identity, Umbrella, parse_options};

use crate::commands::trivia;

async fn dispatch(
    cx: &InvocationCtx<'_>,
    runtime: &RuntimeHandle,
) -> Result<(), HandlerError> {
    let runtime = runtime.get()?;

    let scheduled = crate::Watch::run(cx, &runtime).await?;
    apply(&cx.app.db, cx.me, scheduled).await;

    Ok(())
}

async fn play_trivia(
    cx: &InvocationCtx<'_>,
    runtime: &RuntimeHandle,
) -> Result<(), HandlerError> {
    let runtime = runtime.get()?;
    trivia::run(cx, &runtime, parse_options(cx.options())).await?;
    Ok(())
}

pub(super) async fn apply(
    pool: &PgPool,
    me: Identity,
    scheduled: crate::party::Scheduled,
) {
    scheduled.apply(pool, me).await;
}

pub(super) struct Watch {
    pub(super) runtime: RuntimeHandle,
}

#[async_trait]
impl ModuleCommand for Watch {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("watch")
    }

    fn module(&self) -> Option<&'static str> {
        Some("jellyfin")
    }

    fn definition(&self) -> CreateCommand<'static> {
        crate::Watch::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        // Delegating to a plain `async fn` rather than writing the body inline:
        // inside `async_trait` the compiler cannot prove the higher-ranked
        // lifetime bound for a dispatch this wide (rust-lang/rust#100013).
        dispatch(cx, &self.runtime).await
    }
}

#[async_trait]
impl ModuleAutocomplete for Watch {
    fn command(&self) -> Cow<'static, str> {
        Cow::Borrowed("watch")
    }

    async fn run(&self, cx: &AutocompleteCtx<'_>) -> Result<(), HandlerError> {
        let runtime = self.runtime.get()?;
        crate::autocomplete::run(cx, &runtime).await?;
        Ok(())
    }
}

pub(super) struct Trivia {
    pub(super) runtime: RuntimeHandle,
}

#[async_trait]
impl CommandFragment for Trivia {
    fn umbrella(&self) -> &'static Umbrella {
        &PLAY
    }

    fn group(&self) -> Option<&'static str> {
        Some("jellyfin")
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        trivia::definition()
    }

    fn module(&self) -> Option<&'static str> {
        Some("jellyfin")
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        // A plain `async fn` for the same reason as in `Watch`.
        play_trivia(cx, &self.runtime).await
    }
}
