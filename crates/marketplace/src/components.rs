use std::borrow::Cow;

use async_trait::async_trait;
use serenity::all::{
    ButtonStyle,
    ComponentInteractionDataKind,
    CreateActionRow,
    CreateAllowedMentions,
    CreateComponent,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    CreateSelectMenu,
    CreateSelectMenuKind,
    CreateSelectMenuOption,
    EditInteractionResponse,
};
use zayden_app::drafts;
use zayden_app::reputation::Member;
use zayden_app::state::AppState;
use zayden_core::{
    ComponentCtx,
    Give,
    Granted,
    Guard,
    HandlerError,
    IdMatch,
    ModuleComponent,
    as_i64,
    button,
    grant_now,
    limits,
};

use crate::access::{self, Caller};
use crate::error::Refusal;
use crate::fields::{Details, Kind};
use crate::forum::{say, user_id};
use crate::log::{self, Entry, thread_link};
use crate::reply::{Reply, settled_text};
use crate::store::{
    self,
    Answer,
    CloseReason,
    Interest,
    Listing,
    Settled,
    Status,
    Trade,
    TradeStatus,
};
use crate::sync::{answer_buttons, question};
use crate::{ID, close, history, ids, modals, render};

const MENU: i64 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    New,
    Media,
    Access,
    Mine,
    Pick,
    Waiting,
    Interested,
    History,
    Report,
    Manage,
    Edit,
    Sold,
    Close,
    Renew,
    Confirm,
    NotMe,
}

impl Button {
    pub(crate) const ALL: [Self; 16] = [
        Self::New,
        Self::Media,
        Self::Access,
        Self::Mine,
        Self::Pick,
        Self::Waiting,
        Self::Interested,
        Self::History,
        Self::Report,
        Self::Manage,
        Self::Edit,
        Self::Sold,
        Self::Close,
        Self::Renew,
        Self::Confirm,
        Self::NotMe,
    ];

    const fn id(self) -> &'static str {
        match self {
            Self::New => ids::NEW,
            Self::Media => ids::MEDIA,
            Self::Access => ids::ACCESS,
            Self::Mine => ids::MINE,
            Self::Pick => ids::PICK,
            Self::Waiting => ids::WAITING,
            Self::Interested => ids::INTERESTED,
            Self::History => ids::HISTORY,
            Self::Report => ids::REPORT,
            Self::Manage => ids::MANAGE,
            Self::Edit => ids::EDIT,
            Self::Sold => ids::SOLD,
            Self::Close => ids::CLOSE,
            Self::Renew => ids::RENEW,
            Self::Confirm => ids::CONFIRM,
            Self::NotMe => ids::NOT_ME,
        }
    }
}

pub(crate) struct MarketButton(pub(crate) Button);

#[async_trait]
impl ModuleComponent for MarketButton {
    fn module(&self) -> Option<&'static str> {
        Some(ID)
    }

    fn id_match(&self) -> IdMatch {
        let id = self.0.id();
        if id.ends_with(':') {
            IdMatch::Prefix(Cow::Borrowed(id))
        } else {
            IdMatch::Exact(Cow::Borrowed(id))
        }
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        match self.0 {
            Button::New
            | Button::Media
            | Button::Access
            | Button::Mine
            | Button::Interested
            | Button::History
            | Button::Report => Guard::Anyone,
            Button::Pick
            | Button::Waiting
            | Button::Manage
            | Button::Edit
            | Button::Sold
            | Button::Close
            | Button::Renew
            | Button::Confirm
            | Button::NotMe => Guard::InHandler,
        }
    }

    fn keep_when_disabled(&self) -> bool {
        true
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        match self.0 {
            Button::New => open_form(cx).await,
            Button::Media => open_media(cx).await,
            Button::Access => get_access(cx).await,
            Button::Mine => my_posts(cx).await,
            Button::Pick => manage(cx, &own_picked(cx).await?).await,
            Button::Waiting => ask_again(cx).await,
            Button::Interested => interested(cx).await,
            Button::History => show_history(cx).await,
            Button::Report => report(cx).await,
            Button::Manage => {
                let listing = own(cx, here(cx).await?)?;
                manage(cx, &listing).await
            },
            Button::Edit => edit(cx).await,
            Button::Sold => sold(cx).await,
            Button::Close => close_post(cx).await,
            Button::Renew => renew(cx).await,
            Button::Confirm => settle(cx, Answer::Confirm).await,
            Button::NotMe => settle(cx, Answer::NotMe).await,
        }
    }
}

fn caller<'a>(cx: &'a ComponentCtx<'_>) -> Result<Caller<'a>, HandlerError> {
    Caller::new(cx.interaction.guild_id, cx.interaction.member(), cx.me)
}

async fn respond(
    cx: &ComponentCtx<'_>,
    response: CreateInteractionResponse<'_>,
) -> Result<(), HandlerError> {
    cx.interaction.create_response(&cx.ctx.http, response).await?;
    Ok(())
}

fn kind(cx: &ComponentCtx<'_>) -> Result<Kind, HandlerError> {
    let id = cx.interaction.data.custom_id.as_str();
    Kind::parse(ids::argument(id)).ok_or_else(|| Refusal::NoDraft.into())
}

async fn here(cx: &ComponentCtx<'_>) -> Result<Listing, HandlerError> {
    let thread = as_i64(cx.interaction.channel_id.get());
    let listing = store::by_thread(&cx.app.db, thread).await?;
    listing
        .filter(|listing| listing.slot == cx.me.slot)
        .ok_or_else(|| Refusal::NoPost.into())
}

fn own(cx: &ComponentCtx<'_>, listing: Listing) -> Result<Listing, HandlerError> {
    if listing.owner == as_i64(cx.interaction.user().id.get()) {
        Ok(listing)
    } else {
        Err(Refusal::NotOwner.into())
    }
}

pub(crate) async fn own_post(
    app: &AppState,
    member: Member,
    id: Option<i64>,
) -> Result<Listing, HandlerError> {
    let id = id.ok_or(Refusal::NoPost)?;
    let listing = store::get(&app.db, id)
        .await?
        .filter(|post| post.guild == member.guild && post.slot == member.slot)
        .ok_or(Refusal::NoPost)?;
    if listing.owner != member.user {
        return Err(Refusal::NotOwner.into());
    }
    Ok(listing)
}

async fn own_numbered(cx: &ComponentCtx<'_>) -> Result<Listing, HandlerError> {
    let id = ids::number(&cx.interaction.data.custom_id);
    own_post(&cx.app, caller(cx)?.id(), id).await
}

fn picked(cx: &ComponentCtx<'_>) -> Option<i64> {
    match &cx.interaction.data.kind {
        ComponentInteractionDataKind::StringSelect { values } => {
            values.first()?.parse().ok()
        },
        ComponentInteractionDataKind::Button
        | ComponentInteractionDataKind::UserSelect { .. }
        | ComponentInteractionDataKind::RoleSelect { .. }
        | ComponentInteractionDataKind::MentionableSelect { .. }
        | ComponentInteractionDataKind::ChannelSelect { .. }
        | ComponentInteractionDataKind::Unknown(_) => None,
    }
}

async fn own_picked(cx: &ComponentCtx<'_>) -> Result<Listing, HandlerError> {
    own_post(&cx.app, caller(cx)?.id(), picked(cx)).await
}

async fn open_form(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let kind = kind(cx)?;
    let caller = caller(cx)?;
    let settings = access::check(&cx.app, caller).await?;
    if store::posts_today(&cx.app.db, caller.id()).await?
        >= i64::from(settings.daily_posts)
    {
        return Err(Refusal::DailyLimit(settings.daily_posts.into()).into());
    }
    let saved = drafts::load(&cx.app.db, store::draft(caller.id(), kind)).await?;
    let details: Details = saved
        .and_then(|fields| serde_json::from_value(fields).ok())
        .unwrap_or_default();
    let modal = modals::details(kind, &details);
    respond(cx, CreateInteractionResponse::Modal(modal)).await
}

async fn open_media(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let kind = kind(cx)?;
    let caller = caller(cx)?;
    access::check(&cx.app, caller).await?;
    let saved = drafts::load(&cx.app.db, store::draft(caller.id(), kind)).await?;
    if saved.is_none() {
        return Err(Refusal::NoDraft.into());
    }
    respond(cx, CreateInteractionResponse::Modal(modals::media(kind))).await
}

async fn get_access(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let caller = caller(cx)?;
    let settings = access::check_member(&cx.app, caller).await?;
    let Some(role) = access::trader_role(&settings) else {
        let text = "You have access. This server needs no role for it.";
        return respond(cx, Reply::new(text).private()).await;
    };

    let http = &cx.ctx.http;
    cx.interaction.defer_ephemeral(http).await?;
    let rule = access::role_rule(caller.id().guild, cx.me);
    let give = Give {
        user: caller.member.user.id,
        role,
        held: Some(&caller.member.roles),
        reason: None,
    };
    let granted = grant_now(http, &cx.app.db, cx.me, rule, give)
        .await
        .map(|granted| match granted {
            Granted::Placed => "You can use the marketplace now.".to_owned(),
            Granted::AlreadyHeld => "You have access already.".to_owned(),
            Granted::Queued => "You get access within a minute.".to_owned(),
        })
        .map_err(HandlerError::from_respond);
    let response = EditInteractionResponse::new().content(settled_text(granted));
    cx.interaction.edit_response(http, response).await?;
    Ok(())
}

fn menu(
    id: &'static str,
    placeholder: &'static str,
    options: Vec<CreateSelectMenuOption<'static>>,
) -> Option<CreateComponent<'static>> {
    if options.is_empty() {
        return None;
    }
    let kind = CreateSelectMenuKind::String { options: options.into() };
    let menu = CreateSelectMenu::new(id, kind).placeholder(placeholder);
    Some(CreateComponent::ActionRow(CreateActionRow::SelectMenu(menu)))
}

fn post_option(listing: &Listing) -> CreateSelectMenuOption<'static> {
    let title = render::title(listing.kind, listing.country, &listing.item);
    let status = if listing.status == Status::Pending {
        "Waits for an answer"
    } else {
        "Open"
    };
    CreateSelectMenuOption::new(title, listing.id.to_string()).description(status)
}

fn trade_option(
    trade: &Trade,
    listing: &Listing,
) -> CreateSelectMenuOption<'static> {
    let title = render::title(listing.kind, listing.country, &listing.item);
    let label =
        zayden_core::text::truncate(&title, limits::select_menu::OPTION_LABEL, "…");
    let until = trade.confirm_by.strftime("Answer by %d %b %Y").to_string();
    CreateSelectMenuOption::new(label, trade.id.to_string()).description(until)
}

async fn my_posts(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let member = caller(cx)?.id();
    let pool = &cx.app.db;
    let posts = store::live_of(pool, member, MENU).await?;
    let mut trades = Vec::new();
    for trade in store::waiting_for(pool, member, MENU).await? {
        if let Some(listing) = store::get(pool, trade.listing).await? {
            trades.push(trade_option(&trade, &listing));
        }
    }

    let content = if posts.is_empty() && trades.is_empty() {
        "You have no open posts, and no trade waits for your answer."
    } else {
        "Pick a post to edit, finish or close it, or a trade to answer. The menus show up to 25 of each."
    };
    let components: Vec<_> = [
        menu(ids::PICK, "Your open posts", posts.iter().map(post_option).collect()),
        menu(ids::WAITING, "Trades that wait for you", trades),
    ]
    .into_iter()
    .flatten()
    .collect();
    let message = CreateInteractionResponseMessage::new()
        .content(content)
        .components(components)
        .ephemeral(true);
    respond(cx, CreateInteractionResponse::Message(message)).await
}

async fn ask_again(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let member = caller(cx)?.id();
    let id = picked(cx).ok_or(Refusal::Settled)?;
    let trade = store::trade(&cx.app.db, id)
        .await?
        .filter(|trade| trade.status == TradeStatus::Waiting)
        .ok_or(Refusal::Settled)?;
    if (trade.guild, trade.partner) != (member.guild, member.user) {
        return Err(Refusal::NotAsked.into());
    }
    let listing =
        store::get(&cx.app.db, trade.listing).await?.ok_or(Refusal::Settled)?;
    let reply = answer_buttons(trade.id)
        .into_iter()
        .fold(Reply::new(question(&listing, &trade)), Reply::button);
    respond(cx, reply.private()).await
}

async fn interested(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let caller = caller(cx)?;
    let listing = here(cx).await?;
    access::check(&cx.app, caller).await?;

    let member = caller.id();
    let trades = history::load(&cx.app.db, member).await?;
    let line = history::line(&trades, caller.joined());
    let mut tx = cx.app.db.begin().await?;
    match store::interest(&mut tx, listing.id, member.user).await? {
        Interest::New => {},
        Interest::Already => {
            let text = "The owner knows already. Talk to them here in the thread.";
            return respond(cx, Reply::new(text).private()).await;
        },
        Interest::Own => return Err(Refusal::OwnPost.into()),
        Interest::Closed => return Err(Refusal::Closed.into()),
        Interest::Restricted => return Err(Refusal::Blocked.into()),
    }
    let entry = Entry::new("Interest")
        .member("Member", member.user)
        .listing(&listing)
        .line("Trade history", &line);
    let key = format!("interest:{}:{}", listing.id, member.user);
    log::write(&mut tx, member.guild, member.slot, &key, &entry).await?;
    tx.commit().await?;

    // The line in the thread matters more than this answer, so it goes out either
    // way.
    let http = &cx.ctx.http;
    let deferred = cx.interaction.defer_ephemeral(http).await;
    // Both are mentioned: that adds the member to the thread.
    let (owner, user) = (user_id(listing.owner), caller.member.user.id);
    let text = format!("<@{owner}>, <@{user}> is interested.\n-# {line}");
    let told = say(http, &listing, text, vec![owner, user]).await;
    deferred?;
    let text = if told {
        "I told the owner. Agree on the deal here in the thread. DMs are only for addresses, payment details, phone numbers and tracking."
    } else {
        "You are on the owner's list, but I couldn't write in the thread. Tell them here yourself."
    };
    cx.interaction
        .edit_response(http, EditInteractionResponse::new().content(text))
        .await?;
    Ok(())
}

async fn show_history(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let listing = here(cx).await?;
    let trades = history::load(&cx.app.db, listing.member()).await?;
    let text =
        format!("<@{}>: {}", user_id(listing.owner), history::line(&trades, None));
    respond(cx, Reply::new(text).private()).await
}

async fn report(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    here(cx).await?;
    respond(cx, CreateInteractionResponse::Modal(modals::report())).await
}

const fn sold_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Sell => "Sold",
        Kind::Trade => "Traded",
        Kind::Buy => "Bought",
    }
}

async fn manage(
    cx: &ComponentCtx<'_>,
    listing: &Listing,
) -> Result<(), HandlerError> {
    let link =
        listing.thread.map_or_default(|thread| thread_link(listing.guild, thread));
    let id = listing.id;
    let close = button(format!("{}{id}", ids::CLOSE), "Close", ButtonStyle::Danger);
    let reply = match listing.status {
        Status::Open => {
            let after = if listing.kind == Kind::Buy {
                "Press Bought once the item has arrived."
            } else {
                "Press the second button once you have a deal."
            };
            Reply::new(format!("{link}\n{after} New photos or a new video need a new post."))
                .button(button(
                    format!("{}{id}", ids::EDIT),
                    "Edit",
                    ButtonStyle::Primary,
                ))
                .button(button(
                    format!("{}{id}", ids::SOLD),
                    sold_label(listing.kind),
                    ButtonStyle::Success,
                ))
                .button(close)
        },
        Status::Pending => Reply::new(format!(
            "{link}\nThis post waits for an answer. It opens again if they say it wasn't them."
        ))
        .button(close),
        Status::Posting | Status::Closed => return Err(Refusal::Closed.into()),
    };
    respond(cx, reply.private()).await
}

async fn edit(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let listing = own_numbered(cx).await?;
    if listing.status != Status::Open {
        return Err(Refusal::NotOpen.into());
    }
    let mut details = listing.details();
    if cx.interaction.data.custom_id.ends_with(ids::FIX) {
        let form = store::edit_form(listing.id);
        let draft = store::edit_draft(listing.member(), &form);
        let saved = drafts::load(&cx.app.db, draft).await?;
        if let Some(saved) = saved.and_then(|it| serde_json::from_value(it).ok()) {
            details = saved;
        }
    }
    let modal = modals::edit(listing.id, listing.kind, &details, listing.terms);
    respond(cx, CreateInteractionResponse::Modal(modal)).await
}

async fn sold(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let listing = own_numbered(cx).await?;
    if listing.status != Status::Open {
        return Err(Refusal::NotOpen.into());
    }
    let modal = modals::sold(listing.id, listing.kind);
    respond(cx, CreateInteractionResponse::Modal(modal)).await
}

async fn close_post(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let listing = own_numbered(cx).await?;
    if !cx.interaction.data.custom_id.ends_with(ids::SURE) {
        let id = format!("{}{}{}", ids::CLOSE, listing.id, ids::SURE);
        let reply = Reply::new(
            "Close this post? You can't open it again. A trade that waits for an answer can still be confirmed.",
        )
        .button(button(id, "Close it", ButtonStyle::Danger));
        return respond(cx, reply.update()).await;
    }

    close::one(&cx.app.db, listing.id, CloseReason::Withdrawn)
        .await?
        .ok_or(Refusal::Closed)?;
    respond(cx, Reply::new("Your post is closed.").update()).await
}

async fn renew(cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
    let id = ids::number(&cx.interaction.data.custom_id).ok_or(Refusal::NoPost)?;
    let listing = store::get(&cx.app.db, id)
        .await?
        .filter(|listing| listing.slot == cx.me.slot)
        .ok_or(Refusal::NoPost)?;
    let listing = own(cx, listing)?;
    check_on(cx, listing.guild).await?;

    let mut tx = cx.app.db.begin().await?;
    let until = store::renew(&mut *tx, id).await?.ok_or(Refusal::Closed)?;
    let entry =
        Entry::new("Post renewed").member("Owner", listing.owner).listing(&listing);
    let key = format!("renewed:{}", cx.interaction.id);
    log::write(&mut tx, listing.guild, listing.slot, &key, &entry).await?;
    tx.commit().await?;

    let content = format!(
        "{}\n**Renewed.** It stays up until <t:{}:D>, and longer when you write in it.",
        cx.interaction.message.content,
        until.as_second()
    );
    respond(cx, Reply::new(content).update()).await
}

async fn check_on(cx: &ComponentCtx<'_>, guild: i64) -> Result<(), HandlerError> {
    let states = cx.app.modules.states(guild, cx.me.slot).await?;
    if states.get(ID) == Some(&false) {
        return Err(Refusal::Off.into());
    }
    Ok(())
}

async fn settle(cx: &ComponentCtx<'_>, answer: Answer) -> Result<(), HandlerError> {
    let id = ids::number(&cx.interaction.data.custom_id).ok_or(Refusal::Settled)?;
    let trade = store::trade(&cx.app.db, id)
        .await?
        .filter(|trade| trade.slot == cx.me.slot)
        .ok_or(Refusal::Settled)?;
    let user = as_i64(cx.interaction.user().id.get());
    if trade.partner != user {
        return Err(Refusal::NotAsked.into());
    }
    check_on(cx, trade.guild).await?;

    let mut tx = cx.app.db.begin().await?;
    let title = match answer {
        Answer::Confirm => "Trade confirmed",
        Answer::NotMe => "Trade declined",
    };
    let entry = log::sides(&mut tx, &trade, Entry::new(title)).await?;
    match store::answer(&mut tx, id, user, answer).await? {
        Settled::Done(_) => {},
        Settled::Already => return Err(Refusal::Settled.into()),
        Settled::NotAsked => return Err(Refusal::NotAsked.into()),
        Settled::Restricted => return Err(Refusal::OneBlocked.into()),
    }
    let listing = store::get(&mut *tx, trade.listing).await?;
    let entry = match &listing {
        Some(listing) => entry.listing(listing),
        None => entry,
    };
    let key = format!("settled:{id}");
    log::write(&mut tx, trade.guild, trade.slot, &key, &entry).await?;
    tx.commit().await?;

    // The buttons go, and the question stays readable.
    let outcome = match answer {
        Answer::Confirm => "Confirmed.",
        Answer::NotMe => "Answered: not me.",
    };
    let content = format!("{}\n**{outcome}**", cx.interaction.message.content);
    let message = CreateInteractionResponseMessage::new()
        .content(content)
        .components(Vec::new())
        .allowed_mentions(CreateAllowedMentions::new());
    let answered = cx
        .interaction
        .create_response(
            &cx.ctx.http,
            CreateInteractionResponse::UpdateMessage(message),
        )
        .await;

    if let Some(listing) = listing {
        let (owner, partner) = (user_id(trade.owner), user_id(trade.partner));
        let text = match (answer, listing.status) {
            (Answer::Confirm, _) => format!(
                "<@{owner}>, <@{partner}> confirmed the trade. It counts for both of you."
            ),
            (Answer::NotMe, Status::Open) => format!(
                "<@{owner}>, <@{partner}> says this trade wasn't with them, so it doesn't count. The post is open."
            ),
            (Answer::NotMe, Status::Posting | Status::Pending | Status::Closed) => {
                format!(
                    "<@{owner}>, <@{partner}> says this trade wasn't with them, so it doesn't count."
                )
            },
        };
        say(&cx.ctx.http, &listing, text, vec![owner]).await;
    }
    answered.map_err(HandlerError::from)
}
