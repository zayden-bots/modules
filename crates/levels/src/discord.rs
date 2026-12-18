use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use moka::future::Cache;
use serenity::all::{Channel, CreateCommand, FullEvent, Http, Message, UserId};
use sqlx::PgPool;
use tracing::warn;
use zayden_app::config::GuildSettings;
use zayden_core::{
    ComponentCtx,
    EventCtx,
    EventKind,
    HandlerError,
    IdMatch,
    InvocationCtx,
    Module,
    ModuleCommand,
    ModuleComponent,
    OverlapError,
    RegistryBuilder,
    as_i64,
    as_u64,
};

use crate::blocked;

#[async_trait]
pub trait LevelUpReward: Send + Sync {
    async fn on_level_up(
        &self,
        pool: &PgPool,
        user: UserId,
        level: i32,
    ) -> Result<(), HandlerError>;
}

const CACHE_CAPACITY: u64 = 10_000;
const PARENT_TTL: Duration = Duration::from_hours(1);

pub struct LevelsModule {
    reward: Option<Arc<dyn LevelUpReward>>,
    blocked: GuildSettings<i64, Arc<HashSet<u64>>>,
    parents: Cache<u64, Option<u64>>,
}

impl LevelsModule {
    #[must_use]
    pub fn new(reward: Option<Arc<dyn LevelUpReward>>) -> Self {
        Self {
            reward,
            blocked: GuildSettings::new(CACHE_CAPACITY),
            parents: Cache::builder()
                .max_capacity(CACHE_CAPACITY)
                .time_to_live(PARENT_TTL)
                .build(),
        }
    }

    async fn blocked_set(
        &self,
        pool: &PgPool,
        guild_id: i64,
    ) -> Option<Arc<HashSet<u64>>> {
        if let Some(set) = self.blocked.get(&guild_id).await {
            return Some(set);
        }

        match blocked::list(pool, guild_id).await {
            Ok(ids) => {
                let set: Arc<HashSet<u64>> =
                    Arc::new(ids.into_iter().map(as_u64).collect());
                self.blocked.insert(guild_id, Arc::clone(&set)).await;
                Some(set)
            },
            Err(e) => {
                warn!(guild_id, error = %e, "failed to load blocked XP channels; awarding XP");
                None
            },
        }
    }

    /// `None` means the parent could not be resolved.
    async fn parent_of(&self, http: &Http, msg: &Message) -> Option<Option<u64>> {
        let key = msg.channel_id.get();
        if let Some(parent) = self.parents.get(&key).await {
            return Some(parent);
        }

        match msg.channel_id.to_channel(http, msg.guild_id).await {
            Ok(channel) => {
                let parent = match channel {
                    Channel::GuildThread(thread) => Some(thread.parent_id.get()),
                    Channel::GuildViewable(_)
                    | Channel::GuildObfuscated(_)
                    | Channel::Private(_) => None,
                };
                self.parents.insert(key, parent).await;
                Some(parent)
            },
            Err(e) => {
                warn!(channel_id = key, error = %e, "failed to resolve channel parent; skipping XP");
                None
            },
        }
    }

    async fn xp_blocked(&self, cx: &EventCtx<'_>, msg: &Message) -> bool {
        let Some(guild_id) = msg.guild_id else {
            return false;
        };
        let Some(set) = self.blocked_set(&cx.app.db, as_i64(guild_id.get())).await
        else {
            return false;
        };
        if set.is_empty() {
            return false;
        }
        if set.contains(&msg.channel_id.get()) {
            return true;
        }

        self.parent_of(&cx.ctx.http, msg)
            .await
            .is_none_or(|parent| parent.is_some_and(|parent| set.contains(&parent)))
    }
}

#[async_trait]
impl Module for LevelsModule {
    fn id(&self) -> &'static str {
        "levels"
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_command(Levels)
            .add_command(Rank)
            .add_command(Xp)
            .add_component(Levels)?;
        Ok(())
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
        if let Some(level) = crate::message_create(new_message, &cx.app.db).await?
            && let Some(reward) = &self.reward
        {
            reward.on_level_up(&cx.app.db, new_message.author.id, level).await?;
        }
        Ok(())
    }
}

struct Levels;

#[async_trait]
impl ModuleCommand for Levels {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("levels")
    }

    fn definition(&self) -> CreateCommand<'static> {
        crate::Levels::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.interaction.data.options();
        crate::Levels::run(cx.ctx, cx.interaction, options, &cx.app.db).await?;
        Ok(())
    }
}

#[async_trait]
impl ModuleComponent for Levels {
    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed("levels"))
    }

    fn module(&self) -> Option<&'static str> {
        Some("levels")
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        crate::Levels::run_components(cx.ctx, cx.interaction, &cx.app.db).await?;
        Ok(())
    }
}

struct Rank;

#[async_trait]
impl ModuleCommand for Rank {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("rank")
    }

    fn definition(&self) -> CreateCommand<'static> {
        crate::Rank::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.interaction.data.options();
        crate::Rank::rank(&cx.ctx.http, cx.interaction, options, &cx.app.db).await?;
        Ok(())
    }
}

struct Xp;

#[async_trait]
impl ModuleCommand for Xp {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("xp")
    }

    fn definition(&self) -> CreateCommand<'static> {
        crate::Xp::register()
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let options = cx.interaction.data.options();
        crate::Xp::xp(&cx.ctx.http, cx.interaction, options, &cx.app.db).await?;
        Ok(())
    }
}
