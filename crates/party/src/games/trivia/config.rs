use serenity::all::{
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    EditInteractionResponse,
    GenericInteractionChannel,
    GuildId,
    ResolvedValue,
    Role,
};
use serenity::http::Http;
use zayden_core::text::truncate;
use zayden_core::{
    InvocationCtx,
    ModalCtx,
    StaffLevel,
    as_i64,
    as_u64,
    can_manage_roles,
    is_safe_role,
    is_staff,
    optional_option,
    parse_modal_components,
    parse_options,
    role_below_member,
};

use super::modal::question_modal;
use crate::custom_id::PartyId;
use crate::deck::{self, Source};
use crate::error::{PartyError, Result};
use crate::games::guild_id;
use crate::kind::PromptKind;
use crate::prompt::Trivia;
use crate::settings;
use crate::state::PartyState;
use crate::trivia::config::{self, Tier};
use crate::trivia::question::{QuestionFields, parse_question};
use crate::trivia::reveal_label;

const PAGE_SIZE: usize = 10;

fn role_or_off(id: Option<i64>) -> String {
    id.map_or_else(|| "Off".to_owned(), |id| format!("<@&{id}>"))
}

fn integer(value: i64, name: &'static str) -> Result<i32> {
    i32::try_from(value).ok().ok_or(PartyError::MissingOption(name))
}

async fn ensure_assignable(
    http: &Http,
    cx: &InvocationCtx<'_>,
    guild_id: GuildId,
    role: &Role,
) -> Result<()> {
    let member = cx.interaction.member.as_ref().ok_or(PartyError::GuildOnly)?;
    if !can_manage_roles(member.permissions) {
        return Err(PartyError::NeedsManageRoles);
    }
    if !is_safe_role(guild_id.get(), role.id.get(), role.managed(), role.permissions)
    {
        return Err(PartyError::InvalidRole);
    }
    if role_below_member(http, guild_id, member, role).await? {
        Ok(())
    } else {
        Err(PartyError::RoleTooHigh)
    }
}

pub(crate) async fn run(state: &PartyState, cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    let guild_id = GuildId::new(as_u64(guild));
    if !is_staff(
        cx.interaction.member.as_ref().and_then(|m| m.permissions),
        StaffLevel::Manager,
    ) {
        return Err(PartyError::NotManager);
    }
    let (name, sub) = cx
        .interaction
        .data
        .options()
        .into_iter()
        .find_map(|option| {
            if let ResolvedValue::SubCommand(sub) = option.value {
                Some((option.name, sub))
            } else {
                None
            }
        })
        .ok_or(PartyError::MissingOption("subcommand"))?;

    if name == "question-add" {
        let modal = question_modal(
            PartyId::TriviaAddModal.to_string(),
            "Add trivia question",
            None,
        );
        cx.interaction
            .create_response(&cx.ctx.http, CreateInteractionResponse::Modal(modal))
            .await?;
        return Ok(());
    }
    cx.interaction.defer_ephemeral(&cx.ctx.http).await?;

    let pool = &cx.app.db;
    let app = cx.me.application_i64();
    let mut options = parse_options(sub);

    let content = match name {
        "show" => {
            let trivia = settings::get(pool, guild, app).await?.trivia;
            let tiers = config::tiers(pool, guild, app).await?;
            let tiers = if tiers.is_empty() {
                "None".to_owned()
            } else {
                tiers
                    .iter()
                    .map(|tier| {
                        format!("{} pts → <@&{}>", tier.points, tier.role_id)
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let review = trivia
                .review_channel_id
                .map_or_else(|| "Off".to_owned(), |id| format!("<#{id}>"));
            let review_correct = if trivia.review_correct { "On" } else { "Off" };
            format!(
                "Reveal time: {}\nReview channel: {review}\nPost auto-correct answers: {review_correct}\nWeekly role: {}\nMonthly role: {}\nTiers:\n{tiers}",
                reveal_label(trivia.reveal_secs),
                role_or_off(trivia.weekly_role_id),
                role_or_off(trivia.monthly_role_id),
            )
        },
        "reveal" | "review-channel" | "review-correct" | "weekly-role"
        | "monthly-role" => {
            let mut trivia = settings::get(pool, guild, app).await?.trivia;
            let message = match name {
                "reveal" => {
                    let secs: i64 = optional_option(&mut options, "duration")
                        .ok_or(PartyError::MissingOption("duration"))?;
                    trivia.reveal_secs = integer(secs, "duration")?;
                    format!(
                        "Default reveal time set to {}.",
                        reveal_label(trivia.reveal_secs)
                    )
                },
                "review-channel" => {
                    let channel: Option<&GenericInteractionChannel> =
                        optional_option(&mut options, "channel");
                    trivia.review_channel_id =
                        channel.map(|channel| as_i64(channel.id().get()));
                    trivia.review_channel_id.map_or_else(
                        || "Review channel cleared.".to_owned(),
                        |id| format!("Answer reviews will post in <#{id}>."),
                    )
                },
                "review-correct" => {
                    let enabled: bool = optional_option(&mut options, "enabled")
                        .ok_or(PartyError::MissingOption("enabled"))?;
                    trivia.review_correct = enabled;
                    match (enabled, trivia.review_channel_id) {
                        (true, Some(id)) => {
                            format!("Auto-correct answers will also post in <#{id}>.")
                        },
                        (true, None) => {
                            "Auto-correct answers will post once a review channel is set."
                                .to_owned()
                        },
                        (false, _) => {
                            "Auto-correct answers will no longer post for review."
                                .to_owned()
                        },
                    }
                },
                "weekly-role" => {
                    let role: Option<&Role> = optional_option(&mut options, "role");
                    if let Some(role) = role {
                        ensure_assignable(&cx.ctx.http, cx, guild_id, role).await?;
                    }
                    trivia.weekly_role_id = role.map(|role| as_i64(role.id.get()));
                    format!(
                        "Weekly champion role: {}.",
                        role_or_off(trivia.weekly_role_id)
                    )
                },
                "monthly-role" => {
                    let role: Option<&Role> = optional_option(&mut options, "role");
                    if let Some(role) = role {
                        ensure_assignable(&cx.ctx.http, cx, guild_id, role).await?;
                    }
                    trivia.monthly_role_id = role.map(|role| as_i64(role.id.get()));
                    format!(
                        "Monthly champion role: {}.",
                        role_or_off(trivia.monthly_role_id)
                    )
                },
                _ => return Err(PartyError::MissingOption("subcommand")),
            };
            config::save(pool, guild, app, &trivia).await?;
            state.settings.invalidate(guild, app).await;
            message
        },
        "tier-add" => {
            let points: i64 = optional_option(&mut options, "points")
                .ok_or(PartyError::MissingOption("points"))?;
            let role: &Role = optional_option(&mut options, "role")
                .ok_or(PartyError::MissingOption("role"))?;
            ensure_assignable(&cx.ctx.http, cx, guild_id, role).await?;
            let tier = Tier {
                points: integer(points, "points")?,
                role_id: as_i64(role.id.get()),
            };
            config::add_tier(pool, guild, app, tier).await?;
            format!("{} pts → <@&{}>", tier.points, tier.role_id)
        },
        "tier-remove" => {
            let points: i64 = optional_option(&mut options, "points")
                .ok_or(PartyError::MissingOption("points"))?;
            let points = integer(points, "points")?;
            if config::remove_tier(pool, guild, app, points).await? {
                format!("Removed the tier at {points} points.")
            } else {
                format!("No tier at {points} points")
            }
        },
        "questions" => {
            let page: i64 = optional_option(&mut options, "page").unwrap_or(1);
            let skip = usize::try_from(page.saturating_sub(1))
                .unwrap_or_default()
                .saturating_mul(PAGE_SIZE);
            let lines = deck::list(pool, guild, state.rating, PromptKind::Trivia)
                .await?
                .into_iter()
                .filter(|entry| entry.source == Source::Custom)
                .skip(skip)
                .take(PAGE_SIZE)
                .map(|entry| {
                    let kind = match entry.prompt.trivia {
                        Some(Trivia::Choice { .. }) => "MC",
                        _ => "Open",
                    };
                    let disabled = if entry.active { "" } else { " · disabled" };
                    let body = entry.prompt.body.replace('\n', " ");
                    format!(
                        "`#{}` {} · {kind}{disabled}",
                        entry.prompt.id,
                        truncate(&body, 80, "…")
                    )
                })
                .collect::<Vec<_>>();
            if lines.is_empty() {
                "No custom questions".to_owned()
            } else {
                lines.join("\n")
            }
        },
        "question-disable" => {
            let id: i64 = optional_option(&mut options, "id")
                .ok_or(PartyError::MissingOption("id"))?;
            deck::set_active(pool, guild, state.rating, id, false).await?;
            format!("Disabled question #{id}")
        },
        _ => return Err(PartyError::MissingOption("subcommand")),
    };

    cx.interaction
        .edit_response(&cx.ctx.http, EditInteractionResponse::new().content(content))
        .await?;
    Ok(())
}

pub(crate) async fn add_modal_submit(
    state: &PartyState,
    cx: &ModalCtx<'_>,
) -> Result<()> {
    let guild = guild_id(cx.interaction.guild_id)?;
    if !is_staff(
        cx.interaction.member.as_ref().and_then(|m| m.permissions),
        StaffLevel::Manager,
    ) {
        return Err(PartyError::NotManager);
    }

    let mut inputs =
        parse_modal_components(cx.interaction.data.components.as_slice());
    let mut text = |name: &str| {
        inputs
            .remove(name)
            .and_then(|mut values| values.pop())
            .map_or_default(std::borrow::Cow::into_owned)
    };
    let fields = QuestionFields {
        question: text("question"),
        answer: text("answer"),
        wrong: text("wrong"),
        accept: text("accept"),
    };
    let new = parse_question(fields, rand::random_range(0..4))?;
    let prompt = deck::add(
        &cx.app.db,
        guild,
        state.rating,
        PromptKind::Trivia,
        new,
        as_i64(cx.interaction.user.id.get()),
    )
    .await?;

    cx.interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .ephemeral(true)
                    .content(format!("Added question #{}", prompt.id)),
            ),
        )
        .await?;
    Ok(())
}
