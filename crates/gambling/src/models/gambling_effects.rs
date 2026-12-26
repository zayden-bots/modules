use jiff::Timestamp;
use serenity::all::UserId;
use sqlx::postgres::PgQueryResult;
use sqlx::postgres::types::PgInterval;
use sqlx::{Connection, PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, as_i64};

use crate::models::effects::get_effect;
use crate::models::gambling::GamblingManager;
use crate::shop::{ALL_INS, ShopItem};
use crate::{GamblingError, Result, ShopCurrency};

pub struct EffectsManager;

impl EffectsManager {
    pub async fn get_effects(
        conn: &mut PgConnection,
        slot: Slot,
        user_id: UserId,
    ) -> sqlx::Result<Vec<EffectsRow>> {
        sqlx::query_as!(
            EffectsRow,
            r#"SELECT DISTINCT ON (item_id) id, item_id, expiry as "expiry: jiff_sqlx::Timestamp" FROM gambling_effects WHERE slot = $1 AND user_id = $2"#,
            slot.as_str(),
            as_i64(user_id.get()),
        )
        .fetch_all(conn)
        .await
    }

    pub async fn get_effect(
        conn: &mut PgConnection,
        slot: Slot,
        user_id: UserId,
        effect: &str,
    ) -> sqlx::Result<Option<EffectsRow>> {
        sqlx::query_as!(
            EffectsRow,
            r#"SELECT DISTINCT ON (item_id) id, item_id, expiry as "expiry: jiff_sqlx::Timestamp" FROM gambling_effects WHERE slot = $1 AND user_id = $2 AND item_id = $3"#,
            slot.as_str(),
            as_i64(user_id.get()),
            effect
        )
        .fetch_optional(conn)
        .await
    }

    pub async fn add_effect(
        conn: &mut PgConnection,
        slot: Slot,
        user_id: UserId,
        item: &ShopItem<'_>,
    ) -> sqlx::Result<PgQueryResult> {
        let duration = item
            .effect_duration
            .map(|d| {
                PgInterval::try_from(d.unsigned_abs())
                    .map_err(|e| sqlx::Error::Protocol(e.to_string()))
            })
            .transpose()?;

        sqlx::query!(
            "INSERT INTO gambling_effects (slot, user_id, item_id, expiry)
            VALUES ($1, $2, $3, NOW() + $4)
            ON CONFLICT (slot, user_id, item_id)
            DO UPDATE SET
                expiry = GREATEST(gambling_effects.expiry + $4, EXCLUDED.expiry)",
            slot.as_str(),
            as_i64(user_id.get()),
            item.id,
            duration
        )
        .execute(conn)
        .await
    }

    pub async fn remove_effect(
        conn: &mut PgConnection,
        id: i32,
    ) -> sqlx::Result<PgQueryResult> {
        sqlx::query!(
            "DELETE FROM gambling_effects WHERE id = $1 AND (expiry <= NOW() OR expiry IS NULL)",
            id
        )
        .execute(conn)
        .await
    }

    pub async fn active_effects(
        conn: &mut PgConnection,
        slot: Slot,
        user_id: UserId,
    ) -> sqlx::Result<Vec<EffectsRow>> {
        sqlx::query_as!(
            EffectsRow,
            r#"SELECT DISTINCT ON (item_id) id, item_id, expiry as "expiry: jiff_sqlx::Timestamp"
            FROM gambling_effects
            WHERE slot = $1 AND user_id = $2 AND (expiry IS NULL OR expiry > NOW())
            ORDER BY item_id, expiry DESC NULLS LAST"#,
            slot.as_str(),
            as_i64(user_id.get()),
        )
        .fetch_all(conn)
        .await
    }

    pub async fn bet_limit(
        pool: &PgPool,
        caps: &Capabilities,
        slot: Slot,
        user_id: UserId,
        bet: i64,
        coins: i64,
    ) -> Result<()> {
        const MIN: i64 = 1;

        if bet < MIN {
            return Err(GamblingError::MinimumBetAmount(MIN));
        }

        if bet > coins {
            return Err(GamblingError::InsufficientFunds {
                required: bet - coins,
                currency: ShopCurrency::Coins,
            });
        }

        let mut conn = pool.acquire().await?;

        let max = GamblingManager::max_bet(&mut conn, caps, slot, user_id).await?;

        if bet > max {
            let all_in = bet == coins;

            let all_ins_active = all_in
                && Self::get_effect(&mut conn, slot, user_id, ALL_INS.id)
                    .await?
                    .and_then(|row| row.expiry)
                    .is_some_and(|expiry| expiry.to_jiff() > Timestamp::now());

            if !all_ins_active {
                return Err(GamblingError::MaximumBetAmount(max));
            }
        }

        Ok(())
    }

    async fn lock_wallet(
        conn: &mut PgConnection,
        slot: Slot,
        user_id: UserId,
    ) -> sqlx::Result<()> {
        sqlx::query_scalar!(
            "SELECT user_id FROM gambling WHERE slot = $1 AND user_id = $2 FOR NO KEY UPDATE",
            slot.as_str(),
            as_i64(user_id.get()),
        )
        .fetch_optional(conn)
        .await?;

        Ok(())
    }

    /// Applies and uses up the player's effects. Pay the result in the same
    /// transaction, so an effect is never spent on a payout that failed.
    pub async fn payout(
        conn: &mut PgConnection,
        slot: Slot,
        user_id: UserId,
        game: &str,
        bet: i64,
        payout: i64,
        win: Option<bool>,
    ) -> PayoutResult {
        let base_payout = payout;

        let Some(win) = win else {
            return PayoutResult::base(base_payout);
        };

        let result: sqlx::Result<PayoutResult> = (async {
            // Inside a transaction this is a savepoint: an error here must not
            // stop the caller from paying the base payout.
            let mut tx = conn.begin().await?;
            // Two games at once must not both use a one-time effect.
            Self::lock_wallet(&mut tx, slot, user_id).await?;
            let effects = Self::get_effects(&mut tx, slot, user_id).await?;
            let now = Timestamp::now();

            let mut contribution: i64 = 0;
            let mut applied: Vec<AppliedEffect> = Vec::new();

            for row in effects {
                Self::remove_effect(&mut tx, row.id).await?;

                if row.expiry.is_some_and(|expiry| expiry.to_jiff() <= now) {
                    continue;
                }

                let Some(effect) = get_effect(&row.item_id) else {
                    tracing::warn!(
                        "effect item_id '{}' not found in registry, skipping",
                        row.item_id
                    );
                    continue;
                };

                let delta = if win {
                    effect.on_win(game, bet, base_payout)
                } else {
                    effect.on_loss(game, bet, base_payout)
                };

                if delta > 0 {
                    contribution += delta;
                    applied.push(AppliedEffect {
                        id: effect.id(),
                        name: effect.name(),
                    });
                }
            }

            tx.commit().await?;

            let result = if win {
                if contribution > base_payout - bet {
                    PayoutResult { payout: bet + contribution, effects: applied }
                } else {
                    PayoutResult::base(base_payout)
                }
            } else if contribution > base_payout {
                PayoutResult { payout: contribution, effects: applied }
            } else {
                PayoutResult::base(base_payout)
            };

            Ok(result)
        })
        .await;

        result.unwrap_or_else(|e| {
            tracing::error!(error = ?e, "payout effects DB error, falling back to base payout");
            PayoutResult::base(base_payout)
        })
    }
}

pub struct AppliedEffect {
    pub id: &'static str,
    pub name: &'static str,
}

pub struct PayoutResult {
    pub payout: i64,
    pub effects: Vec<AppliedEffect>,
}

impl PayoutResult {
    const fn base(payout: i64) -> Self {
        Self { payout, effects: Vec::new() }
    }
}

pub struct EffectsRow {
    pub id: i32,
    pub item_id: String,
    pub expiry: Option<jiff_sqlx::Timestamp>,
}
