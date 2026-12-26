use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::StatSource;
use contracts::umbrella::ADMIN;
use serenity::all::{
    CommandOptionType,
    CreateCommandOption,
    EditInteractionResponse,
    Permissions,
    User,
};
use zayden_core::{
    CapabilityBuilder,
    CommandFragment,
    CommandMetadata,
    ComponentCtx,
    CoreError,
    Give,
    Guard,
    HandlerError,
    IdMatch,
    InvocationCtx,
    Module,
    ModuleComponent,
    OverlapError,
    RegistryBuilder,
    Umbrella,
    parse_options,
    required_option,
};

use crate::{VerifyError, VerifyStats};

const ID: &str = "verify";

pub struct VerifyModule;

impl VerifyModule {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for VerifyModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for VerifyModule {
    fn id(&self) -> &'static str {
        ID
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn StatSource>(ID, Arc::new(VerifyStats));
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_fragment(PanelCmd)?
            .add_fragment(ManVerify)?
            .add_component(PanelCmd)?;
        Ok(())
    }
}

fn administrator_metadata() -> CommandMetadata {
    CommandMetadata {
        required_perms: Permissions::ADMINISTRATOR,
        ..CommandMetadata::default()
    }
}

struct PanelCmd;

#[async_trait]
impl CommandFragment for PanelCmd {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn group(&self) -> Option<&'static str> {
        Some("verify")
    }

    fn metadata(&self) -> CommandMetadata {
        administrator_metadata()
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        crate::Panel::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        crate::Panel::run_command(&cx.ctx.http, cx.interaction).await?;
        Ok(())
    }
}

#[async_trait]
impl ModuleComponent for PanelCmd {
    fn module(&self) -> Option<&'static str> {
        Some("verify")
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("verify"))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        crate::Panel::run_component(
            &cx.ctx.http,
            cx.interaction,
            &cx.app.settings.roles,
            &cx.app.db,
            &cx.caps,
            cx.me,
        )
        .await?;
        Ok(())
    }
}

struct ManVerify;

#[async_trait]
impl CommandFragment for ManVerify {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn group(&self) -> Option<&'static str> {
        Some("verify")
    }

    fn metadata(&self) -> CommandMetadata {
        administrator_metadata()
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "manual",
            "Manually verifies a user",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "user",
                "User to verify",
            )
            .required(true),
        )
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let mut options = parse_options(cx.options());
        let user: &User = required_option(&mut options, "user")?;

        let guild_id = cx.interaction.guild_id.ok_or(CoreError::MissingGuildId)?;

        cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

        let role = crate::verified_role(&cx.app.settings.roles, guild_id).await?;

        let reason = format!(
            "User manually verified by {}.",
            cx.interaction.user().display_name()
        );
        crate::grant_verified(
            &cx.ctx.http,
            &cx.app.db,
            &cx.caps,
            cx.me,
            guild_id,
            Give { user: user.id, role, held: None, reason: Some(&reason) },
        )
        .await
        .map_err(|error| {
            VerifyError::from_grant(error, VerifyError::RoleNotGiven)
        })?;

        cx.interaction
            .edit_response(
                &cx.ctx.http,
                EditInteractionResponse::new()
                    .content(format!("Verified <@{}>.", user.id)),
            )
            .await?;

        Ok(())
    }
}
