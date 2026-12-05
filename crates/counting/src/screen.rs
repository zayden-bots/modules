use std::sync::Arc;

use jiff::SignedDuration;
use serenity::all::{
    CreateAllowedMentions,
    CreateMessage,
    GuildId,
    Message,
    MessageReference,
    MessageReferenceKind,
    ReactionType,
    RoleId,
};
use serenity::small_fixed_array::FixedString;
use zayden_core::{EventCtx, after_now, as_i64, as_u64};

use crate::attempt::{self, Attempt};
use crate::engine::{FailReason, SaveSource, format_saves};
use crate::error::Result;
use crate::state::CountingState;
use crate::store::{self, FailRole, Verdict};
use crate::tasks::{self, FailRolePayload};

fn why(reason: FailReason) -> String {
    match reason {
        FailReason::WrongNumber { expected } => {
            format!("The next number was {expected}.")
        },
        FailReason::DoubleCount => "You can't count twice in a row.".to_owned(),
    }
}

fn reaction(emoji: &'static str) -> ReactionType {
    ReactionType::Unicode(FixedString::from_static_trunc(emoji))
}

pub(crate) async fn counting_enabled(cx: &EventCtx<'_>, guild_id: GuildId) -> bool {
    let guild = as_i64(guild_id.get());
    let app = cx.me.application_i64();
    match cx.app.modules.states(guild, app).await {
        Ok(states) => states.get("counting") != Some(&false),
        Err(error) => {
            tracing::warn!(?error, %guild_id, "failed to read module state; screening anyway");
            true
        },
    }
}

pub(crate) async fn screen(
    state: &CountingState,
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

    let evaluated =
        match attempt::classify(&msg.content, config.talking, config.math) {
            Attempt::Ignore => return Ok(()),
            Attempt::Error(_) => {
                tokio::spawn(async move {
                    if let Err(error) = channel_id
                        .create_reaction(&http, message_id, reaction("❓"))
                        .await
                    {
                        tracing::debug!(?error, "counting reaction failed");
                    }
                });
                return Ok(());
            },
            Attempt::Value(evaluated) => evaluated,
        };

    let Some(applied) = store::apply(
        &cx.app.db,
        channel,
        as_i64(author.get()),
        as_i64(message_id.get()),
        evaluated.value,
    )
    .await?
    else {
        state.config.invalidate(channel).await;
        return Ok(());
    };

    let mut reactions = Vec::new();
    let mut notice = None;
    let mut fail_role = None;
    match applied.verdict {
        Verdict::Counted { new_record, .. } => {
            reactions.push("✅");
            if evaluated.used_math {
                reactions.push("🧮");
            }
            if new_record {
                reactions.push("🎉");
            }
        },
        Verdict::Saved { source, reason, quarters_left, next } => {
            reactions.push("☑️");
            let kind = match source {
                SaveSource::Personal => "personal",
                SaveSource::Guild => "server",
            };
            notice = Some(format!(
                "☑️ <@{author}> {} A {kind} save was used ({} left). The next number is still **{next}**.",
                why(reason),
                format_saves(quarters_left)
            ));
        },
        Verdict::Failed { reason, reached, best, restart, fail_role: role } => {
            reactions.push("❌");
            notice = Some(format!(
                "💥 <@{author}> ruined the count at **{reached}**. {} Best: **{best}**. Start again from **{restart}**.",
                why(reason)
            ));
            fail_role = role.filter(|role| role.role_id > 0);
        },
        Verdict::WrongStart { .. } => reactions.push("❌"),
    }

    let pool = cx.app.db.clone();
    tokio::spawn(async move {
        for emoji in reactions {
            if let Err(error) =
                channel_id.create_reaction(&http, message_id, reaction(emoji)).await
            {
                tracing::debug!(?error, "counting reaction failed");
            }
        }
        if let Some(content) = notice {
            let sent = channel_id
                .send_message(
                    &http,
                    CreateMessage::new()
                        .content(content)
                        .reference_message(
                            MessageReference::new(
                                MessageReferenceKind::Default,
                                channel_id,
                            )
                            .message_id(message_id),
                        )
                        .allowed_mentions(CreateAllowedMentions::new()),
                )
                .await;
            if let Err(error) = sent {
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
    });
    Ok(())
}
