use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use serenity::all::{
    CreateAllowedMentions,
    CreateMessage,
    GenericChannelId,
    GuildId,
    Http,
    MessageId,
    ReactionType,
    RoleId,
    UserId,
};
use serenity::small_fixed_array::FixedString;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::role_grants::{RuleRef, Source};
use zayden_app::tasks::{NewTask, ScheduledTasks};
use zayden_core::{
    Capabilities,
    DM_TASK,
    DmPayload,
    Give,
    Identity,
    RoleError,
    after_now,
    as_i64,
    as_u64,
    grant_now,
    strip_now,
};

use crate::automation::{
    self,
    Action,
    MAX_PLAN_OPS,
    NOTIFY_FANOUT,
    Notification,
    NotifyMode,
    Rule,
    TemplateVars,
};
use crate::error::{CountingError, Result};
use crate::state::CountingState;
use crate::store::{self, FailRole};
use crate::system::NumberSystem;
use crate::tasks::{self, FailRolePayload};
use crate::{automation_store, engine, lock, settings, stats};

const RULE_REASON: &str = "Counting rule";

// Per guild, so a rule in one channel can take away what another channel's rule
// gave.
const ACTION_RULE: &str = "rule";
pub(crate) const FAIL_RULE: &str = "fail";

pub(crate) const fn rule_ref(guild: GuildId, slot: Slot, rule: &str) -> RuleRef<'_> {
    RuleRef { guild: as_i64(guild.get()), slot, source: Source::Counting, rule }
}

pub(crate) fn log_role_error(error: &RoleError, what: &str) {
    if matches!(error, RoleError::Refused(_)) {
        tracing::debug!(%error, what, "counting role change refused");
    } else {
        tracing::warn!(?error, what, "counting role change failed");
    }
}

/// Gives a fail or timeout role and, when it expires, queues its removal.
pub(crate) async fn give_fail_role(
    http: &Http,
    pool: &PgPool,
    me: Identity,
    guild: GuildId,
    user: UserId,
    held: &[RoleId],
    fail: FailRole,
) {
    let role = RoleId::new(as_u64(fail.role_id));
    let rule = rule_ref(guild, me.slot, FAIL_RULE);
    let give = Give { user, role, held: Some(held), reason: None };
    if let Err(error) = grant_now(http, pool, me, rule, give).await {
        log_role_error(&error, "fail role");
        return;
    }
    if fail.secs <= 0 {
        return;
    }
    let payload = FailRolePayload {
        guild_id: guild.get(),
        user_id: user.get(),
        role_id: role.get(),
    };
    let run_at = after_now(SignedDuration::from_secs(i64::from(fail.secs)));
    log_db(
        tasks::schedule(pool, me.application_i64(), payload, run_at).await,
        "fail role expiry",
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnedVars {
    pub count: String,
    pub idx: i64,
    pub next: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub me: Identity,
    pub guild_id: GuildId,
    pub channel_id: GenericChannelId,
    pub user_id: UserId,
    pub message_id: Option<MessageId>,
    pub member_roles: Vec<RoleId>,
    pub rules: Vec<Rule>,
    pub unique_roles: Vec<i64>,
    pub timeout: Option<FailRole>,
    pub notify: Vec<Notification>,
    pub vars: OwnedVars,
    pub counted: bool,
    pub sync: bool,
    pub topic: bool,
    pub set_count_guard: Option<(i64, i64)>,
    pub system: NumberSystem,
}

struct Budget(usize);

impl Budget {
    fn take(&mut self, what: &str) -> bool {
        if self.0 == 0 {
            tracing::debug!(what, "counting plan op budget exhausted");
            return false;
        }
        self.0 = self.0.saturating_sub(1);
        true
    }
}

fn gone(error: &serenity::Error) -> bool {
    matches!(
        error,
        serenity::Error::Http(http)
            if http.status_code().is_some_and(|status| matches!(status.as_u16(), 403 | 404))
    )
}

fn log_discord(error: &serenity::Error, what: &str) {
    if gone(error) {
        tracing::debug!(?error, what, "counting effect skipped");
    } else {
        tracing::warn!(?error, what, "counting effect failed");
    }
}

fn log_db(result: Result<()>, what: &str) {
    if let Err(error) = result {
        tracing::warn!(?error, what, "counting effect bookkeeping failed");
    }
}

struct Runner<'a> {
    state: &'a CountingState,
    http: &'a Http,
    pool: &'a PgPool,
    app: i64,
    plan: &'a Plan,
    budget: Budget,
}

impl Runner<'_> {
    const fn channel(&self) -> i64 {
        as_i64(self.plan.channel_id.get())
    }

    const fn user(&self) -> i64 {
        as_i64(self.plan.user_id.get())
    }

    fn has_role(&self, role: i64) -> bool {
        self.plan.member_roles.contains(&RoleId::new(as_u64(role)))
    }

    async fn add_role(&mut self, role: i64) {
        if self.has_role(role) || !self.budget.take("add role") {
            return;
        }
        let plan = self.plan;
        let granted = grant_now(
            self.http,
            self.pool,
            plan.me,
            rule_ref(plan.guild_id, plan.me.slot, ACTION_RULE),
            Give {
                user: plan.user_id,
                role: RoleId::new(as_u64(role)),
                held: Some(&plan.member_roles),
                reason: None,
            },
        )
        .await;
        if let Err(error) = granted {
            log_role_error(&error, "add role");
        }
    }

    async fn remove_role(&mut self, role: i64) {
        if !self.has_role(role) || !self.budget.take("remove role") {
            return;
        }
        let plan = self.plan;
        let stripped = strip_now(
            self.http,
            self.pool,
            rule_ref(plan.guild_id, plan.me.slot, ACTION_RULE),
            plan.user_id,
            RoleId::new(as_u64(role)),
        )
        .await;
        if let Err(error) = stripped {
            log_role_error(&error, "remove role");
        }
    }

    async fn unique_role(&mut self, role: i64) {
        if !self.budget.take("unique role") {
            return;
        }
        log_db(
            settings::set_unique_holder(
                self.pool,
                self.channel(),
                role,
                self.user(),
            )
            .await,
            "unique role",
        );
    }

    async fn pin(&mut self) {
        let Some(message_id) = self.plan.message_id else {
            return;
        };
        if !self.budget.take("pin") {
            return;
        }
        if let Err(error) =
            self.plan.channel_id.pin(self.http, message_id, Some(RULE_REASON)).await
        {
            log_discord(&error, "pin");
        }
    }

    async fn message(&mut self, template: &str) {
        if !self.budget.take("message") {
            return;
        }
        let vars = &self.plan.vars;
        let content = automation::render_template(template, &TemplateVars {
            user_id: self.plan.user_id.get(),
            channel_id: self.plan.channel_id.get(),
            count: &vars.count,
            idx: vars.idx,
            next: &vars.next,
        });
        let builder = CreateMessage::new().content(content).allowed_mentions(
            CreateAllowedMentions::new().users(vec![self.plan.user_id]),
        );
        if let Err(error) =
            self.plan.channel_id.send_message(self.http, builder).await
        {
            log_discord(&error, "message");
        }
    }

    async fn react(&mut self, emoji: &str) {
        let Some(message_id) = self.plan.message_id else {
            return;
        };
        if !self.budget.take("react") {
            return;
        }
        let reaction =
            ReactionType::Unicode(FixedString::from_str_trunc(emoji.trim()));
        if let Err(error) = self
            .plan
            .channel_id
            .create_reaction(self.http, message_id, reaction)
            .await
        {
            log_discord(&error, "react");
        }
    }

    async fn lock(&mut self) {
        if !self.budget.take("lock") {
            return;
        }
        let locked = lock::lock(
            self.http,
            self.plan.guild_id,
            self.plan.channel_id.expect_channel(),
            self.plan.me.user_id,
            RULE_REASON,
        )
        .await;
        if let Err(CountingError::Discord(error)) = &locked {
            log_discord(error, "lock");
        } else if let Err(error) = locked {
            tracing::warn!(?error, "counting lock failed");
        }
    }

    async fn set_count(&mut self, value: i64) {
        let Some((idx, current)) = self.plan.set_count_guard else {
            tracing::debug!("counting set count skipped: no counted verdict");
            return;
        };
        if !self.budget.take("set count") {
            return;
        }
        let channel = self.channel();
        let result = store::set_count_if(
            self.pool,
            as_i64(self.plan.guild_id.get()),
            channel,
            idx,
            current,
            value,
        )
        .await;
        let row = match result {
            Ok(Some(row)) => row,
            Ok(None) => {
                tracing::debug!("counting set count skipped: state moved");
                return;
            },
            Err(error) => {
                tracing::warn!(?error, "counting set count failed");
                return;
            },
        };
        self.state.config.invalidate(channel).await;
        let system = self.plan.system;
        let next = engine::expected(&row.state, row.rules)
            .map_or_else(|| "-".to_owned(), |n| system.format(n));
        let builder = CreateMessage::new()
            .content(format!(
                "🔢 An automation set the count to **{}**. The next number is **{next}**.",
                system.format(row.state.current)
            ))
            .allowed_mentions(CreateAllowedMentions::new());
        if let Err(error) =
            self.plan.channel_id.send_message(self.http, builder).await
        {
            log_discord(&error, "set count notice");
        }
    }

    async fn notify(&self) -> Result<()> {
        let plan = self.plan;
        if plan.notify.is_empty() {
            return Ok(());
        }
        let at: Vec<i64> = plan
            .notify
            .iter()
            .filter(|notification| notification.mode == NotifyMode::At)
            .map(|notification| notification.id)
            .collect();
        let consumed = automation_store::delete_fired_at(self.pool, &at).await?;
        if !consumed.is_empty() {
            self.state.automation.invalidate(self.channel()).await;
        }
        let user = self.user();
        let recipients: Vec<&Notification> = plan
            .notify
            .iter()
            .filter(|notification| match notification.mode {
                NotifyMode::At => consumed.contains(&notification.id),
                NotifyMode::Each => true,
            })
            .filter(|notification| notification.user_id != user)
            .collect();
        if recipients.len() > NOTIFY_FANOUT {
            tracing::debug!(
                skipped = recipients.len().saturating_sub(NOTIFY_FANOUT),
                "counting notification fan-out capped"
            );
        }
        let link = plan.message_id.map_or_else(String::new, |message| {
            format!(
                ": https://discord.com/channels/{}/{}/{message}",
                plan.guild_id, plan.channel_id
            )
        });
        let text = format!(
            "🔔 Count #{} ({}) was reached in <#{}>{link}",
            plan.vars.idx, plan.vars.count, plan.channel_id
        );
        let message = serde_json::to_value(CreateMessage::new().content(text))?;
        let now = Timestamp::now();
        let idx = plan.vars.idx;
        let tasks = recipients
            .into_iter()
            .take(NOTIFY_FANOUT)
            .map(|notification| {
                let payload = DmPayload {
                    user_id: as_u64(notification.user_id),
                    message: message.clone(),
                };
                Ok(NewTask {
                    kind: DM_TASK,
                    key: format!("counting:dm:{:016x}:{idx:016x}", notification.id),
                    run_at: now,
                    payload: serde_json::to_value(payload)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        if !tasks.is_empty() {
            ScheduledTasks::ensure(self.pool, self.app, &tasks).await?;
        }
        Ok(())
    }
}

pub(crate) async fn run(
    state: Arc<CountingState>,
    http: Arc<Http>,
    pool: PgPool,
    caps: Arc<Capabilities>,
    plan: Plan,
) {
    let app = plan.me.application_i64();
    let mut runner = Runner {
        state: &state,
        http: &http,
        pool: &pool,
        app,
        plan: &plan,
        budget: Budget(MAX_PLAN_OPS),
    };
    for &role in &plan.unique_roles {
        runner.unique_role(role).await;
    }
    for rule in &plan.rules {
        match &rule.action {
            Action::AddRole(role) => runner.add_role(*role).await,
            Action::RemoveRole(role) => runner.remove_role(*role).await,
            Action::UniqueRole(role) => runner.unique_role(*role).await,
            Action::Pin => runner.pin().await,
            Action::Message(template) => runner.message(template).await,
            Action::React(emoji) => runner.react(emoji).await,
            Action::Lock => runner.lock().await,
            Action::SetCount(value) => runner.set_count(*value).await,
        }
    }
    if let Some(role) = plan.timeout {
        give_fail_role(
            &http,
            &pool,
            plan.me,
            plan.guild_id,
            plan.user_id,
            &plan.member_roles,
            role,
        )
        .await;
    }
    log_db(runner.notify().await, "notifications");
    if plan.counted {
        log_db(
            stats::notify_counts(
                &pool,
                &caps,
                plan.me.slot,
                plan.guild_id,
                plan.user_id,
            )
            .await,
            "count stat",
        );
    }

    let guild = plan.guild_id.get();
    let channel = plan.channel_id.get();
    if plan.sync {
        log_db(tasks::ensure_sync(&state, &pool, app, guild, channel).await, "sync");
    }
    if plan.topic {
        log_db(
            tasks::ensure_topic(&state, &pool, app, guild, channel).await,
            "topic",
        );
    }
}
