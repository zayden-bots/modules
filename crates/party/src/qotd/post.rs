use jiff::civil::Date;
use serenity::all::{
    AutoArchiveDuration,
    ChannelId,
    CreateEmbedFooter,
    CreateMessage,
    CreateThread,
};
use serenity::http::Http;
use sqlx::PgPool;
use zayden_core::as_u64;

use crate::error::{PartyError, Result};
use crate::kind::PromptKind;
use crate::settings::PartySettings;
use crate::state::PartyState;
use crate::{draw, games};

pub(crate) async fn post(
    http: &Http,
    state: &PartyState,
    pool: &PgPool,
    settings: &PartySettings,
    today: Date,
) -> Result<()> {
    let channel = settings
        .qotd_channel_id
        .filter(|id| *id > 0)
        .ok_or(PartyError::QotdNotSetUp)?;
    let channel = ChannelId::new(as_u64(channel));

    let prompt = draw::draw(
        state,
        pool,
        settings.guild_id,
        settings.application_id,
        PromptKind::Qotd,
    )
    .await?;

    let embed = games::base_embed(state, state.voice.qotd_title)
        .description(prompt.body)
        .footer(CreateEmbedFooter::new(today.to_string()));
    let message = channel
        .widen()
        .send_message(http, CreateMessage::new().embed(embed))
        .await?;

    let thread = channel
        .create_thread_from_message(
            http,
            message.id,
            CreateThread::new(format!("{} · {today}", state.voice.qotd_thread))
                .auto_archive_duration(AutoArchiveDuration::OneDay),
        )
        .await;
    if let Err(error) = thread {
        tracing::warn!(
            ?error,
            guild_id = settings.guild_id,
            "qotd answers thread failed"
        );
    }
    Ok(())
}
