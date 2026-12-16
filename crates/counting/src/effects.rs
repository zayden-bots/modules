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
use zayden_app::tasks::{NewTask, ScheduledTasks};
use zayden_core::{DM_TASK, DmPayload, after_now, as_i64, as_u64};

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
use crate::{automation_store, engine, holders, lock};

const RULE_REASON: &str = "Counting rule";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnedVars {
    pub count: String,
    pub idx: i64,
    pub next: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub guild_id: GuildId,
    pub channel_id: GenericChannelId,
    pub user_id: UserId,
    pub bot_user: UserId,
    pub message_id: Option<MessageId>,
    pub member_roles: Vec<i64>,
    pub rules: Vec<Rule>,
    pub unique_roles: Vec<i64>,
    pub timeout: Option<FailRole>,
    pub notify: Vec<Notification>,
    pub vars: OwnedVars,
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
        self.plan.member_roles.contains(&role)
    }

    async fn add_role(&mut self, role: i64) {
        if self.has_role(role) || !self.budget.take("add role") {
            return;
        }
        let role_id = RoleId::new(as_u64(role));
        if let Err(error) = self
            .http
            .add_member_role(
                self.plan.guild_id,
                self.plan.user_id,
                role_id,
                Some(RULE_REASON),
            )
            .await
        {
            log_discord(&error, "add role");
        }
    }

    async fn remove_role(&mut self, role: i64) {
        if !self.has_role(role) || !self.budget.take("remove role") {
            return;
        }
        let role_id = RoleId::new(as_u64(role));
        if let Err(error) = self
            .http
            .remove_member_role(
                self.plan.guild_id,
                self.plan.user_id,
                role_id,
                Some(RULE_REASON),
            )
            .await
        {
            log_discord(&error, "remove role");
        }
    }

    async fn unique_role(&mut self, role: i64) {
        let (channel, user) = (self.channel(), self.user());
        let previous =
            match holders::swap_unique(self.pool, channel, role, user).await {
                Ok(previous) => previous,
                Err(error) => {
                    tracing::warn!(?error, "counting unique role swap failed");
                    return;
                },
            };
        let has = self.has_role(role);
        if previous.is_empty() && has {
            return;
        }
        let role_id = RoleId::new(as_u64(role));
        for holder in previous {
            if !self.budget.take("unique role removal") {
                log_db(
                    holders::restore_holder(self.pool, channel, role, holder).await,
                    "restore holder",
                );
                continue;
            }
            let removed = self
                .http
                .remove_member_role(
                    self.plan.guild_id,
                    UserId::new(as_u64(holder)),
                    role_id,
                    Some(RULE_REASON),
                )
                .await;
            if let Err(error) = removed {
                log_discord(&error, "unique role removal");
                if !gone(&error) {
                    log_db(
                        holders::restore_holder(self.pool, channel, role, holder)
                            .await,
                        "restore holder",
                    );
                }
            }
        }
        if has {
            return;
        }
        if !self.budget.take("unique role add") {
            log_db(
                holders::remove_holder(self.pool, channel, role, user).await,
                "drop holder",
            );
            return;
        }
        let added = self
            .http
            .add_member_role(
                self.plan.guild_id,
                self.plan.user_id,
                role_id,
                Some(RULE_REASON),
            )
            .await;
        match added {
            Ok(()) => self.heal(role, role_id).await,
            Err(error) => {
                log_discord(&error, "unique role add");
                if !gone(&error) {
                    log_db(
                        holders::remove_holder(self.pool, channel, role, user).await,
                        "drop holder",
                    );
                }
            },
        }
    }

    async fn heal(&self, role: i64, role_id: RoleId) {
        match holders::is_holder(self.pool, self.channel(), role, self.user()).await
        {
            Ok(true) => {},
            Ok(false) => {
                if let Err(error) = self
                    .http
                    .remove_member_role(
                        self.plan.guild_id,
                        self.plan.user_id,
                        role_id,
                        Some(RULE_REASON),
                    )
                    .await
                {
                    log_discord(&error, "unique role heal");
                }
            },
            Err(error) => tracing::warn!(?error, "counting holder check failed"),
        }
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
            self.plan.bot_user,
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

    async fn timeout(&self, role: FailRole) {
        let role_id = RoleId::new(as_u64(role.role_id));
        if let Err(error) = self
            .http
            .add_member_role(
                self.plan.guild_id,
                self.plan.user_id,
                role_id,
                Some("Too many ruined counts"),
            )
            .await
        {
            log_discord(&error, "timeout role");
            return;
        }
        let payload = FailRolePayload {
            guild_id: self.plan.guild_id.get(),
            user_id: self.plan.user_id.get(),
            role_id: role_id.get(),
        };
        let run_at = after_now(SignedDuration::from_secs(i64::from(role.secs)));
        log_db(
            tasks::schedule(self.pool, self.app, payload, run_at).await,
            "timeout role expiry",
        );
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
    app: i64,
    plan: Plan,
) {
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
        runner.timeout(role).await;
    }
    log_db(runner.notify().await, "notifications");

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
