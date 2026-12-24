use std::sync::Arc;

use contracts::{ActivityCx, activity};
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

use crate::activity::game_won;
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

    match cx.app.modules.states(guild, cx.me.slot).await {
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
        let won = match scores::award(
            &cx.app.db,
            &cx.caps,
            cx.me.slot,
            guild,
            user,
            Game::Scramble,
            pts,
        )
        .await
        {
            // A round solved before its message id was stored is named by the
            // round.
            Ok(()) => Some(game_won(
                guild_id,
                cx.me.slot,
                author,
                channel_id,
                round.message_id.unwrap_or(round.round),
            )),
            Err(error) => {
                tracing::error!(?error, guild, user, "arcade scramble award failed");
                None
            },
        };

        let upper = round.word.to_ascii_uppercase();
        let solved_message = round.message_id;
        let app_state = Arc::clone(&cx.app);
        let caps = Arc::clone(&cx.caps);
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
            if let Some(won) = won {
                let activity_cx =
                    ActivityCx { http: &http, app: &app_state, caps: &caps };
                activity::emit(&activity_cx, &[won]).await;
            }
        });
        return Ok(());
    }

    let config = state.config.get(&cx.app.db, guild).await?;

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
