use async_trait::async_trait;
use contracts::{ContractError, Kinship, Relation};
use serenity::all::{GuildId, UserId};
use sqlx::PgConnection;
use zayden_core::{as_i64, as_u64};

use crate::manager::partner_ids;

pub struct FamilyKinship;

#[async_trait]
impl Kinship for FamilyKinship {
    async fn relation(
        &self,
        conn: &mut PgConnection,
        guild: GuildId,
        a: UserId,
        b: UserId,
    ) -> Result<Relation, ContractError> {
        let row = sqlx::query!(
            r#"SELECT
                EXISTS (
                    SELECT 1 FROM family_blocks
                    WHERE guild_id = $1
                        AND ((user_id = $2 AND blocked_id = $3)
                            OR (user_id = $3 AND blocked_id = $2))
                ) AS "blocked!",
                EXISTS (
                    SELECT 1 FROM family_parent_child
                    WHERE guild_id = $1
                        AND ((parent_id = $2 AND child_id = $3)
                            OR (parent_id = $3 AND child_id = $2))
                ) AS "parent_child!",
                EXISTS (
                    SELECT 1 FROM family_partners
                    WHERE guild_id = $1
                        AND user_id = LEAST($2::bigint, $3::bigint)
                        AND partner_id = GREATEST($2::bigint, $3::bigint)
                ) AS "partners!""#,
            as_i64(guild.get()),
            as_i64(a.get()),
            as_i64(b.get()),
        )
        .fetch_one(conn)
        .await?;

        Ok(if row.blocked {
            Relation::Blocked
        } else if row.parent_child {
            Relation::ParentChild
        } else if row.partners {
            Relation::Partners
        } else {
            Relation::None
        })
    }

    async fn partners(
        &self,
        conn: &mut PgConnection,
        guild: GuildId,
        user: UserId,
    ) -> Result<Vec<UserId>, ContractError> {
        let mut ids =
            partner_ids(conn, as_i64(guild.get()), as_i64(user.get())).await?;
        ids.sort_unstable();

        Ok(ids.into_iter().map(|id| UserId::new(as_u64(id))).collect())
    }
}
