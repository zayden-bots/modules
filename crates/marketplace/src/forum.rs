use jiff::Timestamp;
use serenity::all::{
    ChannelId,
    CreateAllowedMentions,
    CreateMessage,
    ForumTagId,
    GuildId,
    Http,
    HttpError,
    JsonErrorCode,
    ThreadId,
    UserId,
};
use sqlx::PgPool;
use tracing::{debug, warn};
use zayden_app::config::MarketSettingsRow;
use zayden_core::{as_i64, as_u64, display_name, is_transient, serenity_to_jiff};

use crate::store::Listing;
use crate::{render, setup};

pub(crate) const fn thread_id(id: i64) -> ThreadId {
    ThreadId::new(as_u64(id))
}

pub(crate) const fn user_id(id: i64) -> UserId {
    UserId::new(as_u64(id))
}

const fn code(error: &serenity::Error) -> Option<&JsonErrorCode> {
    if let serenity::Error::Http(HttpError::UnsuccessfulRequest(response)) = error {
        Some(&response.error.code)
    } else {
        None
    }
}

pub(crate) const fn is_gone(error: &serenity::Error) -> bool {
    matches!(
        code(error),
        Some(&(JsonErrorCode::UnknownChannel | JsonErrorCode::UnknownMessage))
    )
}

pub(crate) const fn has_left(error: &serenity::Error) -> bool {
    matches!(
        code(error),
        Some(&(JsonErrorCode::UnknownMember | JsonErrorCode::UnknownUser))
    )
}

pub(crate) async fn tags(
    http: &Http,
    forum: ChannelId,
    listing: &Listing,
    settings: &MarketSettingsRow,
) -> serenity::Result<Vec<ForumTagId>> {
    let guild = GuildId::new(as_u64(listing.guild));
    let forum = forum.to_guild_channel(http, Some(guild)).await?;
    let known = setup::match_tags(&setup::available_tags(&forum), &settings.tags);
    let wanted = render::tags(listing, &known);
    Ok(forum
        .available_tags
        .iter()
        .map(|tag| tag.id)
        .filter(|id| wanted.contains(&as_i64(id.get())))
        .collect())
}

pub(crate) struct Owner {
    pub(crate) name: String,
    /// `None` for someone who left.
    pub(crate) joined: Option<Timestamp>,
}

pub(crate) async fn owner(
    http: &Http,
    listing: &Listing,
) -> serenity::Result<Owner> {
    let guild = GuildId::new(as_u64(listing.guild));
    let id = user_id(listing.owner);
    match http.get_member(guild, id).await {
        Ok(member) => Ok(Owner {
            name: display_name(&member.user, member.nick.as_deref()).to_owned(),
            joined: member.joined_at.and_then(|at| serenity_to_jiff(&at).ok()),
        }),
        Err(error) if is_transient(&error) => Err(error),
        Err(_) => {
            let user = http.get_user(id).await?;
            Ok(Owner { name: user.display_name().to_owned(), joined: None })
        },
    }
}

pub(crate) async fn say(
    http: &Http,
    listing: &Listing,
    content: String,
    users: Vec<UserId>,
) -> bool {
    let Some(thread) = listing.thread else {
        return false;
    };
    let message = CreateMessage::new()
        .content(content)
        .allowed_mentions(CreateAllowedMentions::new().users(users));
    match thread_id(thread).widen().send_message(http, message).await {
        Ok(_) => true,
        Err(error) => {
            warn!(?error, listing = listing.id, "nothing said in a market post");
            false
        },
    }
}

pub(crate) async fn dm(
    http: &Http,
    pool: &PgPool,
    user: UserId,
    message: CreateMessage<'_>,
) {
    let feature = &contracts::privacy::DIRECT_MESSAGES;
    // An error means nobody is messaged, rather than someone who opted out.
    match contracts::privacy::is_allowed(pool, feature, user).await {
        Ok(true) => {},
        Ok(false) => return,
        Err(error) => {
            warn!(?error, %user, "privacy choice not read, no DM sent");
            return;
        },
    }
    if let Err(error) = user.dm(http, message).await {
        debug!(?error, %user, "no DM about the marketplace");
    }
}
