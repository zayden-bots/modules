use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use rand::RngExt;
use serenity::all::{
    ButtonStyle,
    Colour,
    CreateAllowedMentions,
    CreateEmbed,
    CreateMessage,
    EditMessage,
    Message,
    MessageId,
    MessageReference,
    MessageReferenceKind,
};
use zayden_core::{
    EventCtx,
    after_now,
    as_i64,
    button,
    button_row,
    edit_if_present,
};

use crate::counting::{self, ResetReason, Verdict};
use crate::custom_id::ArcadeId;
use crate::error::Result;
use crate::game::Game;
use crate::pie::{PIE_GAP, PIE_TTL_SECS, PieKind, should_spawn};
use crate::scramble::{is_solution, normalize_guess, points};
use crate::state::ArcadeState;
use crate::tasks::{self, PIE_EXPIRE, PieMessage};
use crate::{scores, words};

pub(crate) async fn screen(
    state: &ArcadeState,
    cx: &EventCtx<'_>,
    msg: &Message,
) -> Result<()> {
    let Some(guild_id) = msg.guild_id else {
        return Ok(());
    };
    if msg.author.bot() {
        return Ok(());
    }
    let guild = as_i64(guild_id.get());
    let app = cx.me.application_i64();

    match cx.app.modules.states(guild, app).await {
        Ok(states) if states.get("arcade") == Some(&false) => return Ok(()),
        Ok(_) => {},
        Err(error) => {
            tracing::warn!(?error, %guild_id, "failed to read module state; screening anyway");
        },
    }

    let channel_id = msg.channel_id;
    let message_id = msg.id;
    let author = msg.author.id;
    let channel = channel_id.get();
    let user = as_i64(author.get());
    let http = Arc::clone(&cx.ctx.http);

    if let Some(round) = state.scrambles.current(channel)
        && Timestamp::now() <= round.deadline
        && let Some(guess) = normalize_guess(&msg.content)
        && is_solution(&round.word, &guess, words::scramble())
        && state.scrambles.finish(channel, round.round)
    {
        if let Err(error) =
            tasks::cancel(&cx.app.db, app, &tasks::scramble_key(round.round)).await
        {
            tracing::warn!(?error, "arcade scramble close cancel failed");
        }
        let pts = points(round.word.len());
        if let Err(error) =
            scores::award(&cx.app.db, guild, user, Game::Scramble, pts).await
        {
            tracing::error!(?error, guild, user, "arcade scramble award failed");
        }

        let upper = round.word.to_ascii_uppercase();
        let solved_message = round.message_id;
        tokio::spawn(async move {
            let announced = channel_id
                .send_message(
                    &http,
                    CreateMessage::new()
                        .content(format!(
                            "🎉 <@{author}> unscrambled **{upper}**! (+{pts})"
                        ))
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
            if let Err(error) = announced {
                tracing::debug!(?error, "arcade scramble announcement failed");
            }
            if let Some(solved) = solved_message {
                let embed = CreateEmbed::new()
                    .title("Word Scramble")
                    .description(format!("Solved by <@{author}>: **{upper}**"));
                let edited = edit_if_present(
                    &http,
                    channel_id,
                    MessageId::new(solved),
                    EditMessage::new().embed(embed).components(Vec::new()),
                )
                .await;
                if let Err(error) = edited {
                    tracing::debug!(?error, "arcade scramble edit failed");
                }
            }
        });
        return Ok(());
    }

    let config = state.config.get(&cx.app.db, guild).await?;

    if config.counting_channel_id == Some(as_i64(channel))
        && let Some(n) = counting::parse_count(&msg.content)
    {
        let verdict =
            counting::apply(&cx.app.db, guild, as_i64(channel), user, n).await?;
        let reaction = match verdict {
            Some(Verdict::Counted { .. }) => Some('✅'),
            Some(Verdict::WrongStart | Verdict::Reset { .. }) => Some('❌'),
            None => None,
        };
        let notice = if let Some(Verdict::Reset { reached, reason, next }) = verdict
        {
            let why = match reason {
                ResetReason::WrongNumber { expected } => {
                    format!("The next number was {expected}.")
                },
                ResetReason::DoubleCount => {
                    "You can't count twice in a row.".to_owned()
                },
            };
            Some(format!(
                "💥 <@{author}> broke the count at **{reached}**. {why} Best: **{}**. Start again from **1**.",
                next.best
            ))
        } else {
            None
        };
        tokio::spawn(async move {
            if let Some(emoji) = reaction
                && let Err(error) =
                    channel_id.create_reaction(&http, message_id, emoji).await
            {
                tracing::debug!(?error, "arcade counting reaction failed");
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
                    tracing::debug!(?error, "arcade counting notice failed");
                }
            }
        });
        return Ok(());
    }

    if !config.pie_channel_ids.contains(&as_i64(channel)) {
        return Ok(());
    }
    let (roll, kind_roll) = {
        let mut rng = rand::rng();
        (rng.random_range(0..100_u8), rng.random_range(0..100_u8))
    };
    if !should_spawn(config.pie_rate, roll)
        || state.pie_gap.try_acquire(channel, PIE_GAP).is_err()
    {
        return Ok(());
    }

    let kind = PieKind::from_roll(kind_roll);
    let spawned = Timestamp::now().as_second();
    let embed = CreateEmbed::new()
        .title(format!("{} A {} appeared!", kind.emoji(), kind.name()))
        .description(format!(
            "First to click **Catch** gets **{}** point(s). It goes cold <t:{}:R>.",
            kind.points(),
            spawned + PIE_TTL_SECS
        ))
        .colour(Colour::GOLD);
    let catch =
        button(ArcadeId::Pie { kind, spawned }, "Catch", ButtonStyle::Success);
    let pool = cx.app.db.clone();
    tokio::spawn(async move {
        let sent = channel_id
            .send_message(
                &http,
                CreateMessage::new()
                    .embed(embed)
                    .components(vec![button_row(vec![catch])]),
            )
            .await;
        let sent = match sent {
            Ok(sent) => sent,
            Err(error) => {
                tracing::warn!(?error, "arcade pie send failed");
                return;
            },
        };
        let payload = PieMessage { channel_id: channel, message_id: sent.id.get() };
        let payload = match serde_json::to_value(payload) {
            Ok(payload) => payload,
            Err(error) => {
                tracing::warn!(?error, "arcade pie payload failed");
                return;
            },
        };
        let scheduled = tasks::schedule(
            &pool,
            app,
            PIE_EXPIRE,
            tasks::pie_key(sent.id.get()),
            payload,
            after_now(SignedDuration::from_secs(PIE_TTL_SECS)),
        )
        .await;
        if let Err(error) = scheduled {
            tracing::warn!(?error, "arcade pie expire schedule failed");
        }
    });
    Ok(())
}
