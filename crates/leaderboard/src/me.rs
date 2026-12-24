use std::future::ready;
use std::sync::Arc;

use contracts::{
    BoardDef,
    BoardGroup,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    Place,
    ScopeKind,
};
use futures::{StreamExt, stream};
use serenity::all::{Colour, CreateEmbed, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

use crate::render::medal;

const CONCURRENT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ranked {
    pub rank: u64,
    pub group: &'static BoardGroup,
    pub board: &'static BoardDef,
}

fn is_listed(board: &BoardDef) -> bool {
    board.ranks_users
        && board.scopes.contains(&ScopeKind::Server)
        && board.periods.contains(&BoardPeriod::All)
}

async fn rank_on(
    pool: &PgPool,
    provider: Arc<dyn BoardProvider>,
    query: BoardQuery,
    user: UserId,
) -> Option<Ranked> {
    match provider.rank_of(pool, &query, user).await {
        Ok(rank) => {
            Some(Ranked { rank: rank?, group: provider.group(), board: query.board })
        },
        Err(error) => {
            tracing::warn!(?error, board = query.board.key, "board rank failed");
            None
        },
    }
}

/// The member's all-time server ranks, in provider order; a failing board is
/// skipped.
pub async fn ranks(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: UserId,
    providers: Vec<(&'static str, Arc<dyn BoardProvider>)>,
) -> Vec<Ranked> {
    let lookups: Vec<_> = providers
        .into_iter()
        .flat_map(|(_, provider)| {
            let boards = provider.boards().iter().filter(|board| is_listed(board));
            boards.map(move |board| {
                let query = BoardQuery {
                    slot,
                    board,
                    place: Place::Server(guild),
                    period: BoardPeriod::All,
                    start: None,
                    page: 1,
                };
                rank_on(pool, Arc::clone(&provider), query, user)
            })
        })
        .collect();
    stream::iter(lookups).buffered(CONCURRENT).filter_map(ready).collect().await
}

pub(crate) fn capitalised(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

pub fn render(mut ranked: Vec<Ranked>) -> CreateEmbed<'static> {
    ranked.sort_by_key(|entry| entry.rank);
    let lines: Vec<_> = ranked
        .iter()
        .map(|entry| {
            format!(
                "{} {} {} · {}",
                medal(entry.rank),
                entry.board.emoji,
                capitalised(entry.group.name),
                entry.board.label
            )
        })
        .collect();
    let description = if lines.is_empty() {
        "You're not on any board here yet.".to_owned()
    } else {
        lines.join("\n")
    };
    CreateEmbed::new()
        .title("📊 Your ranks · This server")
        .description(description)
        .colour(Colour::TEAL)
}
