use std::collections::BTreeMap;

use async_trait::async_trait;
use contracts::profile::Badge;
use contracts::{
    ContractError,
    PrivacyFeature,
    PrivacyGroup,
    ProfileSection,
    Section,
    SectionCx,
    SectionInfo,
    StatInfo,
    StatRef,
};
use sqlx::{Connection, PgConnection, PgExecutor};
use zayden_app::applications::Slot;
use zayden_core::as_i64;

use crate::error::BadgeError;
use crate::rules::{goal, lock_guild};

pub const MAX_BADGES: i64 = 25;
pub const MAX_NAME: usize = 24;

const MAX_COLOUR: i32 = 0xff_ffff;

/// A name members carry while a stat is at or above a goal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildBadge {
    pub id: i64,
    pub stat: String,
    pub threshold: i64,
    pub name: String,
    /// 0xRRGGBB.
    pub colour: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct NewBadge<'a> {
    pub guild: i64,
    pub slot: Slot,
    pub stat: &'a StatInfo,
    /// Ignored for a yes/no stat.
    pub threshold: i64,
    pub name: &'a str,
    /// 0xRRGGBB.
    pub colour: i32,
    pub created_by: i64,
}

/// Lowest goal first within a stat.
pub async fn list(
    executor: impl PgExecutor<'_>,
    guild: i64,
    slot: Slot,
) -> sqlx::Result<Vec<GuildBadge>> {
    sqlx::query_as!(
        GuildBadge,
        "SELECT id, stat, threshold, name, colour FROM guild_badges
         WHERE guild_id = $1 AND slot = $2
         ORDER BY stat, threshold, id",
        guild,
        slot.as_str()
    )
    .fetch_all(executor)
    .await
}

pub async fn add(
    conn: &mut PgConnection,
    new: &NewBadge<'_>,
) -> Result<i64, BadgeError> {
    let name = new.name.trim();
    if !(1..=MAX_NAME).contains(&name.chars().count())
        || name.chars().any(char::is_control)
    {
        return Err(BadgeError::Name);
    }
    if !(0..=MAX_COLOUR).contains(&new.colour) {
        return Err(BadgeError::Colour);
    }
    let threshold = goal(new.stat, Some(new.threshold))
        .filter(|threshold| *threshold > 0)
        .ok_or(BadgeError::Threshold)?;

    let mut tx = conn.begin().await?;
    lock_guild(&mut tx, new.guild).await?;
    let saved = sqlx::query!(
        r#"SELECT count(*) AS "count!",
                  COALESCE(bool_or(name = $3), FALSE) AS "exists!"
           FROM guild_badges WHERE guild_id = $1 AND slot = $2"#,
        new.guild,
        new.slot.as_str(),
        name
    )
    .fetch_one(&mut *tx)
    .await?;
    if saved.exists {
        return Err(BadgeError::Exists);
    }
    if saved.count >= MAX_BADGES {
        return Err(BadgeError::Full);
    }

    let id = sqlx::query_scalar!(
        "INSERT INTO guild_badges
             (guild_id, slot, stat, threshold, name, colour, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         RETURNING id",
        new.guild,
        new.slot.as_str(),
        new.stat.key,
        threshold,
        name,
        new.colour,
        new.created_by
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn remove(
    executor: impl PgExecutor<'_>,
    guild: i64,
    slot: Slot,
    id: i64,
) -> sqlx::Result<bool> {
    let removed = sqlx::query!(
        "DELETE FROM guild_badges WHERE id = $1 AND guild_id = $2 AND slot = $3",
        id,
        guild,
        slot.as_str()
    )
    .execute(executor)
    .await?
    .rows_affected();
    Ok(removed > 0)
}

static INFO: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.badges",
        label: "Badges",
        description: "The badges you earned in this server.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 200,
};

/// The highest badge a member reached on each stat.
pub struct BadgesSection;

#[async_trait]
impl ProfileSection for BadgesSection {
    fn info(&self) -> &'static SectionInfo {
        &INFO
    }

    async fn section(
        &self,
        cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        let mut conn = cx.pool.acquire().await?;
        let guild = as_i64(cx.guild.get());
        let mut by_stat: BTreeMap<String, Vec<GuildBadge>> = BTreeMap::new();
        for badge in list(&mut *conn, guild, cx.slot).await? {
            by_stat.entry(badge.stat.clone()).or_default().push(badge);
        }

        let mut badges = Vec::new();
        for (stat, offered) in by_stat {
            let Some(source) = cx
                .stats
                .iter()
                .find(|source| source.stats().iter().any(|info| info.key == stat))
            else {
                continue;
            };
            let of = StatRef { slot: cx.slot, guild: cx.guild, stat: &stat };
            let value = source.value(&mut conn, of, cx.user).await?;
            badges.extend(
                offered.into_iter().rfind(|badge| badge.threshold <= value).map(
                    |badge| Badge {
                        label: badge.name,
                        colour: badge.colour.cast_unsigned(),
                    },
                ),
            );
        }
        Ok((!badges.is_empty()).then(|| Section { badges, ..Section::default() }))
    }
}
