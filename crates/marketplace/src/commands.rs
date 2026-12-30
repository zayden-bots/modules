use std::collections::HashMap;

use async_trait::async_trait;
use contracts::umbrella::MODERATOR;
use jiff::SignedDuration;
use serenity::all::{
    ChannelType,
    CommandOptionType,
    CreateAllowedMentions,
    CreateCommandOption,
    EditInteractionResponse,
    GenericInteractionChannel,
    GuildId,
    Permissions,
    ResolvedValue,
    User,
};
use zayden_app::reputation::Member;
use zayden_app::restrictions::{self, Action, NewRestriction};
use zayden_core::mod_log::Entry;
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    CoreError,
    HandlerError,
    InvocationCtx,
    Umbrella,
    after_now,
    as_i64,
    as_u64,
    escape_markdown,
    is_transient,
    optional_option,
    parse_options,
    required_option,
    strip_now,
};

use crate::error::Refusal;
use crate::log::{self, MarketEntry};
use crate::reply::settled_text;
use crate::store::{self, CloseReason, VoidOrder, Voided};
use crate::{ID, access, sweep};

const MAX_DAYS: i64 = 365;
const MAX_REASON: u16 = 500;

type Options<'a> = HashMap<&'a str, ResolvedValue<'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moderation {
    Block,
    Unblock,
    Void,
    Close,
}

impl Moderation {
    pub(crate) const ALL: [Self; 4] =
        [Self::Block, Self::Unblock, Self::Void, Self::Close];
}

pub(crate) struct Moderate {
    pub(crate) action: Moderation,
}

fn subcommand(
    name: &'static str,
    description: &'static str,
) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::SubCommand, name, description)
}

fn user_option(description: &'static str) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::User, "user", description)
        .required(true)
}

fn reason_option(description: &'static str) -> CreateCommandOption<'static> {
    CreateCommandOption::new(CommandOptionType::String, "reason", description)
        .max_length(MAX_REASON)
}

#[async_trait]
impl CommandFragment for Moderate {
    fn umbrella(&self) -> &'static Umbrella {
        &MODERATOR
    }

    fn group(&self) -> Option<&'static str> {
        Some("market")
    }

    fn module(&self) -> Option<&'static str> {
        Some(ID)
    }

    fn metadata(&self) -> CommandMetadata {
        CommandMetadata {
            required_perms: Permissions::MODERATE_MEMBERS,
            ..CommandMetadata::default()
        }
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        match self.action {
            Moderation::Block => subcommand(
                "block",
                "Stop a member from using the marketplace",
            )
            .add_sub_option(user_option("The member to block"))
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "days",
                    "How many days it lasts. Leave out to keep it until you lift it",
                )
                .min_int_value(1)
                .max_int_value(MAX_DAYS),
            )
            .add_sub_option(reason_option("The reason, for moderators")),
            Moderation::Unblock => {
                subcommand("unblock", "Let a member use the marketplace again")
                    .add_sub_option(user_option("The blocked member"))
            },
            Moderation::Void => subcommand(
                "void",
                "Cancel a trade, or stop a confirmed one from counting",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "trade",
                    "The number of the trade in the log",
                )
                .min_int_value(1)
                .required(true),
            )
            .add_sub_option(
                reason_option("The reason, for moderators").required(true),
            ),
            Moderation::Close => subcommand("close", "Close a marketplace post")
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Channel,
                        "post",
                        "The post. Leave out to close the one you are in",
                    )
                    .channel_types(vec![ChannelType::PublicThread]),
                ),
        }
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        cx.interaction.defer_ephemeral(&cx.ctx.http).await?;
        let response = EditInteractionResponse::new()
            .content(settled_text(self.act(cx).await))
            .allowed_mentions(CreateAllowedMentions::new());
        cx.interaction.edit_response(&cx.ctx.http, response).await?;
        Ok(())
    }
}

impl Moderate {
    async fn act(&self, cx: &InvocationCtx<'_>) -> Result<String, HandlerError> {
        let guild = cx.interaction.guild_id.ok_or(CoreError::MissingGuildId)?;
        let by = Member {
            guild: as_i64(guild.get()),
            slot: cx.me.slot,
            user: as_i64(cx.interaction.user().id.get()),
        };
        let mut options = parse_options(cx.options());
        match self.action {
            Moderation::Block => block(cx, by, &mut options).await,
            Moderation::Unblock => unblock(cx, by, &mut options).await,
            Moderation::Void => void(cx, by, &mut options).await,
            Moderation::Close => close(cx, by, &mut options).await,
        }
    }
}

async fn block(
    cx: &InvocationCtx<'_>,
    by: Member,
    options: &mut Options<'_>,
) -> Result<String, HandlerError> {
    let user: &User = required_option(options, "user")?;
    let reason: Option<&str> = optional_option(options, "reason");
    let days: Option<i64> = optional_option(options, "days");
    let until = days.map(|days| after_now(SignedDuration::from_hours(days * 24)));
    let member = Member { user: as_i64(user.id.get()), ..by };

    let mut tx = cx.app.db.begin().await?;
    restrictions::restrict(&mut tx, &NewRestriction {
        guild: member.guild,
        user: member.user,
        action: Action::Trade,
        by: by.user,
        reason,
        until,
    })
    .await?;
    let ended = sweep::enforce(&mut tx, member).await?;
    let lasts = until.map_or_else(
        || "until lifted".to_owned(),
        |until| format!("until <t:{}:f>", until.as_second()),
    );
    let entry = Entry::new("Member blocked")
        .member("Member", member.user)
        .member("By", by.user)
        .line("Lasts", &lasts)
        .quote(reason.unwrap_or_default());
    let key = format!("block:{}", cx.interaction.id);
    log::write(&mut tx, by.guild, by.slot, &key, &entry).await?;
    tx.commit().await?;

    let mut text = format!(
        "<@{}> is blocked from the marketplace {lasts}. I closed {} posts and cancelled {} waiting trades.",
        user.id,
        ended.closed.len(),
        ended.voided.len()
    );
    if let Some(settings) = cx.app.settings.market.try_get(by.guild).await?
        && let Some(role) = access::trader_role(&settings)
    {
        let rule = access::role_rule(by.guild, cx.me);
        let http = &cx.ctx.http;
        let guild = GuildId::new(as_u64(by.guild));
        let kept = match strip_now(http, &cx.app.db, rule, user.id, role).await {
            Ok(true) => false,
            // Not mine to take: they had it before, or another feature gives it.
            Ok(false) => match http.get_member(guild, user.id).await {
                Ok(member) => member.roles.contains(&role),
                Err(error) => is_transient(&error),
            },
            Err(error) => {
                tracing::warn!(?error, user = %user.id, "trader role not taken");
                true
            },
        };
        if kept {
            text.push_str(
                "\nThey may still have the trader role and could reply. Please take it from them.",
            );
        }
    }
    Ok(text)
}

async fn unblock(
    cx: &InvocationCtx<'_>,
    by: Member,
    options: &mut Options<'_>,
) -> Result<String, HandlerError> {
    let user: &User = required_option(options, "user")?;
    let member = as_i64(user.id.get());
    let mut tx = cx.app.db.begin().await?;
    if !restrictions::lift(&mut *tx, by.guild, member, Action::Trade).await? {
        tx.commit().await?;
        return Ok(format!("<@{}> wasn't blocked.", user.id));
    }
    let entry = Entry::new("Member unblocked")
        .member("Member", member)
        .member("By", by.user);
    let key = format!("unblock:{}", cx.interaction.id);
    log::write(&mut tx, by.guild, by.slot, &key, &entry).await?;
    tx.commit().await?;
    Ok(format!(
        "<@{}> can use the marketplace again. They get the role back the next time they press a button to post, or **I'm interested**. Their closed posts stay closed.",
        user.id
    ))
}

async fn void(
    cx: &InvocationCtx<'_>,
    by: Member,
    options: &mut Options<'_>,
) -> Result<String, HandlerError> {
    let trade: i64 = required_option(options, "trade")?;
    let reason: &str = required_option(options, "reason")?;
    let mut tx = cx.app.db.begin().await?;
    let voided = store::void(&mut tx, VoidOrder {
        guild: by.guild,
        slot: by.slot,
        trade,
        by: by.user,
        reason,
    })
    .await?;
    let (title, text, found) = match voided {
        Voided::Cancelled(found) => {
            ("Trade cancelled", "It was waiting for an answer.", Some(found))
        },
        Voided::Uncounted(found) => {
            ("Trade voided", "It no longer counts for either of them.", found)
        },
        Voided::Nothing => {
            return Ok(format!(
                "There is no trade `{trade}` here that waits for an answer or counts."
            ));
        },
    };
    let entry = Entry::new(title);
    let entry = match &found {
        Some(found) => entry.trade(found),
        None => entry.line("Trade", format!("`{trade}`")),
    };
    let entry = entry.member("By", by.user).quote(reason);
    let key = format!("void:{trade}");
    log::write(&mut tx, by.guild, by.slot, &key, &entry).await?;
    tx.commit().await?;
    Ok(format!("{title}: `{trade}`. {text}"))
}

async fn close(
    cx: &InvocationCtx<'_>,
    by: Member,
    options: &mut Options<'_>,
) -> Result<String, HandlerError> {
    let post: Option<&GenericInteractionChannel> = optional_option(options, "post");
    let thread =
        post.map_or(cx.interaction.channel_id, GenericInteractionChannel::id);
    let listing = store::by_thread(&cx.app.db, as_i64(thread.get()))
        .await?
        .filter(|listing| listing.guild == by.guild && listing.slot == by.slot);
    let Some(listing) = listing else {
        return Ok("That isn't a marketplace post. Run this in the post, or pick it with `post`.".to_owned());
    };

    let reason = CloseReason::Moderator;
    let mut tx = cx.app.db.begin().await?;
    let Some(closed) = store::close(&mut tx, listing.id, reason).await? else {
        return Err(Refusal::Closed.into());
    };
    let entry = Entry::new("Post closed")
        .member("Owner", closed.owner)
        .listing(&closed)
        .member("By", by.user);
    let key = format!("closed:{}", closed.id);
    log::write(&mut tx, by.guild, by.slot, &key, &entry).await?;
    tx.commit().await?;
    Ok(format!("**{}** is closed.", escape_markdown(&closed.item)))
}
