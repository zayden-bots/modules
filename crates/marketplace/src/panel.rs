use std::fmt::Write;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::umbrella::ADMIN;
use serenity::all::{
    ButtonStyle,
    ChannelFlags,
    ChannelId,
    ChannelType,
    CommandOptionType,
    CreateAllowedMentions,
    CreateCommandOption,
    CreateEmbed,
    CreateForumPost,
    EditInteractionResponse,
    EditThread,
    GenericInteractionChannel,
    GuildChannel,
    GuildId,
    Http,
    MessageId,
    Permissions,
    Role,
    RoleId,
    ThreadId,
};
use serenity::nonmax::NonMaxU16;
use tracing::warn;
use zayden_app::config::MarketSettingsRow;
use zayden_app::mod_log::{self, Source};
use zayden_core::{
    CommandFragment,
    CommandMetadata,
    CoreError,
    HandlerError,
    InvocationCtx,
    Post,
    RoleFacts,
    RoleRefusal,
    Umbrella,
    as_i64,
    as_u64,
    button,
    button_row,
    check_assignable,
    is_transient,
    optional_option,
    parse_options,
    roles,
};

use crate::access::trader_role;
use crate::fields::Kind;
use crate::forum::thread_id;
use crate::reply::settled_text;
use crate::setup::{self, Found, Ping};
use crate::state::MarketState;
use crate::{ID, ids, modals};

const TITLE: &str = "Start here: sell, trade or buy";
/// Six hours, the most Discord has. A lock would switch the buttons off.
const SLOWMODE: Option<NonMaxU16> = NonMaxU16::new(21_600);

#[must_use]
pub fn message() -> Post<'static> {
    let rules = modals::rules(Kind::Sell)
        .into_iter()
        .map(|(_, rule)| format!("- {rule}"))
        .collect::<Vec<_>>()
        .join("\n");
    let text = format!(
        "Posts here are made with these buttons.\n\n\
         **Sell** and **Trade** need a video of the item. **Buy** says what you are looking for.\n\
         **My posts** shows your open posts, and trades that wait for your answer.\n\n\
         You need to have been in the server for a while. If so, these buttons and **I'm interested** also let you reply here.\n\n\
         A post closes after 30 days without a message or an edit from its owner. I ask first.\n\n\
         **Rules**\n{rules}\n\n\
         **Trade history**\n\
         A trade counts once the other person confirms it, so press **I'm interested** on a post before you make a deal."
    );
    let new = |kind: Kind, label: &'static str, style| {
        button(format!("{}{}", ids::NEW, kind.as_str()), label, style)
    };
    let mut post = Post::default()
        .embed(CreateEmbed::new().title("Marketplace").description(text));
    post.components = vec![button_row(vec![
        new(Kind::Sell, "Sell", ButtonStyle::Primary),
        new(Kind::Trade, "Trade", ButtonStyle::Primary),
        new(Kind::Buy, "Buy", ButtonStyle::Primary),
        button(ids::MINE, "My posts", ButtonStyle::Secondary),
    ])];
    post
}

pub(crate) struct PanelCommand {
    pub(crate) state: Arc<MarketState>,
}

#[async_trait]
impl CommandFragment for PanelCommand {
    fn umbrella(&self) -> &'static Umbrella {
        &ADMIN
    }

    fn module(&self) -> Option<&'static str> {
        Some(ID)
    }

    fn metadata(&self) -> CommandMetadata {
        CommandMetadata {
            required_perms: Permissions::MANAGE_GUILD,
            ..CommandMetadata::default()
        }
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "market",
            "Set up the marketplace, refresh its panel and check the permissions",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Channel,
                "forum",
                "The forum for the posts",
            )
            .channel_types(vec![ChannelType::Forum]),
        )
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Role,
            "role",
            "The role that lets members reply, which I hand out",
        ))
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let guild = cx.interaction.guild_id.ok_or(CoreError::MissingGuildId)?;
        cx.interaction.defer_ephemeral(&cx.ctx.http).await?;
        let mut options = parse_options(cx.options());
        let forum: Option<&GenericInteractionChannel> =
            optional_option(&mut options, "forum");
        let role: Option<&Role> = optional_option(&mut options, "role");

        let text = run(
            cx,
            &self.state,
            guild,
            forum.map(|forum| forum.id().expect_channel()),
            role.map(|role| role.id),
        )
        .await;
        let response = EditInteractionResponse::new()
            .content(settled_text(text))
            .allowed_mentions(CreateAllowedMentions::new());
        cx.interaction.edit_response(&cx.ctx.http, response).await?;
        Ok(())
    }
}

async fn run(
    cx: &InvocationCtx<'_>,
    state: &MarketState,
    guild: GuildId,
    forum: Option<ChannelId>,
    role: Option<RoleId>,
) -> Result<String, HandlerError> {
    let http = &cx.ctx.http;
    let guild_id = as_i64(guild.get());
    let old = cx.app.settings.market.get(guild_id).await?;
    let picked = forum.is_some();
    let Some(forum) =
        forum.or_else(|| old.forum_id.map(|id| ChannelId::new(as_u64(id))))
    else {
        return Ok("Pick the forum for the posts with `forum`.".to_owned());
    };
    let forum = match forum.to_guild_channel(http, Some(guild)).await {
        Ok(forum) if forum.base.kind == ChannelType::Forum => forum,
        Err(error) if is_transient(&error) => return Err(error.into()),
        Ok(_) | Err(_) => {
            return Ok(
                "I can't see that forum. Let me view it, or pick another one with `forum`."
                    .to_owned(),
            );
        },
    };

    // A new role is refused outright; about an old one the report says it.
    if let Some(role) = role {
        let invoker = cx.interaction.member().ok_or(CoreError::MissingGuildId)?;
        let checked =
            check_assignable(http, guild, cx.me.user_id, invoker, role).await;
        if let Err(error) = checked {
            let error = HandlerError::from_respond(error);
            let Some(refusal) = error.user_message() else {
                return Err(error);
            };
            return Ok(format!("I can't hand out <@&{role}>. {refusal}"));
        }
    }

    let forum_id = as_i64(forum.id.get());
    let available = setup::available_tags(&forum);
    let settings = cx
        .app
        .settings
        .market
        .update(guild_id, cx.editor(), |row| {
            if picked {
                row.forum_id = Some(forum_id);
            }
            if row.forum_id != Some(forum_id) {
                return;
            }
            row.tags.0 = setup::match_tags(&available, &row.tags);
            if let Some(role) = role {
                row.trader_role_id = Some(as_i64(role.get()));
            }
        })
        .await?;
    if settings.forum_id != Some(forum_id) {
        return Ok(
            "Someone just changed the forum. I saved nothing, so run this again."
                .to_owned(),
        );
    }

    let found = permissions(cx, guild, &forum, &settings).await?;
    let mut problems = setup::problems(&found, &settings.tags);

    let panel = match put_up(http, &forum, &settings).await {
        Ok(panel) => Some(panel),
        Err(error) => {
            warn!(?error, guild = guild_id, "marketplace panel not put up");
            problems.push(
                "I couldn't put the panel up. Fix the points above and run this again."
                    .to_owned(),
            );
            None
        },
    };
    if let Some(panel) = panel {
        let id = as_i64(panel.get());
        if settings.panel_thread_id != Some(id) {
            let old = settings.panel_thread_id;
            cx.app
                .settings
                .market
                .update_unlogged(guild_id, |row| row.panel_thread_id = Some(id))
                .await?;
            if let Some(old) = old {
                problems.push(format!(
                    "This is a new panel. If <#{}> is still there, delete it.",
                    as_u64(old)
                ));
            }
        }
        state.forget(guild_id, cx.me.slot).await;
        if let Err(error) = pin(http, panel).await {
            warn!(?error, guild = guild_id, "marketplace panel not pinned");
            problems.push(
                "I couldn't pin the panel. A forum has room for one pinned post, so unpin the other one."
                    .to_owned(),
            );
        }
    }
    Ok(report(&settings, forum.id, panel, &problems))
}

async fn permissions(
    cx: &InvocationCtx<'_>,
    guild: GuildId,
    forum: &GuildChannel,
    settings: &MarketSettingsRow,
) -> Result<Found, HandlerError> {
    let http = &cx.ctx.http;
    let server = guild.to_partial_guild(http).await?;
    let me = http.get_member(guild, cx.me.user_id).await?;
    let held = |role: RoleId| {
        server.roles.get(&role).map(|role| (role.id, role.permissions))
    };
    let refusal = |role: &Role| {
        if !server.member_permissions(&me).manage_roles() {
            return Some(RoleRefusal::BotNeedsManageRoles);
        }
        let mine: Vec<_> = me.roles.iter().map(|role| role.get()).collect();
        let roles: Vec<_> = server.roles.iter().map(RoleFacts::from).collect();
        roles::refusal(
            guild.get(),
            &role.into(),
            roles::ceiling(&mine, &roles),
            None,
        )
    };
    let in_channel = async |id: i64| {
        let channel = ChannelId::new(as_u64(id));
        match channel.to_guild_channel(http, Some(guild)).await {
            Ok(channel) => Ok(server.user_permissions_in(&channel, &me)),
            Err(error) if is_transient(&error) => Err(error),
            Err(_) => Ok(Permissions::empty()),
        }
    };
    let (db, id) = (&cx.app.db, settings.guild_id);
    let log_id = mod_log::channel(db, id, Source::Marketplace).await?;
    let reports_id = mod_log::channel(db, id, Source::MarketplaceReports).await?;
    let log = match log_id {
        Some(id) => Some(in_channel(id).await?),
        None => None,
    };
    let reports = match reports_id.filter(|_| reports_id != log_id) {
        Some(id) => Some(in_channel(id).await?),
        None => None,
    };
    let ping = settings.report_role_id.map(|id| {
        let here = reports.or(log).unwrap_or(Permissions::empty());
        match server.roles.get(&RoleId::new(as_u64(id))) {
            None => Ping::RoleDeleted,
            Some(role)
                if role.mentionable()
                    || here.contains(Permissions::MENTION_EVERYONE) =>
            {
                Ping::Works
            },
            Some(_) => Ping::NotAllowed,
        }
    });
    let everyone = held(RoleId::new(guild.get()))
        .map_or(Permissions::empty(), |(_, permissions)| permissions);
    let of = |role| {
        setup::role_permissions(guild, everyone, role, &forum.permission_overwrites)
    };
    Ok(Found {
        bot: server.user_permissions_in(forum, &me),
        everyone: of(None),
        trader: trader_role(settings).and_then(held).map(|role| of(Some(role))),
        refusal: trader_role(settings).and_then(|role| {
            server.roles.get(&role).map_or(Some(RoleRefusal::Unknown), refusal)
        }),
        tag_required: forum.flags.contains(ChannelFlags::REQUIRE_TAG),
        log,
        reports,
        ping,
    })
}

async fn put_up(
    http: &Http,
    forum: &GuildChannel,
    settings: &MarketSettingsRow,
) -> serenity::Result<ThreadId> {
    if let Some(panel) = settings.panel_thread_id.map(thread_id) {
        match refresh(http, forum.id, panel).await {
            Ok(true) => return Ok(panel),
            Err(error) if is_transient(&error) => return Err(error),
            // Deleted, elsewhere, or written by another bot.
            Ok(false) | Err(_) => {},
        }
    }
    let mut post = CreateForumPost::new(TITLE, message().to_message());
    if let Some(slowmode) = SLOWMODE {
        post = post.rate_limit_per_user(slowmode);
    }
    Ok(forum.id.create_forum_post(http, post).await?.id)
}

async fn refresh(
    http: &Http,
    forum: ChannelId,
    panel: ThreadId,
) -> serenity::Result<bool> {
    let Some(thread) = http.get_channel(panel.widen()).await?.thread() else {
        return Ok(false);
    };
    if thread.parent_id != forum {
        return Ok(false);
    }
    if thread.thread_metadata.archived() || thread.thread_metadata.locked() {
        panel.edit(http, EditThread::new().archived(false).locked(false)).await?;
    }
    let first = MessageId::new(panel.get());
    panel.widen().edit_message(http, first, message().to_edit_message()).await?;
    Ok(true)
}

async fn pin(http: &Http, panel: ThreadId) -> serenity::Result<()> {
    let mut edit = EditThread::new().flags(ChannelFlags::PINNED);
    if let Some(slowmode) = SLOWMODE {
        edit = edit.rate_limit_per_user(slowmode);
    }
    panel.edit(http, edit).await?;
    Ok(())
}

fn report(
    settings: &MarketSettingsRow,
    forum: ChannelId,
    panel: Option<ThreadId>,
    problems: &[String],
) -> String {
    let mut text = format!(
        "**Forum:** <#{forum}>\n**Panel:** {}\n**Trader role:** {}\n\
         **Days before access:** {}\n**Posts a day:** {}\n**Trial mode:** {}",
        panel.map_or_else(|| "not up".to_owned(), |panel| format!("<#{panel}>")),
        trader_role(settings)
            .map_or_else(|| "none".to_owned(), |role| format!("<@&{role}>")),
        settings.min_member_days,
        settings.daily_posts,
        if settings.trial_mode {
            "on, so I only log what I would remove"
        } else {
            "off"
        },
    );
    if problems.is_empty() {
        text.push_str("\n\nEverything is set up.");
    } else {
        text.push_str("\n\n**To fix**");
        for problem in problems {
            _ = write!(text, "\n- {problem}");
        }
    }
    text
}
