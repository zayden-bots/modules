use std::sync::Arc;

use contracts::QuestionSource;
use contracts::trivia::{Ask, QuestionFormat, SourceInfo, SourcedQuestion};
use serenity::all::{GuildId, Http};
use tracing::error;
use zayden_app::applications::Slot;
use zayden_app::state::AppState;
use zayden_core::limits::autocomplete::CHOICES;
use zayden_core::{Capabilities, Scope, as_i64};

use super::{Question, store};
use crate::error::{PartyError, Result, RoundError};
use crate::kind::PromptKind;
use crate::prompt::{NewPrompt, Trivia};

const RECENT_KEYS: i64 = 50;

/// Party's own deck, which is always there.
pub static PARTY: SourceInfo = SourceInfo { key: "party", label: "Party questions" };

#[derive(Clone)]
pub enum Origin {
    Party,
    Outside(Arc<dyn QuestionSource>),
}

impl Origin {
    #[must_use]
    pub fn key(&self) -> &'static str {
        match self {
            Self::Party => PARTY.key,
            Self::Outside(source) => source.info().key,
        }
    }
}

async fn outside(
    caps: &Capabilities,
    guild: GuildId,
    slot: Slot,
) -> impl Iterator<Item = Arc<dyn QuestionSource>> {
    caps.all::<dyn QuestionSource>(Scope::new(Some(guild), slot))
        .await
        .into_iter()
        .map(|(_, source)| source)
}

/// What the `source` option offers for the text typed so far.
pub async fn suggest(
    caps: &Capabilities,
    guild: GuildId,
    slot: Slot,
    typed: &str,
) -> Vec<&'static SourceInfo> {
    let typed = typed.trim().to_lowercase();
    std::iter::once(&PARTY)
        .chain(outside(caps, guild, slot).await.map(|source| source.info()))
        .filter(|info| {
            info.label.to_lowercase().contains(&typed) || info.key.contains(&typed)
        })
        .take(CHOICES)
        .collect()
}

/// An unknown source and one that is switched off give the same error.
pub async fn find(
    caps: &Capabilities,
    guild: GuildId,
    slot: Slot,
    key: &str,
) -> Result<Origin> {
    if key == PARTY.key {
        return Ok(Origin::Party);
    }
    outside(caps, guild, slot)
        .await
        .find(|source| source.info().key == key)
        .map(Origin::Outside)
        .ok_or_else(|| RoundError::SourceUnavailable.into())
}

/// Holds a sourced question to the same limits as party's own.
pub fn convert(sourced: SourcedQuestion) -> Result<Question> {
    if sourced.key.trim().is_empty() {
        return Err(PartyError::InvalidTrivia);
    }
    let format = match sourced.format {
        QuestionFormat::Choice { choices, answer } => {
            Trivia::Choice { choices, answer }
        },
        QuestionFormat::Open { accepted } => Trivia::Open { accepted },
    };
    let valid = NewPrompt { body: sourced.body, trivia: Some(format) }
        .validated(PromptKind::Trivia)?;
    Ok(Question {
        prompt_id: None,
        source_key: Some(sourced.key),
        body: valid.body,
        format: valid.trivia.ok_or(PartyError::InvalidTrivia)?,
    })
}

/// Asks an outside source for a question the guild hasn't had lately.
pub async fn question(
    source: &dyn QuestionSource,
    app: &AppState,
    http: &Http,
    guild: GuildId,
    slot: Slot,
) -> Result<Question> {
    let recent =
        store::recent_source_keys(&app.db, as_i64(guild.get()), slot, RECENT_KEYS)
            .await?;
    let ask = Ask { app, http, guild, slot, recent: &recent };
    let key = source.info().key;

    let sourced = match source.question(&ask).await {
        Ok(Some(sourced)) => sourced,
        Ok(None) => return Err(RoundError::SourceEmpty.into()),
        Err(error) => {
            error!(source = key, %error, guild_id = %guild, "trivia source failed");
            return Err(RoundError::SourceFailed.into());
        },
    };

    let asked = sourced.key.clone();
    convert(sourced).map_err(|error| {
        error!(source = key, %error, question = asked, "malformed trivia question");
        RoundError::SourceFailed.into()
    })
}
