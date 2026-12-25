use contracts::Bump;
use jiff_sqlx::{Timestamp, ToSqlx};
use serenity::all::UserId;
use sqlx::{FromRow, PgPool};
use zayden_app::applications::Slot;
use zayden_app::ledger;
use zayden_app::parents::ensure_user;

use crate::GoldStarError;
use crate::projection::{GIVEN, RECEIVED};

#[derive(FromRow)]
pub struct GoldStarRow {
    pub id: i64,
    pub number_of_stars: i32,
    pub given_stars: i32,
    pub received_stars: i32,
    pub last_free_star: Timestamp,
}

impl GoldStarRow {
    pub fn new(user_id: impl Into<i64>) -> Self {
        Self {
            id: user_id.into(),
            number_of_stars: 0,
            given_stars: 0,
            received_stars: 0,
            last_free_star: jiff::Timestamp::default().to_sqlx(),
        }
    }

    pub async fn get_row(
        pool: &PgPool,
        slot: Slot,
        user_id: impl Into<i64> + Send,
    ) -> sqlx::Result<Option<Self>> {
        let user_id = user_id.into();
        sqlx::query_as!(
            Self,
            r#"SELECT
                id,
                number_of_stars,
                given_stars,
                received_stars,
                last_free_star AS "last_free_star: Timestamp"
               FROM gold_stars
               WHERE slot = $1 AND id = $2"#,
            slot.as_str(),
            user_id
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn give_star(
        pool: &PgPool,
        slot: Slot,
        author_id: UserId,
        author_name: &str,
        target_id: UserId,
        target_name: &str,
    ) -> Result<i32, GoldStarError> {
        let author_id = author_id.get().cast_signed();
        let target_id = target_id.get().cast_signed();

        let mut tx = pool.begin().await?;

        ensure_user(&mut *tx, author_id, author_name).await?;

        sqlx::query!(
            "INSERT INTO gold_stars (slot, id, last_free_star) VALUES ($1, $2, to_timestamp(0)) \
             ON CONFLICT (slot, id) DO NOTHING",
            slot.as_str(),
            author_id
        )
        .execute(&mut *tx)
        .await?;

        let author = sqlx::query!(
            r#"SELECT
                number_of_stars,
                (last_free_star + INTERVAL '24 hours') <= now() AS "free_star!",
                EXTRACT(EPOCH FROM last_free_star + INTERVAL '24 hours')::bigint AS "next_free_star!"
               FROM gold_stars
               WHERE slot = $1 AND id = $2
               FOR UPDATE"#,
            slot.as_str(),
            author_id
        )
        .fetch_one(&mut *tx)
        .await?;

        if author.number_of_stars < 1 && !author.free_star {
            return Err(GoldStarError::NoStars(author.next_free_star));
        }

        if author.free_star {
            sqlx::query!(
                "UPDATE gold_stars SET given_stars = given_stars + 1, last_free_star = now() \
                 WHERE slot = $1 AND id = $2",
                slot.as_str(),
                author_id
            )
            .execute(&mut *tx)
            .await?;
        } else {
            let debit = sqlx::query!(
                "UPDATE gold_stars SET number_of_stars = number_of_stars - 1, given_stars = given_stars + 1 \
                 WHERE slot = $1 AND id = $2 AND number_of_stars >= 1",
                slot.as_str(),
                author_id
            )
            .execute(&mut *tx)
            .await?;

            if debit.rows_affected() != 1 {
                return Err(GoldStarError::NoStars(author.next_free_star));
            }
        }

        ensure_user(&mut *tx, target_id, target_name).await?;

        let target = sqlx::query!(
            r#"INSERT INTO gold_stars (slot, id, number_of_stars, received_stars, last_free_star)
               VALUES ($1, $2, 1, 1, to_timestamp(0))
               ON CONFLICT (slot, id) DO UPDATE SET
                   number_of_stars = gold_stars.number_of_stars + 1,
                   received_stars = gold_stars.received_stars + 1
               RETURNING number_of_stars"#,
            slot.as_str(),
            target_id
        )
        .fetch_one(&mut *tx)
        .await?;

        ledger::add(&mut tx, slot, None, None, &[
            Bump { user: author_id, stat: GIVEN, amount: 1 },
            Bump { user: target_id, stat: RECEIVED, amount: 1 },
        ])
        .await?;

        tx.commit().await?;

        Ok(target.number_of_stars)
    }
}
