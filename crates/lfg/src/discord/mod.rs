mod slash_command;

use std::borrow::Cow;

use async_trait::async_trait;
use serenity::all::{FullEvent, GuildCreateGuild};
use slash_command::Lfg;
use zayden_app::tasks::Task;
use zayden_core::ctx::{ComponentCtx, ModalCtx, TaskCtx};
use zayden_core::error::HandlerError;
use zayden_core::module::{ModuleComponent, ModuleModal};
use zayden_core::scope::IdMatch;
use zayden_core::{
    EventCtx,
    EventKind,
    Guard,
    Module,
    OverlapError,
    RegistryBuilder,
};

use crate::modals::Create;
use crate::{Components, KickComponent, TagsComponent, events, tasks};

// region: Components

struct LfgJoin;

#[async_trait]
impl ModuleComponent for LfgJoin {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_join"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::join(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgLeave;

#[async_trait]
impl ModuleComponent for LfgLeave {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_leave"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::leave(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgAlternative;

#[async_trait]
impl ModuleComponent for LfgAlternative {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_alternative"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::alternative(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgSettings;

#[async_trait]
impl ModuleComponent for LfgSettings {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_settings"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::settings(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgEditComponent;

#[async_trait]
impl ModuleComponent for LfgEditComponent {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_edit"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::edit(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgCopy;

#[async_trait]
impl ModuleComponent for LfgCopy {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_copy"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::copy(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgKick;

#[async_trait]
impl ModuleComponent for LfgKick {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_kick"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::kick(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgKickMenu;

#[async_trait]
impl ModuleComponent for LfgKickMenu {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_kick_menu"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        KickComponent::run(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgDelete;

#[async_trait]
impl ModuleComponent for LfgDelete {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_delete"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        Components::delete(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgTagsAdd;

#[async_trait]
impl ModuleComponent for LfgTagsAdd {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_tags_add"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        TagsComponent::add(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct LfgTagsRemove;

#[async_trait]
impl ModuleComponent for LfgTagsRemove {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_tags_remove"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        TagsComponent::remove(&cx.ctx.http, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

// endregion

// region: Modals

struct LfgEditModal;

#[async_trait]
impl ModuleModal for LfgEditModal {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("lfg_edit"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::InHandler
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        crate::modals::Edit::run(cx.ctx, cx.interaction, &cx.app.db, cx.me).await?;
        Ok(())
    }
}

struct LfgCreateModal;

#[async_trait]
impl ModuleModal for LfgCreateModal {
    fn module(&self) -> Option<&'static str> {
        Some("lfg")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed("lfg_create"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        Create::run(cx.ctx, cx.interaction, &cx.app, cx.me).await?;
        Ok(())
    }
}

// endregion

pub struct LfgModule;

impl LfgModule {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for LfgModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for LfgModule {
    fn id(&self) -> &'static str {
        "lfg"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(Lfg)
            .add_autocomplete(Lfg)
            .add_component(LfgJoin)?
            .add_component(LfgLeave)?
            .add_component(LfgAlternative)?
            .add_component(LfgSettings)?
            .add_component(LfgEditComponent)?
            .add_component(LfgCopy)?
            .add_component(LfgKick)?
            .add_component(LfgKickMenu)?
            .add_component(LfgDelete)?
            .add_component(LfgTagsAdd)?
            .add_component(LfgTagsRemove)?
            .add_modal(LfgEditModal)?
            .add_modal(LfgCreateModal)?;
        Ok(())
    }

    fn events(&self) -> &'static [EventKind] {
        &[EventKind::GuildCreate, EventKind::ThreadDelete]
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "FullEvent is non_exhaustive; unrouted kinds are ignored"
    )]
    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        match ev {
            FullEvent::GuildCreate {
                guild: GuildCreateGuild::Available(guild),
                ..
            } => {
                events::guild_create(cx.ctx, guild, &cx.app, cx.me).await?;
            },
            FullEvent::ThreadDelete { thread, .. } => {
                events::thread_delete(&cx.ctx.http, thread, &cx.app.db).await?;
            },
            _ => {},
        }
        Ok(())
    }

    fn task_kinds(&self) -> &'static [&'static str] {
        &[tasks::REMINDER]
    }

    async fn run_task(
        &self,
        cx: &TaskCtx<'_>,
        task: &Task,
    ) -> Result<(), HandlerError> {
        tasks::run(&cx.ctx.http, &cx.app.db, task).await.map_err(HandlerError::new)
    }
}
