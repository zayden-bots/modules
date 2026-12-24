use contracts::{ContractError, Kinship, LevelReader, privacy};
use serenity::all::{GuildId, Mentionable, UserId};
use sqlx::PgPool;
use tracing::warn;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, Scope};

use crate::kind::GreetingKind;
use crate::settings::render;

const PARTNER: &str = "{partner}";
const LEVEL: &str = "{level}";

/// What both greeting messages can use, each with the explanation staff see.
pub const VARIABLES: &[(&str, &str)] = &[
    (
        "{user}",
        "mentions the person being greeted, or the sender when the command is run \
         without a user.",
    ),
    ("{author}", "mentions whoever ran the command."),
    (
        PARTNER,
        "mentions the greeted person's partners in this server. The line is left \
         out if they have none or keep their family private.",
    ),
    (
        LEVEL,
        "the greeted person's level in this server. The line is left out if they \
         have none or keep it private.",
    ),
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Values {
    pub partners: Vec<UserId>,
    pub level: Option<i32>,
}

impl Values {
    /// Looks up only what `template` names. Anything unreadable has no value.
    pub async fn load(
        template: &str,
        pool: &PgPool,
        caps: &Capabilities,
        slot: Slot,
        guild: GuildId,
        target: UserId,
    ) -> Self {
        let mut values = Self::default();

        if template.contains(PARTNER) {
            values.partners = partners(pool, caps, slot, guild, target)
                .await
                .unwrap_or_else(|error| {
                    warn!(?error, "could not read partners for a greeting");
                    Vec::new()
                });
        }

        if template.contains(LEVEL) {
            values.level = level(pool, caps, slot, guild, target)
                .await
                .unwrap_or_else(|error| {
                    warn!(?error, "could not read a level for a greeting");
                    None
                });
        }

        values
    }

    fn covers(&self, line: &str) -> bool {
        (!self.partners.is_empty() || !line.contains(PARTNER))
            && (self.level.is_some() || !line.contains(LEVEL))
    }

    fn fill(&self, template: &str) -> String {
        let partners = self
            .partners
            .iter()
            .map(|partner| partner.mention().to_string())
            .collect::<Vec<_>>()
            .join(" and ");
        let level = self.level.map_or_else(String::new, |level| level.to_string());

        template.replace(PARTNER, &partners).replace(LEVEL, &level)
    }
}

/// Leaves out each line naming a variable without a value, and uses the default
/// message of `kind` when that leaves nothing.
#[must_use]
pub fn compose(
    template: &str,
    kind: GreetingKind,
    target: UserId,
    invoker: UserId,
    values: &Values,
) -> String {
    let kept = template
        .lines()
        .filter(|line| values.covers(line))
        .collect::<Vec<_>>()
        .join("\n");

    let text = if kept.trim().is_empty() {
        kind.default_message().to_string()
    } else {
        values.fill(&kept)
    };

    render(&text, target, invoker)
}

async fn partners(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    guild: GuildId,
    target: UserId,
) -> Result<Vec<UserId>, ContractError> {
    let scope = Scope::new(Some(guild), slot);
    let Some(kinship) = caps.get::<dyn Kinship>(scope).await else {
        return Ok(Vec::new());
    };
    let Some(feature) = privacy::section_feature(caps, "profile.family") else {
        return Ok(Vec::new());
    };
    if !privacy::is_allowed(pool, feature, target).await? {
        return Ok(Vec::new());
    }

    let mut partners =
        kinship.partners(&mut *pool.acquire().await?, guild, target).await?;
    let sharing = privacy::allowed(pool, feature, &partners).await?;
    partners.retain(|partner| sharing.contains(partner));

    Ok(partners)
}

async fn level(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    guild: GuildId,
    target: UserId,
) -> Result<Option<i32>, ContractError> {
    let scope = Scope::new(Some(guild), slot);
    let Some(levels) = caps.get::<dyn LevelReader>(scope).await else {
        return Ok(None);
    };
    let Some(feature) = privacy::section_feature(caps, "profile.levels") else {
        return Ok(None);
    };
    if !privacy::is_allowed(pool, feature, target).await? {
        return Ok(None);
    }

    let level =
        levels.guild_level(&mut *pool.acquire().await?, slot, guild, target).await?;

    Ok((level > 0).then_some(level))
}
