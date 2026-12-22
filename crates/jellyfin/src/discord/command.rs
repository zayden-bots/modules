use std::borrow::Cow;

use async_trait::async_trait;
use contracts::umbrella::PLAY;
use serenity::all::{CreateCommand, CreateCommandOption};
use zayden_core::ctx::{AutocompleteCtx, InvocationCtx};
use zayden_core::error::HandlerError;
use zayden_core::module::{ModuleAutocomplete, ModuleCommand};
use zayden_core::{CommandFragment, Umbrella, parse_options};

use super::RuntimeHandle;
use crate::autocomplete;
use crate::commands::guess;

pub(super) struct Jellyfin {
    pub(super) runtime: RuntimeHandle,
}

#[async_trait]
impl ModuleCommand for Jellyfin {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("jellyfin")
    }

    fn module(&self) -> Option<&'static str> {
        Some("jellyfin")
    }

    fn definition(&self) -> CreateCommand<'static> {
        crate::Jellyfin::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let runtime = self.runtime.get()?;
        crate::Jellyfin::run(cx, &runtime).await?;
        Ok(())
    }
}

#[async_trait]
impl ModuleAutocomplete for Jellyfin {
    fn command(&self) -> Cow<'static, str> {
        Cow::Borrowed("jellyfin")
    }

    async fn run(&self, cx: &AutocompleteCtx<'_>) -> Result<(), HandlerError> {
        let runtime = self.runtime.get()?;
        autocomplete::run(cx, &runtime).await?;
        Ok(())
    }
}

pub(super) struct Guess {
    pub(super) runtime: RuntimeHandle,
}

#[async_trait]
impl CommandFragment for Guess {
    fn umbrella(&self) -> &'static Umbrella {
        &PLAY
    }

    fn group(&self) -> Option<&'static str> {
        Some("jellyfin")
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        guess::definition()
    }

    fn module(&self) -> Option<&'static str> {
        Some("jellyfin")
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let runtime = self.runtime.get()?;
        guess::run(cx, &runtime, parse_options(cx.options())).await?;
        Ok(())
    }
}
