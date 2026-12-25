use jiff::tz::TimeZone;
use jiff_sqlx::{Date, ToSqlx};
use serenity::all::{
    Colour,
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateCommandOption,
    CreateEmbed,
    EditInteractionResponse,
    UserId,
};
use sqlx::{FromRow, PgPool};
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, FormatNum, RuntimeState, as_i64};

use super::Commands;
use crate::{GamblingError, GoalsManager, Result, START_AMOUNT, tomorrow};

pub struct DailyManager;

impl DailyManager {
    pub async fn daily_row(
        pool: &PgPool,
        slot: Slot,
        id: UserId,
    ) -> sqlx::Result<Option<DailyRow>> {
        sqlx::query_file_as!(
            DailyRow,
            "sql/DailyManager/daily_row.sql",
            slot.as_str(),
            as_i64(id.get())
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn claim_daily(
        pool: &PgPool,
        slot: Slot,
        id: UserId,
        amount: i64,
    ) -> sqlx::Result<bool> {
        let result = sqlx::query!(
            "INSERT INTO gambling (slot, user_id, coins, daily)
            VALUES ($1, $2, $3, (now() AT TIME ZONE 'UTC')::date)
            ON CONFLICT (slot, user_id) DO UPDATE SET
                coins = gambling.coins + $3,
                daily = (now() AT TIME ZONE 'UTC')::date
            WHERE gambling.daily <> (now() AT TIME ZONE 'UTC')::date",
            slot.as_str(),
            as_i64(id.get()),
            amount,
        )
        .execute(pool)
        .await?;

        Ok(result.rows_affected() == 1)
    }
}

#[derive(FromRow)]
pub struct DailyRow {
    pub daily: Date,
    pub prestige: i64,
}

impl Default for DailyRow {
    fn default() -> Self {
        Self { daily: jiff::civil::Date::default().to_sqlx(), prestige: 0 }
    }
}

impl Commands {
    pub async fn daily(
        ctx: &Context,
        interaction: &CommandInteraction,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        interaction.defer(&ctx.http).await?;

        let row = DailyManager::daily_row(pool, slot, interaction.user().id)
            .await?
            .unwrap_or_default();

        let now = jiff::Timestamp::now();
        let today = now.to_zoned_datetime(TimeZone::UTC).date();

        if row.daily.to_jiff() == today {
            return Err(GamblingError::DailyClaimed(tomorrow(Some(now))?));
        }

        let amount = START_AMOUNT * (row.prestige + 1);

        let claimed =
            DailyManager::claim_daily(pool, slot, interaction.user().id, amount)
                .await?;
        if !claimed {
            return Err(GamblingError::DailyClaimed(tomorrow(Some(now))?));
        }

        // The coins are already paid, so the reply goes out even without goals.
        let goals = GoalsManager::today(
            pool,
            caps,
            slot,
            interaction.guild_id,
            interaction.user().id,
        )
        .await
        .unwrap_or_else(|error| {
            tracing::error!(
                ?error,
                user_id = %interaction.user().id,
                "can't read daily goals"
            );
            Vec::new()
        });

        let goals_str = goals
            .iter()
            .map(|goal| {
                if goal.is_complete() {
                    format!("\n- ~~{}~~", goal.title())
                } else {
                    format!(
                        "\n- {} (`{}/{}`)",
                        goal.title(),
                        goal.progress.format(),
                        goal.target.format()
                    )
                }
            })
            .collect::<String>();
        let goals_str = if goals_str.is_empty() {
            goals_str
        } else {
            format!("\n\n__Daily Goals__: {goals_str}")
        };

        let coin = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis().emoji("heads").map_err(|n| {
                GamblingError::Internal(format!("emoji '{n}' not in cache"))
            })?
        };

        let embed = CreateEmbed::new()
            .description(format!(
                "**Collected {} <:coin:{coin}>**{goals_str}",
                amount.format()
            ))
            .colour(Colour::GOLD);

        interaction
            .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register_daily<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "daily",
            "Collect your daily coins",
        )
    }
}
