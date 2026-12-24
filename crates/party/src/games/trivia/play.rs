use jiff::SignedDuration;
use serenity::all::{
    AutocompleteChoice,
    CreateAutocompleteResponse,
    CreateInteractionResponse,
    GuildId,
    Http,
    Permissions,
    ResolvedOption,
};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::state::AppState;
use zayden_core::{
    AutocompleteCtx,
    InvocationCtx,
    StaffLevel,
    after_now,
    as_i64,
    is_staff,
    optional_option,
    parse_options,
};

use super::render::render_question;
use crate::error::{PartyError, Result};
use crate::games::post;
use crate::kind::PromptKind;
use crate::prompt::Trivia;
use crate::state::PartyState;
use crate::trivia::question::parse_custom;
use crate::trivia::source::{self, Origin};
use crate::trivia::store::NewSession;
use crate::trivia::{Question, Round, store};
use crate::{draw, tasks};

fn ensure_staff(permissions: Option<Permissions>) -> Result<()> {
    if is_staff(permissions, StaffLevel::Moderator) {
        Ok(())
    } else {
        Err(PartyError::NotTriviaStaff)
    }
}

pub(super) async fn next_question(
    state: &PartyState,
    app: &AppState,
    http: &Http,
    guild: GuildId,
    slot: Slot,
    origin: &Origin,
) -> Result<Question> {
    if let Origin::Outside(source) = origin {
        return source::question(&**source, app, http, guild, slot).await;
    }
    let guild = as_i64(guild.get());
    let prompt = draw::draw(state, &app.db, guild, slot, PromptKind::Trivia).await?;
    let format = prompt.trivia.ok_or(PartyError::InvalidTrivia)?;
    Ok(Question {
        prompt_id: Some(prompt.id),
        source_key: None,
        body: prompt.body,
        format,
    })
}

fn custom_question(question: &str, answer: Option<&str>) -> Result<Question> {
    let new = parse_custom(question, answer)?;
    let format = new.trivia.ok_or(PartyError::InvalidTrivia)?;
    Ok(Question { prompt_id: None, source_key: None, body: new.body, format })
}

async fn start(
    pool: &PgPool,
    new: NewSession<'_>,
    question: &Question,
) -> Result<Round> {
    let session = store::create_session(pool, new).await?;
    let deadline = after_now(SignedDuration::from_secs(new.reveal_secs.into()));
    store::start_round(pool, session, 1, question, deadline)
        .await?
        .ok_or(PartyError::NotFound)
}

pub(crate) async fn run(
    state: &PartyState,
    cx: &InvocationCtx<'_>,
    options: Vec<ResolvedOption<'_>>,
) -> Result<()> {
    let guild_id = cx.interaction.guild_id.ok_or(PartyError::GuildOnly)?;
    let guild = as_i64(guild_id.get());
    let slot = cx.me.slot;
    let pool = &cx.app.db;
    let mut options = parse_options(options);

    let settings = state.settings.get(pool, guild, slot).await?;
    let reveal_secs = match optional_option::<i64, _>(&mut options, "reveal") {
        Some(secs) => {
            i32::try_from(secs).ok().ok_or(PartyError::InvalidRevealSecs)?
        },
        None => settings.trivia.reveal_secs,
    };

    let origin = match optional_option::<&str, _>(&mut options, "source") {
        Some(key) => source::find(&cx.caps, guild_id, slot, key).await?,
        None => Origin::Party,
    };
    let custom = optional_option::<&str, _>(&mut options, "custom");
    let answer = optional_option::<&str, _>(&mut options, "answer");
    // An outside source may take longer than Discord waits for a first answer.
    let deferred = custom.is_none() && matches!(origin, Origin::Outside(_));
    let question = match custom {
        Some(custom) => {
            ensure_staff(
                cx.interaction.member.as_ref().and_then(|m| m.permissions),
            )?;
            draw::ensure_enabled(state, pool, guild, slot, PromptKind::Trivia)
                .await?;
            let question = custom_question(custom, answer)?;
            let unanswered = matches!(
                &question.format,
                Trivia::Open { accepted } if accepted.is_empty()
            );
            if unanswered && settings.trivia.review_channel_id.is_none() {
                return Err(PartyError::CustomNeedsReview);
            }
            question
        },
        None => {
            draw::ensure_enabled(state, pool, guild, slot, PromptKind::Trivia)
                .await?;
            if deferred {
                cx.interaction.defer(&cx.ctx.http).await?;
            }
            next_question(state, &cx.app, &cx.ctx.http, guild_id, slot, &origin)
                .await?
        },
    };

    let new = NewSession {
        guild_id: guild,
        slot,
        application_id: cx.me.application_i64(),
        channel_id: as_i64(cx.interaction.channel_id.get()),
        host_id: as_i64(cx.interaction.user.id.get()),
        reveal_secs,
        source: origin.key(),
    };
    let round = start(pool, new, &question).await?;

    let (embed, components) = render_question(state, &round, 0);
    let message = post(cx, deferred, embed, components).await?;
    store::set_message(pool, round.id, as_i64(message.id.get())).await?;
    tasks::schedule_trivia(pool, cx.me.application_i64(), round.id, round.deadline)
        .await
}

pub(crate) async fn autocomplete(cx: &AutocompleteCtx<'_>) -> Result<()> {
    let (Some(focused), Some(guild)) =
        (cx.interaction.data.autocomplete(), cx.interaction.guild_id)
    else {
        return Ok(());
    };
    let choices: Vec<AutocompleteChoice<'static>> =
        source::suggest(&cx.caps, guild, cx.me.slot, focused.value)
            .await
            .into_iter()
            .map(|info| AutocompleteChoice::new(info.label, info.key))
            .collect();
    cx.interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::Autocomplete(
                CreateAutocompleteResponse::new().set_choices(choices),
            ),
        )
        .await?;
    Ok(())
}
