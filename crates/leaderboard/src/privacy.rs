use std::collections::HashSet;

pub use contracts::privacy::HIDDEN;
use contracts::privacy::{LEADERBOARDS, named_on_boards};
use contracts::{Place, PrivacyFeature, PrivacySource};
use serenity::all::UserId;
use sqlx::PgPool;
use tracing::error;

use crate::error::{LeaderboardError, Result};

static FEATURES: [&PrivacyFeature; 1] = [&LEADERBOARDS];

pub struct LeaderboardPrivacy;

impl PrivacySource for LeaderboardPrivacy {
    fn features(&self) -> &'static [&'static PrivacyFeature] {
        &FEATURES
    }
}

/// Who sees an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    Everyone,
    /// One member, who sees their own name even when it is hidden from others.
    Only(UserId),
}

impl Audience {
    /// Who may see the place of `target` when `viewer` asks for it.
    pub async fn of(
        pool: &PgPool,
        place: Place,
        viewer: UserId,
        target: UserId,
    ) -> Result<Self> {
        if viewer == target {
            let named = named(pool, place, &[viewer]).await.contains(&viewer);
            return Ok(if named { Self::Everyone } else { Self::Only(viewer) });
        }
        if named_on_boards(pool, place.guild(), &[target]).await?.contains(&target) {
            Ok(Self::Everyone)
        } else {
            Err(LeaderboardError::Hidden)
        }
    }

    pub(crate) fn is(self, user: UserId) -> bool {
        self == Self::Only(user)
    }
}

/// Which of `users` may be named; nobody when that can't be read.
pub(crate) async fn named(
    pool: &PgPool,
    place: Place,
    users: &[UserId],
) -> HashSet<UserId> {
    named_on_boards(pool, place.guild(), users).await.unwrap_or_else(|error| {
        error!(?error, "leaderboard privacy unreadable; hiding every member");
        HashSet::new()
    })
}
