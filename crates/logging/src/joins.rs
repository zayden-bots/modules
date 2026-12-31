use serenity::all::{Colour, GuildId, Member, Timestamp, User};
use zayden_app::mod_log::{Source, channel};
use zayden_app::state::AppState;
use zayden_core::as_i64;
use zayden_core::mod_log::Entry;

use crate::change::{DAY, roughly};
use crate::queue::{Actor, Item};

pub async fn joined(app: &AppState, member: &Member) -> sqlx::Result<Option<Item>> {
    let at = member.joined_at.unwrap_or_else(Timestamp::now);
    let guild = as_i64(member.guild_id.get());
    if channel(&app.db, guild, Source::Joins).await?.is_none() {
        return Ok(None);
    }
    let young_days = app.settings.logging.get(guild).await?.young_account_days;

    let user = &member.user;
    let made = user.id.created_at().unix_timestamp();
    let age = u64::try_from(at.unix_timestamp() - made).unwrap_or(0);
    let young = age < u64::try_from(young_days).unwrap_or(0) * DAY;
    let (title, colour) = match (user.bot(), young) {
        (true, _) => ("Bot joined", Colour::BLURPLE),
        (false, true) => ("New account joined", Colour::ORANGE),
        (false, false) => ("Member joined", Colour::BLURPLE),
    };
    let entry = named(Entry::new(title).colour(colour), user)
        .line("Account made", format!("<t:{made}:D>, {} old", roughly(age)));
    Ok(Some(item(user, entry, at)))
}

pub async fn left(
    app: &AppState,
    guild: GuildId,
    user: &User,
) -> sqlx::Result<Option<Item>> {
    let at = Timestamp::now();
    let guild = as_i64(guild.get());
    if channel(&app.db, guild, Source::Joins).await?.is_none() {
        return Ok(None);
    }
    let title = if user.bot() { "Bot left" } else { "Member left" };
    let entry = named(Entry::new(title).colour(Colour::LIGHT_GREY), user);
    Ok(Some(item(user, entry, at)))
}

fn named(entry: Entry, user: &User) -> Entry {
    entry.named("Member", as_i64(user.id.get()), &user.name)
}

fn item(user: &User, entry: Entry, at: Timestamp) -> Item {
    Item { source: Source::Joins, by: Some(Actor::seen(user)), entry: entry.at(at) }
}
