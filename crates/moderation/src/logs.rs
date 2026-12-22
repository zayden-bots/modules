use std::fmt;

use serenity::all::{
    CreateComponent,
    CreateEmbed,
    CreateEmbedFooter,
    Permissions,
    UserId,
};
use zayden_core::paginate::{Nav, nav_row, parse_page};

use crate::InfractionRow;

pub const PREFIX: &str = "modlogs:";
pub const MAX_PAGE: u32 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogFilter {
    #[default]
    Recent,
    All,
}

impl LogFilter {
    #[must_use]
    pub const fn is_recent(self) -> bool {
        matches!(self, Self::Recent)
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Recent => "Last 6 months",
            Self::All => "All time",
        }
    }
}

/// One page of a member's logs. The guild always comes from the interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogsId {
    pub user: UserId,
    pub filter: LogFilter,
    pub page: u32,
}

impl LogsId {
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let parts: Vec<&str> = input.split(':').collect();
        let ["modlogs", "1", user, filter, page] = *parts.as_slice() else {
            return None;
        };
        Some(Self {
            user: parse_user(user)?,
            filter: match filter {
                "r" => LogFilter::Recent,
                "a" => LogFilter::All,
                _ => return None,
            },
            page: parse_page(page, MAX_PAGE)?,
        })
    }
}

impl fmt::Display for LogsId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let filter = match self.filter {
            LogFilter::Recent => "r",
            LogFilter::All => "a",
        };
        write!(f, "{PREFIX}1:{}:{filter}:{}", self.user.get(), self.page)
    }
}

fn parse_user(s: &str) -> Option<UserId> {
    if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // `UserId::new` panics on `u64::MAX`.
    s.parse().ok().filter(|id| *id != u64::MAX).map(UserId::new)
}

/// Whoever ran the command may page it even without the permission, because
/// a server can grant `/moderator` through Discord's command settings.
#[must_use]
pub fn may_turn_page(
    user: UserId,
    permissions: Option<Permissions>,
    ran_by: Option<UserId>,
) -> bool {
    ran_by == Some(user)
        || permissions.is_some_and(|permissions| {
            permissions.intersects(
                Permissions::MODERATE_MEMBERS.union(Permissions::ADMINISTRATOR),
            )
        })
}

pub fn render(
    title: String,
    id: LogsId,
    rows: &[InfractionRow],
    has_next: bool,
) -> (CreateEmbed<'static>, Vec<CreateComponent<'static>>) {
    let mut embed = CreateEmbed::new()
        .title(title)
        .fields(
            rows.iter().map(|row| (format!("Case #{}", row.id), case(row), false)),
        )
        .footer(CreateEmbedFooter::new(format!(
            "Page {} · {}",
            id.page,
            id.filter.label()
        )));
    if rows.is_empty() {
        embed = embed.description("Nothing on this page.");
    }

    let has_next = has_next && id.page < MAX_PAGE;
    if id.page <= 1 && !has_next {
        return (embed, Vec::new());
    }
    let to = |page| LogsId { page, ..id }.to_string();
    let nav = nav_row(Nav {
        prev: to(id.page.saturating_sub(1).max(1)),
        me: None,
        next: to(id.page.saturating_add(1)),
        page: id.page,
        has_next,
    });
    (embed, vec![CreateComponent::ActionRow(nav)])
}

fn case(row: &InfractionRow) -> String {
    format!(
        "**Type:** {}\n**User:** ({}) {}\n**Moderator:** ({}) {}\n**Reason:** {}",
        row.infraction_type,
        row.user_id,
        row.username,
        row.moderator_id,
        row.moderator_username,
        row.reason,
    )
}
