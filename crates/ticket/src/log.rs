use serenity::all::{GuildId, ThreadId, UserId};
use sqlx::PgPool;
use tracing::warn;
use zayden_app::mod_log::Source;
use zayden_core::mod_log::{self, Entry};
use zayden_core::{Identity, as_i64, escape_markdown};

use crate::state::retitle;

#[derive(Debug, Clone, Copy)]
pub struct TicketRef<'a> {
    pub guild: GuildId,
    pub thread: ThreadId,
    pub name: Option<&'a str>,
    pub opener: Option<UserId>,
}

impl TicketRef<'_> {
    #[must_use]
    pub fn entry(&self, title: &'static str) -> Entry {
        let name = self.name.map(|name| retitle(name, ""));
        let name = name.filter(|name| !name.trim().is_empty());
        let link =
            format!("https://discord.com/channels/{}/{}", self.guild, self.thread);
        let ticket = name.map_or_else(
            || link.clone(),
            |name| format!("[{}]({link})", escape_markdown(&name)),
        );
        let entry = Entry::new(title).line("Ticket", ticket);
        match self.opener {
            Some(opener) => entry.member("Opened by", as_i64(opener.get())),
            None => entry,
        }
    }
}

pub(crate) async fn write(
    pool: &PgPool,
    me: Identity,
    guild: GuildId,
    key: &str,
    entry: &Entry,
) {
    let written = match pool.acquire().await {
        Ok(mut conn) => {
            let (guild, source) = (as_i64(guild.get()), Source::Tickets);
            mod_log::write(&mut conn, guild, me.slot, source, key, entry.post())
                .await
        },
        Err(error) => Err(error),
    };
    if let Err(error) = written {
        warn!(?error, %guild, key, "ticket not logged");
    }
}
