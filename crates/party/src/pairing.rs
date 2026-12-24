use contracts::{ContractError, Kinship, Relation};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use tracing::error;
use zayden_core::Capabilities;

/// What `ship` makes of how two members are related.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pairing {
    Open,
    Partners,
    Refused,
    Unknown,
}

impl Pairing {
    /// The answer instead of a result; it never says why.
    #[must_use]
    pub const fn refusal(self) -> Option<&'static str> {
        match self {
            Self::Open | Self::Partners => None,
            Self::Refused => {
                Some("I'm sitting this one out. Try shipping someone else!")
            },
            Self::Unknown => {
                Some("My crystal ball is foggy. Try again in a moment.")
            },
        }
    }
}

async fn read(
    caps: &Capabilities,
    pool: &PgPool,
    guild: GuildId,
    a: UserId,
    b: UserId,
) -> Result<Pairing, ContractError> {
    let mut pairing = Pairing::Open;
    // Asked even while the providing module is off: turning it off must not lift a
    // refusal.
    let providers = caps.offered::<dyn Kinship>();
    if a == b || providers.is_empty() {
        return Ok(pairing);
    }
    let mut conn = pool.acquire().await?;
    for (_, kinship) in providers {
        match kinship.relation(&mut conn, guild, a, b).await? {
            Relation::Blocked | Relation::ParentChild => {
                return Ok(Pairing::Refused);
            },
            Relation::Partners => pairing = Pairing::Partners,
            Relation::None => {},
        }
    }
    Ok(pairing)
}

pub async fn pairing(
    caps: &Capabilities,
    pool: &PgPool,
    guild: GuildId,
    a: UserId,
    b: UserId,
) -> Pairing {
    read(caps, pool, guild, a, b).await.unwrap_or_else(|error| {
        error!(%error, guild_id = %guild, "reading a relation failed");
        Pairing::Unknown
    })
}
