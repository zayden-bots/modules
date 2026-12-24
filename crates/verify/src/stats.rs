use async_trait::async_trait;
use contracts::{ContractError, StatChange, StatInfo, StatRef, StatSource, stats};
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::role_grants::Source;
use zayden_core::{Capabilities, as_i64, as_u64};

use crate::RULE;

pub static VERIFIED: StatInfo = StatInfo {
    key: "verify.verified",
    label: "Verified",
    prefix: "",
    suffix: "",
    flag: true,
};

static STATS: [StatInfo; 1] = [VERIFIED];

/// 1 while the member holds a verification grant, else 0.
pub struct VerifyStats;

#[async_trait]
impl StatSource for VerifyStats {
    fn stats(&self) -> &'static [StatInfo] {
        &STATS
    }

    async fn value(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        user: UserId,
    ) -> Result<i64, ContractError> {
        let verified = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM role_grants
                   WHERE guild_id = $1 AND user_id = $2 AND slot = $3
                     AND source = $4 AND rule = $5) AS "verified!""#,
            as_i64(of.guild.get()),
            as_i64(user.get()),
            of.slot.as_str(),
            Source::Verify.as_str(),
            RULE
        )
        .fetch_one(conn)
        .await?;
        Ok(i64::from(verified))
    }

    async fn at_least(
        &self,
        conn: &mut PgConnection,
        of: StatRef<'_>,
        min: i64,
        after: i64,
        limit: i64,
    ) -> Result<Vec<(UserId, i64)>, ContractError> {
        if min > 1 {
            return Ok(Vec::new());
        }
        // One grant per role: a server that changed its role has some members twice.
        let users = sqlx::query_scalar!(
            "SELECT DISTINCT user_id FROM role_grants
             WHERE guild_id = $1 AND slot = $2 AND source = $3 AND rule = $4
               AND user_id > $5
             ORDER BY user_id
             LIMIT $6",
            as_i64(of.guild.get()),
            of.slot.as_str(),
            Source::Verify.as_str(),
            RULE,
            after,
            limit
        )
        .fetch_all(conn)
        .await?;
        Ok(users.into_iter().map(|user| (UserId::new(as_u64(user)), 1)).collect())
    }
}

/// Tells the listeners that a member is verified now.
pub(crate) async fn notify_verified(
    pool: &PgPool,
    caps: &Capabilities,
    slot: Slot,
    guild: GuildId,
    user: UserId,
) -> Result<(), ContractError> {
    let change =
        StatChange { slot, guild, user, stat: VERIFIED.key.to_owned(), value: 1 };
    let mut conn = pool.acquire().await?;
    stats::notify(&mut conn, caps, slot, guild, &[change]).await
}
