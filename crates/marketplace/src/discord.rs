use std::sync::Arc;

use async_trait::async_trait;
use contracts::ProfileSection;
use serenity::all::{FullEvent, GuildCreateGuild, GuildId, Message, UserId};
use tracing::warn;
use zayden_app::reputation::Member;
use zayden_app::tasks::Task;
use zayden_core::{
    CapabilityBuilder,
    CronResult,
    EventCtx,
    EventKind,
    HandlerError,
    Identity,
    Module,
    OverlapError,
    RegistryBuilder,
    Screen,
    TaskCtx,
    as_i64,
};

use crate::commands::{Moderate, Moderation};
use crate::components::{Button, MarketButton};
use crate::forms::{Form, MarketForm};
use crate::panel::PanelCommand;
use crate::state::MarketState;
use crate::store::{self, CloseReason};
use crate::tasks::{ASK, PRICE, RENEW, SYNC};
use crate::{ID, TradeSection, catch_up, close, screen, sweep, sync};

pub struct MarketplaceModule {
    state: Arc<MarketState>,
}

impl MarketplaceModule {
    #[must_use]
    pub fn new() -> Self {
        Self { state: Arc::new(MarketState::default()) }
    }
}

impl Default for MarketplaceModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for MarketplaceModule {
    fn id(&self) -> &'static str {
        ID
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn ProfileSection>(ID, Arc::new(TradeSection));
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_fragment(PanelCommand { state: Arc::clone(&self.state) })?;
        for action in Moderation::ALL {
            b.add_fragment(Moderate { action })?;
        }
        for button in Button::ALL {
            b.add_component(MarketButton(button))?;
        }
        for form in Form::ALL {
            b.add_modal(MarketForm { form, state: Arc::clone(&self.state) })?;
        }
        Ok(())
    }

    fn events(&self) -> &'static [EventKind] {
        &[
            EventKind::Message,
            EventKind::MessageUpdate,
            EventKind::ThreadCreate,
            EventKind::ThreadDelete,
            EventKind::GuildMemberRemoval,
            EventKind::GuildCreate,
        ]
    }

    async fn screen_message(
        &self,
        cx: &EventCtx<'_>,
        msg: &Message,
    ) -> Result<Screen, HandlerError> {
        // An error here would stop every other module from seeing the message.
        Ok(screen::screen(&self.state, cx.into(), msg).await.unwrap_or_else(
            |error| {
                warn!(?error, "market screen failed");
                Screen::Pass
            },
        ))
    }

    async fn on_event(
        &self,
        cx: &EventCtx<'_>,
        ev: &FullEvent,
    ) -> Result<(), HandlerError> {
        if let FullEvent::MessageUpdate { event, .. } = ev {
            screen::edited(&self.state, cx, &event.message).await?;
        } else if let FullEvent::ThreadCreate { thread, newly_created } = ev
            && *newly_created == Some(true)
        {
            screen::thread_created(cx, thread).await?;
        } else if let FullEvent::ThreadDelete { thread, .. } = ev {
            thread_deleted(cx, as_i64(thread.id.get())).await?;
        } else if let FullEvent::GuildMemberRemoval { guild_id, user, .. } = ev {
            member_left(cx, *guild_id, user.id).await?;
        } else if let FullEvent::GuildCreate {
            guild: GuildCreateGuild::Available(guild),
            ..
        } = ev
        {
            catch_up::run(&self.state, cx.into(), guild).await?;
        }
        Ok(())
    }

    fn entity_jobs(&self, me: Identity) -> Vec<CronResult> {
        vec![sweep::job(me)]
    }

    fn task_kinds(&self) -> &'static [&'static str] {
        &[SYNC, ASK, RENEW, PRICE]
    }

    fn retried_kinds(&self) -> &'static [&'static str] {
        &[SYNC, ASK, PRICE]
    }

    async fn run_task(
        &self,
        cx: &TaskCtx<'_>,
        task: &Task,
    ) -> Result<(), HandlerError> {
        sync::run(&self.state, cx, task).await
    }
}

async fn thread_deleted(cx: &EventCtx<'_>, thread: i64) -> Result<(), HandlerError> {
    let Some(listing) = store::by_thread(&cx.app.db, thread).await? else {
        return Ok(());
    };
    close::one(&cx.app.db, listing.id, CloseReason::Deleted).await?;
    Ok(())
}

async fn member_left(
    cx: &EventCtx<'_>,
    guild: GuildId,
    user: UserId,
) -> Result<(), HandlerError> {
    let member = Member {
        guild: as_i64(guild.get()),
        slot: cx.me.slot,
        user: as_i64(user.get()),
    };
    close::all_of(&cx.app.db, member, CloseReason::Left).await?;
    Ok(())
}
