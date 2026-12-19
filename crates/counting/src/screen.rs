use std::sync::Arc;
use std::time::Duration;

use jiff::SignedDuration;
use serenity::all::{
    CreateAllowedMentions,
    CreateAttachment,
    CreateMessage,
    GenericChannelId,
    GuildId,
    Http,
    Message,
    MessageId,
    MessageReference,
    MessageReferenceKind,
    ReactionType,
    RoleId,
    UserId,
};
use serenity::small_fixed_array::FixedString;
use sqlx::PgPool;
use tokio::sync::Mutex;
use zayden_app::entitlement::{Feature, Tier};
use zayden_app::state::AppState;
use zayden_core::{EventCtx, Identity, after_now, as_i64, as_u64, feature_tier};

use crate::attempt::{self, Attempt};
use crate::automation::{self, CountEvent, FREE_RULES, PRO_RULES};
use crate::automation_store::Automation;
use crate::effects::{self, OwnedVars, Plan};
use crate::engine::{self, FailReason, SaveSource, format_saves};
use crate::error::Result;
use crate::milestone::milestone;
use crate::render;
use crate::settings::{self, ChannelConfig};
use crate::state::CountingState;
use crate::store::{self, FailRole, Submission, Verdict};
use crate::system::NumberSystem;
use crate::tasks::{self, FailRolePayload};
use crate::webhook::{self, RepostJob};

const ECHO_TIMEOUT: Duration = Duration::from_secs(2);

fn why(reason: FailReason, system: NumberSystem) -> String {
    match reason {
        FailReason::WrongNumber { expected } => {
            format!("The next number was {}.", system.format(expected))
        },
        FailReason::DoubleCount => "You can't count twice in a row.".to_owned(),
    }
}

fn reaction(emoji: &'static str) -> ReactionType {
    ReactionType::Unicode(FixedString::from_static_trunc(emoji))
}

pub(crate) async fn react(
    http: &Http,
    channel_id: GenericChannelId,
    message_id: MessageId,
    emoji: &'static str,
) {
    if let Err(error) =
        channel_id.create_reaction(http, message_id, reaction(emoji)).await
    {
        tracing::debug!(?error, "counting reaction failed");
    }
}

pub(crate) async fn render_echo(latex: &str) -> Option<Vec<u8>> {
    match tokio::time::timeout(ECHO_TIMEOUT, render::render_math(latex)).await {
        Ok(Ok(png)) => Some(png),
        Ok(Err(error)) => {
            tracing::debug!(?error, "counting math render failed");
            None
        },
        Err(_elapsed) => {
            tracing::debug!("counting math render timed out");
            None
        },
    }
}

pub(crate) async fn reply_png(
    http: &Http,
    channel_id: GenericChannelId,
    message_id: MessageId,
    png: Vec<u8>,
) {
    let builder = CreateMessage::new()
        .add_file(CreateAttachment::bytes(png, "count.png"))
        .allowed_mentions(CreateAllowedMentions::new())
        .reference_message(
            MessageReference::new(MessageReferenceKind::Default, channel_id)
                .message_id(message_id),
        );
    if let Err(error) = channel_id.send_message(http, builder).await {
        tracing::debug!(?error, "counting math echo failed");
    }
}

async fn delete(http: &Http, channel_id: GenericChannelId, message_id: MessageId) {
    if let Err(error) = http.delete_message(channel_id, message_id).await {
        tracing::debug!(status = ?webhook::status(&error), "counting delete failed");
    }
}

async fn is_pro(
    state: &CountingState,
    cx: &EventCtx<'_>,
    guild_id: GuildId,
) -> bool {
    if let Some(pro) = state.pro.get(&guild_id.get()).await {
        return pro;
    }
    let tier = feature_tier(
        &cx.ctx.http,
        &cx.app.entitlements,
        Feature::Counting,
        cx.me.user_id,
        Some(guild_id),
    )
    .await;
    let pro = tier >= Tier::Pro;
    state.pro.insert(guild_id.get(), pro).await;
    pro
}

pub(crate) async fn counting_enabled(cx: &EventCtx<'_>, guild_id: GuildId) -> bool {
    module_on(&cx.app, cx.me, guild_id, "counting", true).await
}

pub(crate) async fn module_on(
    app_state: &AppState,
    me: Identity,
    guild_id: GuildId,
    module: &str,
    fail_open: bool,
) -> bool {
    let guild = as_i64(guild_id.get());
    match app_state.modules.states(guild, me.slot).await {
        Ok(states) => states.get(module) != Some(&false),
        Err(error) => {
            tracing::warn!(?error, %guild_id, module, "failed to read module state");
            fail_open
        },
    }
}

pub(crate) async fn screen(
    state: &Arc<CountingState>,
    cx: &EventCtx<'_>,
    msg: &Message,
) -> Result<()> {
    let Some(guild_id) = msg.guild_id else {
        return Ok(());
    };
    if msg.webhook_id.is_some() || msg.author.id == cx.me.user_id {
        return Ok(());
    }

    let channel_id = msg.channel_id;
    let channel = as_i64(channel_id.get());
    let Some(config) = state.config.get(&cx.app.db, channel).await? else {
        return Ok(());
    };
    if msg.author.bot() && config.ignore_bots {
        return Ok(());
    }

    if !counting_enabled(cx, guild_id).await {
        return Ok(());
    }
    let app = cx.me.application_i64();

    let message_id = msg.id;
    let author = msg.author.id;
    let http = Arc::clone(&cx.ctx.http);

    let roles: Vec<i64> = msg.member.as_ref().map_or_else(Vec::new, |member| {
        member.roles.iter().map(|role| as_i64(role.get())).collect()
    });
    if engine::is_bypass(&msg.content, &roles, &config.bypass_role_ids) {
        return Ok(());
    }

    let patterns = match state.filters.get(&cx.app.db, channel).await {
        Ok(patterns) => patterns,
        Err(error) => {
            tracing::warn!(?error, "counting filter load failed");
            Arc::default()
        },
    };
    if patterns.iter().any(|pattern| pattern.is_match(&msg.content)) {
        tokio::spawn(async move {
            delete(&http, channel_id, message_id).await;
        });
        return Ok(());
    }

    let (value, alt, lenient, expr) = match attempt::classify(
        &msg.content,
        config.system,
        config.talking,
        config.math,
    ) {
        Attempt::Ignore => {
            if config.delete_wrong {
                tokio::spawn(async move {
                    delete(&http, channel_id, message_id).await;
                });
            }
            return Ok(());
        },
        Attempt::Error(_) => {
            let delete_wrong = config.delete_wrong;
            tokio::spawn(async move {
                if delete_wrong {
                    delete(&http, channel_id, message_id).await;
                } else {
                    react(&http, channel_id, message_id, "❓").await;
                }
            });
            return Ok(());
        },
        Attempt::Value(evaluated) => (evaluated.value, None, false, evaluated.expr),
        Attempt::Either { literal, factorial } => {
            (literal, Some(factorial), false, None)
        },
        Attempt::Guess(value) => (value, None, true, None),
    };

    let pro = is_pro(state, cx, guild_id).await;
    let webhook_mode = config.webhook && pro;
    let render_math =
        config.render_math && config.system == NumberSystem::Decimal && pro;
    let _order_guard = if webhook_mode {
        let lock = state.apply_locks.get_with(channel, || Arc::new(Mutex::new(())));
        Some(lock.lock_owned().await)
    } else {
        None
    };

    let submission = Submission {
        user_id: as_i64(author.get()),
        message_id: as_i64(message_id.get()),
        value,
        alt: alt.as_ref().map(|a| a.value),
        lenient,
        system: config.system,
        pro,
    };
    let Some(applied) = store::apply(&cx.app.db, channel, submission).await? else {
        state.config.invalidate(channel).await;
        return Ok(());
    };

    if applied.system != config.system {
        state.config.invalidate(channel).await;
        return Ok(());
    }
    let system = applied.system;
    let automation = if matches!(
        applied.verdict,
        Verdict::Counted { .. } | Verdict::Completed { .. } | Verdict::Failed { .. }
    ) {
        match state.automation.get(&cx.app.db, channel).await {
            Ok(automation) => automation,
            Err(error) => {
                tracing::warn!(?error, "counting automation load failed");
                Arc::default()
            },
        }
    } else {
        Arc::default()
    };
    let fmt = |n: i64| system.format(n);
    let mut queued = false;
    let mut reactions = Vec::new();
    let mut notice = None;
    let mut fail_role = None;
    let mut delete_user = false;
    let mut echo: Option<String> = None;
    match applied.verdict {
        Verdict::Counted { value, new_record, .. } => {
            let expr = match alt {
                Some(alt) if alt.value == value => alt.expr,
                _ => expr,
            };
            let latex = expr.filter(|_| render_math).map(|e| e.to_latex(value));
            queued = webhook_mode
                && webhook::enqueue(
                    state,
                    &http,
                    &cx.app.db,
                    RepostJob::new(msg, fmt(value), new_record, latex.clone()),
                );
            if !queued {
                reactions.push("✅");
                if new_record {
                    reactions.push("🎉");
                }
                echo = latex;
            }
        },
        Verdict::Completed { value, reached, restart, new_record, .. } => {
            reactions.push("✅");
            if new_record {
                reactions.push("🎉");
            }
            notice = Some(format!(
                "🏁 <@{author}> finished the sequence at **{}** after {reached} counts! Start again from **{}**.",
                fmt(value),
                fmt(restart)
            ));
        },
        Verdict::Ignored => delete_user = config.delete_wrong,
        Verdict::Saved { source, reason, quarters_left, next } => {
            delete_user = config.delete_wrong;
            reactions.push("☑️");
            let kind = match source {
                SaveSource::Personal => "personal",
                SaveSource::Guild => "server",
            };
            notice = Some(format!(
                "☑️ <@{author}> {} A {kind} save was used ({} left). The next number is still **{}**.",
                why(reason, system),
                format_saves(quarters_left),
                fmt(next)
            ));
        },
        Verdict::Failed {
            reason,
            last_value,
            best,
            restart,
            checkpoint,
            fail_role: role,
            ..
        } => {
            delete_user = config.delete_wrong;
            reactions.push("❌");
            notice = Some(if checkpoint {
                format!(
                    "💥 <@{author}> ruined the count at **{}**. {} Back to the last checkpoint: the next number is **{}**.",
                    fmt(last_value),
                    why(reason, system),
                    fmt(restart)
                )
            } else {
                format!(
                    "💥 <@{author}> ruined the count at **{}**. {} Best: **{best}**. Start again from **{}**.",
                    fmt(last_value),
                    why(reason, system),
                    fmt(restart)
                )
            });
            fail_role = role.filter(|role| role.role_id > 0);
        },
        Verdict::WrongStart { .. } => {
            delete_user = config.delete_wrong;
            reactions.push("❌");
        },
        Verdict::Cooldown { .. } => {
            delete_user = config.delete_wrong;
            reactions.push("⏳");
        },
    }
    if delete_user {
        reactions.clear();
    }

    let celebrate = config.easter_eggs
        && system == NumberSystem::Decimal
        && !delete_user
        && !queued;
    let goal = match applied.verdict {
        Verdict::Counted { value, idx, .. }
        | Verdict::Completed { value, reached: idx, .. } => {
            if celebrate && let Some(emoji) = milestone(value) {
                reactions.push(emoji);
            }
            config.goal.filter(|&goal| goal == idx)
        },
        Verdict::Saved { .. }
        | Verdict::Failed { .. }
        | Verdict::WrongStart { .. }
        | Verdict::Cooldown { .. }
        | Verdict::Ignored => None,
    };

    let plan = build_plan(&PlanInput {
        verdict: applied.verdict,
        config: &config,
        automation: &automation,
        pro,
        guild_id,
        channel_id,
        author,
        bot_user: cx.me.user_id,
        message_id: (!delete_user && !queued).then_some(message_id),
        member_roles: roles,
        system,
        content: &msg.content,
    });

    let pool = cx.app.db.clone();
    let state = Arc::clone(state);
    tokio::spawn(async move {
        if delete_user {
            delete(&http, channel_id, message_id).await;
        }
        for emoji in reactions {
            react(&http, channel_id, message_id, emoji).await;
        }
        if let Some(latex) = echo
            && let Some(png) = render_echo(&latex).await
        {
            reply_png(&http, channel_id, message_id, png).await;
        }
        if let Some(content) = notice {
            let mut builder = CreateMessage::new()
                .content(content)
                .allowed_mentions(CreateAllowedMentions::new());
            if !delete_user {
                builder = builder.reference_message(
                    MessageReference::new(MessageReferenceKind::Default, channel_id)
                        .message_id(message_id),
                );
            }
            if let Err(error) = channel_id.send_message(&http, builder).await {
                tracing::debug!(?error, "counting notice failed");
            }
        }
        if let Some(FailRole { role_id, secs }) = fail_role {
            let role = RoleId::new(as_u64(role_id));
            if let Err(error) = http
                .add_member_role(guild_id, author, role, Some("Ruined the count"))
                .await
            {
                tracing::warn!(?error, "counting fail role add failed");
            }
            if secs > 0 {
                let payload = FailRolePayload {
                    guild_id: guild_id.get(),
                    user_id: author.get(),
                    role_id: role.get(),
                };
                let scheduled = tasks::schedule(
                    &pool,
                    app,
                    payload,
                    after_now(SignedDuration::from_secs(i64::from(secs))),
                )
                .await;
                if let Err(error) = scheduled {
                    tracing::warn!(?error, "counting fail role schedule failed");
                }
            }
        }
        if let Some(goal) = goal {
            reach_goal(&state, &http, &pool, channel_id, author, goal).await;
        }
        if let Some(plan) = plan {
            effects::run(state, http, pool, app, plan).await;
        }
    });
    Ok(())
}

async fn reach_goal(
    state: &CountingState,
    http: &Http,
    pool: &PgPool,
    channel_id: GenericChannelId,
    author: UserId,
    goal: i64,
) {
    let channel = as_i64(channel_id.get());
    match settings::clear_goal_if(pool, channel, goal).await {
        Ok(true) => {
            let builder = CreateMessage::new()
                .content(format!(
                    "🎯 Goal reached! Count #{goal} hit by <@{author}>."
                ))
                .allowed_mentions(CreateAllowedMentions::new());
            if let Err(error) = channel_id.send_message(http, builder).await {
                tracing::debug!(?error, "counting goal notice failed");
            }
            state.config.invalidate(channel).await;
        },
        Ok(false) => {},
        Err(error) => tracing::warn!(?error, "counting goal clear failed"),
    }
}

struct PlanInput<'a> {
    verdict: Verdict,
    config: &'a ChannelConfig,
    automation: &'a Automation,
    pro: bool,
    guild_id: GuildId,
    channel_id: GenericChannelId,
    author: UserId,
    bot_user: UserId,
    message_id: Option<MessageId>,
    member_roles: Vec<i64>,
    system: NumberSystem,
    content: &'a str,
}

fn build_plan(input: &PlanInput<'_>) -> Option<Plan> {
    let fmt = |n: i64| input.system.format(n);
    let (event, vars, unique, timeout) = match input.verdict {
        Verdict::Counted { value, idx, next, user_correct, .. } => (
            CountEvent::Counted { idx, user_correct, content: input.content },
            OwnedVars { count: fmt(value), idx, next: fmt(next) },
            input.config.last_counter_role_id,
            None,
        ),
        Verdict::Completed { value, reached, restart, user_correct, .. } => (
            CountEvent::Counted {
                idx: reached,
                user_correct,
                content: input.content,
            },
            OwnedVars { count: fmt(value), idx: reached, next: fmt(restart) },
            input.config.last_counter_role_id,
            None,
        ),
        Verdict::Failed { reached, last_value, restart, timeout, .. } => (
            CountEvent::Failed,
            OwnedVars { count: fmt(last_value), idx: reached, next: fmt(restart) },
            input.config.ruiner_role_id,
            timeout.filter(|role| role.role_id > 0),
        ),
        Verdict::Saved { .. }
        | Verdict::WrongStart { .. }
        | Verdict::Cooldown { .. }
        | Verdict::Ignored => return None,
    };
    let limit = if input.pro { PRO_RULES } else { FREE_RULES };
    let notify = match event {
        CountEvent::Counted { idx, .. } => input
            .automation
            .notifications
            .iter()
            .filter(|notification| automation::is_due(notification, idx))
            .copied()
            .collect(),
        CountEvent::Failed => Vec::new(),
    };
    Some(Plan {
        guild_id: input.guild_id,
        channel_id: input.channel_id,
        user_id: input.author,
        bot_user: input.bot_user,
        message_id: input.message_id,
        member_roles: input.member_roles.clone(),
        rules: automation::fired(&input.automation.rules, event, limit)
            .into_iter()
            .cloned()
            .collect(),
        unique_roles: unique.into_iter().collect(),
        timeout,
        notify,
        vars,
        sync: input.automation.liveboard || input.automation.position_roles,
        topic: input.config.topic,
        set_count_guard: match input.verdict {
            Verdict::Counted { value, idx, .. } => Some((idx, value)),
            Verdict::Completed { .. }
            | Verdict::Saved { .. }
            | Verdict::Failed { .. }
            | Verdict::WrongStart { .. }
            | Verdict::Cooldown { .. }
            | Verdict::Ignored => None,
        },
        system: input.system,
    })
}
