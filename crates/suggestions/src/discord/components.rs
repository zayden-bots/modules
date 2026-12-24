use std::borrow::Cow;

use async_trait::async_trait;
use contracts::ActivityCx;
use serenity::all::{
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    Http,
    Member,
};
use serenity::model::application::{ComponentInteraction, ModalInteraction};
use zayden_core::ctx::{ComponentCtx, ModalCtx};
use zayden_core::error::HandlerError;
use zayden_core::module::{ModuleComponent, ModuleModal};
use zayden_core::scope::IdMatch;
use zayden_core::{StaffLevel, is_staff};

use crate::Suggestions;

const DENIED: &str =
    "You need the Manage Messages permission to review suggestions.";
const MODULE_ID: &str = "suggestions";

fn may_review(member: Option<&Member>) -> bool {
    is_staff(member.and_then(|member| member.permissions), StaffLevel::Moderator)
}

async fn deny_component(
    http: &Http,
    interaction: &ComponentInteraction,
) -> serenity::Result<()> {
    interaction
        .create_response(
            http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .content(DENIED)
                    .ephemeral(true),
            ),
        )
        .await
}

async fn deny_modal(
    http: &Http,
    interaction: &ModalInteraction,
) -> serenity::Result<()> {
    interaction
        .create_response(
            http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .content(DENIED)
                    .ephemeral(true),
            ),
        )
        .await
}

fn activity_cx<'a>(cx: &'a ModalCtx<'_>) -> ActivityCx<'a> {
    ActivityCx { http: &cx.ctx.http, app: &cx.app, caps: &cx.caps }
}

pub(super) struct SuggestionsAccept;

#[async_trait]
impl ModuleComponent for SuggestionsAccept {
    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("suggestions_accept"))
    }

    fn module(&self) -> Option<&'static str> {
        Some(MODULE_ID)
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        if !may_review(cx.interaction.member.as_deref()) {
            deny_component(&cx.ctx.http, cx.interaction).await?;
            return Ok(());
        }
        Suggestions::components(&cx.ctx.http, cx.interaction, true).await?;
        Ok(())
    }
}

pub(super) struct SuggestionsReject;

#[async_trait]
impl ModuleComponent for SuggestionsReject {
    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("suggestions_reject"))
    }

    fn module(&self) -> Option<&'static str> {
        Some(MODULE_ID)
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        if !may_review(cx.interaction.member.as_deref()) {
            deny_component(&cx.ctx.http, cx.interaction).await?;
            return Ok(());
        }
        Suggestions::components(&cx.ctx.http, cx.interaction, false).await?;
        Ok(())
    }
}

pub(super) struct SuggestionsAcceptModal;

#[async_trait]
impl ModuleModal for SuggestionsAcceptModal {
    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("suggestions_accept"))
    }

    fn module(&self) -> Option<&'static str> {
        Some(MODULE_ID)
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        if !may_review(cx.interaction.member.as_deref()) {
            deny_modal(&cx.ctx.http, cx.interaction).await?;
            return Ok(());
        }
        Suggestions::modal(&activity_cx(cx), cx.me, cx.interaction, true).await?;
        Ok(())
    }
}

pub(super) struct SuggestionsRejectModal;

#[async_trait]
impl ModuleModal for SuggestionsRejectModal {
    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed("suggestions_reject"))
    }

    fn module(&self) -> Option<&'static str> {
        Some(MODULE_ID)
    }

    async fn run(&self, cx: &ModalCtx<'_>) -> Result<(), HandlerError> {
        if !may_review(cx.interaction.member.as_deref()) {
            deny_modal(&cx.ctx.http, cx.interaction).await?;
            return Ok(());
        }
        Suggestions::modal(&activity_cx(cx), cx.me, cx.interaction, false).await?;
        Ok(())
    }
}
