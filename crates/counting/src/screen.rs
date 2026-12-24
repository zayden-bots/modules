use std::sync::Arc;
use std::time::Duration;

use contracts::ActivityCx;
use contracts::activity::emit;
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
use zayden_core::{EventCtx, Identity, as_i64, feature_tier};

use crate::activity::{self, CountMessage};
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
use crate::store::{self, Submission, Verdict};
use crate::system::NumberSystem;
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

    let message_id = msg.id;
    let author = msg.author.id;
    let http = Arc::clone(&cx.ctx.http);

    let held: Vec<RoleId> =
        msg.member.as_ref().map_or_else(Vec::new, |member| member.roles.to_vec());
    let roles: Vec<i64> = held.iter().map(|role| as_i64(role.get())).collect();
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

    let me = cx.me;
    let plan = build_plan(&PlanInput {
        verdict: applied.verdict,
        config: &config,
        automation: &automation,
        pro,
        me,
        guild_id,
        channel_id,
        author,
        message_id: (!delete_user && !queued).then_some(message_id),
        member_roles: &held,
        system,
        content: &msg.content,
    });

    let counted = activity::counted(
        CountMessage {
            guild: guild_id,
            channel: channel_id,
            message: message_id,
            author,
            bot: msg.author.bot(),
        },
        me.slot,
        &applied.verdict,
    );

    let pool = cx.app.db.clone();
    let app_state = Arc::clone(&cx.app);
    let caps = Arc::clone(&cx.caps);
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
        if let Some(role) = fail_role {
            effects::give_fail_role(&http, &pool, me, guild_id, author, &held, role)
                .await;
        }
        if let Some(goal) = goal {
            reach_goal(&state, &http, &pool, channel_id, author, goal).await;
        }
        if let Some(plan) = plan {
            effects::run(state, Arc::clone(&http), pool, Arc::clone(&caps), plan)
                .await;
        }
        if let Some(counted) = counted {
            let activity_cx =
                ActivityCx { http: &http, app: &app_state, caps: &caps };
            emit(&activity_cx, &[counted]).await;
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
    me: Identity,
    guild_id: GuildId,
    channel_id: GenericChannelId,
    author: UserId,
    message_id: Option<MessageId>,
    member_roles: &'a [RoleId],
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
        me: input.me,
        guild_id: input.guild_id,
        channel_id: input.channel_id,
        user_id: input.author,
        message_id: input.message_id,
        member_roles: input.member_roles.to_vec(),
        rules: automation::fired(&input.automation.rules, event, limit)
            .into_iter()
            .cloned()
            .collect(),
        unique_roles: unique.into_iter().collect(),
        timeout,
        notify,
        vars,
        counted: matches!(event, CountEvent::Counted { .. }),
        sync: input.automation.liveboard,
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
