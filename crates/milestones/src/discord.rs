use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::levels::LEVEL_STAT;
use contracts::umbrella::ADMIN;
use contracts::{
    ContractError,
    LevelUp,
    LevelUpListener,
    ProfileSection,
    StatChange,
    StatInfo,
    StatListener,
    StatRef,
    StatSource,
};
use jiff::Timestamp;
use serenity::all::{
    CommandOptionType,
    CreateCommandOption,
    CreateEmbed,
    EditInteractionResponse,
    GuildId,
    Permissions,
    Role,
    UserId,
};
use sqlx::PgConnection;
use zayden_app::applications::Slot;
use zayden_app::config::GuildSettings;
use zayden_app::tasks::Task;
use zayden_core::roles::check_assignable;
use zayden_core::{
    Capabilities,
    CapabilityBuilder,
    CommandFragment,
    CommandMetadata,
    HandlerError,
    InvocationCtx,
    Module,
    OverlapError,
    RegistryBuilder,
    Scope,
    TaskCtx,
    Umbrella,
    as_i64,
    optional_option,
    parse_options,
    required_option,
};

use crate::badges::BadgesSection;
use crate::engine::Rules;
use crate::error::{MilestoneError, Result};
use crate::rules::{self, Added, Milestone, NewRule, Rule};
use crate::tasks::{self, MEMBER, SYNC};

const MODULE: &str = "milestones";
const CACHE_CAPACITY: u64 = 10_000;

struct Listener {
    /// The stats that have a rule.
    watched: GuildSettings<(GuildId, Slot), Arc<HashSet<String>>>,
}

impl Listener {
    /// Callers hold a transaction, so what the cache lacks is read on their
    /// connection: waiting for a second one could block every writer.
    async fn evaluate(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        user: UserId,
        value: i64,
    ) -> Result<(), ContractError> {
        let key = (of.guild, of.slot);
        if self.watched.get(&key).await.is_none() {
            let rules =
                rules::list(&mut *conn, as_i64(of.guild.get()), of.slot).await?;
            let stats = rules.into_iter().map(|rule| rule.stat).collect();
            self.watched.insert(key, Arc::new(stats)).await;
        }
        if let Some(rules) = Rules::lock(conn, of).await? {
            let member = (as_i64(user.get()), value);
            rules.apply(conn, &[member], Timestamp::now()).await?;
        }
        Ok(())
    }
}

#[async_trait]
impl StatListener for Listener {
    async fn watches(&self, slot: Slot, guild: GuildId, stat: &str) -> bool {
        let watched = self.watched.get(&(guild, slot)).await;
        watched.is_none_or(|stats| stats.contains(stat))
    }

    async fn on_stat(
        &self,
        conn: &mut PgConnection,
        ev: &StatChange,
    ) -> Result<(), ContractError> {
        let of = StatRef { slot: ev.slot, guild: ev.guild, stat: &ev.stat };
        self.evaluate(conn, of, ev.user, ev.value).await
    }
}

#[async_trait]
impl LevelUpListener for Listener {
    async fn on_level_up(
        &self,
        conn: &mut PgConnection,
        ev: &LevelUp,
    ) -> Result<(), ContractError> {
        let Some(guild) = ev.guild else {
            return Ok(());
        };
        if !self.watches(ev.slot, guild, LEVEL_STAT).await {
            return Ok(());
        }
        let of = StatRef { slot: ev.slot, guild, stat: LEVEL_STAT };
        self.evaluate(conn, of, ev.user, i64::from(ev.level)).await
    }
}

pub struct MilestonesModule {
    listener: Arc<Listener>,
}

impl Default for MilestonesModule {
    fn default() -> Self {
        Self::new()
    }
}

impl MilestonesModule {
    #[must_use]
    pub fn new() -> Self {
        let watched = GuildSettings::new(CACHE_CAPACITY);
        Self { listener: Arc::new(Listener { watched }) }
    }
}

#[async_trait]
impl Module for MilestonesModule {
    fn id(&self) -> &'static str {
        MODULE
    }

    fn register(&self, _b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        Ok(())
    }

    fn register_shared(
        &self,
        b: &mut RegistryBuilder,
        caps: &Capabilities,
    ) -> Result<(), OverlapError> {
        let stats = Arc::new(Stats::offered(caps));
        if stats.0.is_empty() {
            return Ok(());
        }
        b.add_fragment(Add(Arc::clone(&stats)))?
            .add_fragment(Remove(Arc::clone(&stats)))?
            .add_fragment(List(stats))?;
        Ok(())
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        let listener = Arc::clone(&self.listener);
        caps.offer::<dyn LevelUpListener>(MODULE, listener);
        let listener = Arc::clone(&self.listener);
        caps.offer::<dyn StatListener>(MODULE, listener);
        caps.offer::<dyn ProfileSection>(MODULE, Arc::new(BadgesSection));
    }

    fn task_kinds(&self) -> &'static [&'static str] {
        tasks::KINDS
    }

    async fn run_task(
        &self,
        cx: &TaskCtx<'_>,
        task: &Task,
    ) -> Result<(), HandlerError> {
        let (pool, slot) = (&cx.app.db, cx.me.slot);
        match task.kind.as_str() {
            SYNC => {
                let payload: tasks::SyncPayload =
                    task.payload().map_err(MilestoneError::from)?;
                let guild = GuildId::new(zayden_core::as_u64(payload.guild));
                self.listener.watched.invalidate(&(guild, slot)).await;
                tasks::run_sync(pool, &cx.caps, slot, payload).await?;
            },
            MEMBER => {
                let payload = task.payload().map_err(MilestoneError::from)?;
                tasks::run_member(pool, &cx.caps, slot, payload).await?;
            },
            _ => {},
        }
        Ok(())
    }
}

/// Every stat of this bot, with the module that owns it.
struct Stats(Vec<(&'static str, StatInfo)>);

impl Stats {
    fn offered(caps: &Capabilities) -> Self {
        Self::of(caps.offered::<dyn StatSource>())
    }

    async fn enabled(caps: &Capabilities, scope: Scope) -> Self {
        Self::of(caps.all::<dyn StatSource>(scope).await)
    }

    fn of(sources: Vec<(&'static str, Arc<dyn StatSource>)>) -> Self {
        Self(
            sources
                .into_iter()
                .flat_map(|(module, source)| {
                    source.stats().iter().map(move |info| (module, *info))
                })
                .collect(),
        )
    }

    fn infos(&self) -> Vec<StatInfo> {
        self.0.iter().map(|(_, info)| *info).collect()
    }

    fn find(&self, key: &str) -> Option<StatInfo> {
        self.0.iter().map(|(_, info)| *info).find(|info| info.key == key)
    }

    fn option(&self) -> CreateCommandOption<'static> {
        self.0
            .iter()
            .fold(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "stat",
                    "What members have to reach",
                ),
                |option, (_, info)| option.add_string_choice(info.label, info.key),
            )
            .required(true)
    }

    /// Optional as soon as one stat needs no number, so it goes after the required
    /// options.
    fn value_option(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::Integer,
            "value",
            "The number to reach, such as level 10",
        )
        .min_int_value(1)
        .required(!self.0.iter().any(|(_, info)| info.flag))
    }
}

fn manage_roles() -> CommandMetadata {
    CommandMetadata {
        required_perms: Permissions::MANAGE_ROLES,
        ..CommandMetadata::default()
    }
}

async fn answer(cx: &InvocationCtx<'_>, embed: CreateEmbed<'_>) -> Result<()> {
    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().embed(embed))
        .await?;
    Ok(())
}

struct Add(Arc<Stats>);

impl Add {
    async fn add(
        &self,
        cx: &InvocationCtx<'_>,
        stat: &str,
        value: Option<i64>,
        role: &Role,
        sticky: bool,
    ) -> Result<()> {
        let guild = cx.interaction.guild_id.ok_or(MilestoneError::GuildOnly)?;
        let member = cx.interaction.member().ok_or(MilestoneError::GuildOnly)?;
        cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

        let slot = cx.me.slot;
        let info = Stats::enabled(&cx.caps, Scope::new(Some(guild), slot))
            .await
            .find(stat)
            .ok_or(MilestoneError::TurnedOff)?;
        let threshold =
            rules::goal(&info, value).ok_or(MilestoneError::ValueMissing)?;
        check_assignable(&cx.ctx.http, guild, cx.me.user_id, member, role.id)
            .await?;

        let mut conn = cx.app.db.acquire().await?;
        let rule = NewRule {
            stat: &info,
            threshold,
            role_id: as_i64(role.id.get()),
            sticky,
        };
        let by = cx.editor();
        match rules::add(&mut conn, as_i64(guild.get()), slot, &rule, by).await? {
            Added::Saved(_) => {},
            Added::Exists => return Err(MilestoneError::Exists),
            Added::Full => return Err(MilestoneError::Full),
        }
        drop(conn);

        let text = format!(
            "**{}** now gives <@&{}>. Members who already got there receive it in the next few minutes.",
            info.describe(threshold),
            role.id
        );
        answer(cx, CreateEmbed::new().description(text)).await
    }
}

#[async_trait]
impl CommandFragment for Add {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn group(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn metadata(&self) -> CommandMetadata {
        manage_roles()
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "add",
            "Give a role to members who reach a goal",
        )
        .add_sub_option(self.0.option())
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Role,
                "role",
                "The role they get",
            )
            .required(true),
        )
        .add_sub_option(self.0.value_option())
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Boolean,
            "keep",
            "Keep the role when they reach a higher goal (default: yes)",
        ))
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let mut options = parse_options(cx.options());
        let stat: &str = required_option(&mut options, "stat")?;
        let value: Option<i64> = optional_option(&mut options, "value");
        let role: &Role = required_option(&mut options, "role")?;
        let sticky: bool = optional_option(&mut options, "keep").unwrap_or(true);
        self.add(cx, stat, value, role, sticky).await?;
        Ok(())
    }
}

struct Remove(Arc<Stats>);

impl Remove {
    async fn remove(
        &self,
        cx: &InvocationCtx<'_>,
        stat: &str,
        value: Option<i64>,
        role: Option<&Role>,
    ) -> Result<()> {
        let guild = cx.interaction.guild_id.ok_or(MilestoneError::GuildOnly)?;
        cx.interaction.defer_ephemeral(&cx.ctx.http).await?;
        let threshold = self
            .0
            .find(stat)
            .map_or(value, |info| rules::goal(&info, value))
            .ok_or(MilestoneError::ValueMissing)?;

        let mut conn = cx.app.db.acquire().await?;
        let at = Milestone {
            stat,
            threshold,
            role: role.map(|role| as_i64(role.id.get())),
        };
        let stats = self.0.infos();
        let removed = rules::remove_at(
            &mut conn,
            as_i64(guild.get()),
            cx.me.slot,
            at,
            &stats,
            cx.editor(),
        )
        .await?;
        drop(conn);
        if removed == 0 {
            return Err(MilestoneError::NotFound);
        }

        let goal = rules::describe(&stats, stat, threshold);
        let text = format!(
            "**{goal}** no longer gives {}. Members who got it from this milestone lose it in the next few minutes.",
            if removed == 1 { "its role" } else { "its roles" }
        );
        answer(cx, CreateEmbed::new().description(text)).await
    }
}

#[async_trait]
impl CommandFragment for Remove {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn group(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn metadata(&self) -> CommandMetadata {
        manage_roles()
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "remove",
            "Stop giving a role for a goal",
        )
        .add_sub_option(self.0.option())
        .add_sub_option(self.0.value_option())
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Role,
            "role",
            "Only this role, when the goal gives several",
        ))
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let mut options = parse_options(cx.options());
        let stat: &str = required_option(&mut options, "stat")?;
        let value: Option<i64> = optional_option(&mut options, "value");
        let role: Option<&Role> = optional_option(&mut options, "role");
        self.remove(cx, stat, value, role).await?;
        Ok(())
    }
}

struct List(Arc<Stats>);

fn lines(rules: &[Rule], all: &Stats, enabled: &Stats) -> String {
    let stats = all.infos();
    rules.iter().fold(String::new(), |mut text, rule| {
        let goal = rules::describe(&stats, &rule.stat, rule.threshold);
        let _ = write!(text, "**{goal}** → <@&{}>", rule.role_id);
        let flag = all.find(&rule.stat).is_some_and(|info| info.flag);
        if !rule.sticky && !flag {
            text.push_str(" (until a higher goal is reached)");
        }
        if enabled.find(&rule.stat).is_none() {
            text.push_str(" (paused: turned off for this server)");
        }
        text.push('\n');
        text
    })
}

impl List {
    async fn list(&self, cx: &InvocationCtx<'_>) -> Result<()> {
        let guild = cx.interaction.guild_id.ok_or(MilestoneError::GuildOnly)?;
        cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

        let slot = cx.me.slot;
        let rules = rules::list(&cx.app.db, as_i64(guild.get()), slot).await?;
        let enabled = Stats::enabled(&cx.caps, Scope::new(Some(guild), slot)).await;
        let text = if rules.is_empty() {
            "No milestones yet. Add one with `/admin milestones add`.".to_owned()
        } else {
            lines(&rules, &self.0, &enabled)
        };
        answer(cx, CreateEmbed::new().title("Milestones").description(text)).await
    }
}

#[async_trait]
impl CommandFragment for List {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn group(&self) -> Option<&'static str> {
        Some(MODULE)
    }

    fn metadata(&self) -> CommandMetadata {
        manage_roles()
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "list",
            "Show this server's milestones",
        )
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        self.list(cx).await?;
        Ok(())
    }
}
