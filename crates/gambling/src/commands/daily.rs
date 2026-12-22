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
use zayden_core::{FormatNum, RuntimeState, as_i64};

use super::Commands;
use crate::{
    Coins,
    GamblingError,
    GamblingGoalsRow,
    Gems,
    GoalHandler,
    MaxBet,
    Prestige,
    Result,
    START_AMOUNT,
    tomorrow,
};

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

    pub async fn goal_rows(
        pool: &PgPool,
        slot: Slot,
        id: UserId,
    ) -> sqlx::Result<Vec<GamblingGoalsRow>> {
        sqlx::query_file_as!(
            GamblingGoalsRow,
            "sql/DailyManager/goal_rows.sql",
            slot.as_str(),
            as_i64(id.get())
        )
        .fetch_all(pool)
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
    pub user_id: i64,
    pub coins: i64,
    pub gems: i64,
    pub daily: Date,
    pub prestige: Option<i64>,
    pub level: Option<i32>,
}

impl DailyRow {
    #[must_use]
    pub fn new(id: UserId) -> Self {
        Self {
            user_id: as_i64(id.get()),
            coins: 0,
            gems: 0,
            daily: jiff::civil::Date::default().to_sqlx(),
            prestige: Some(0),
            level: Some(0),
        }
    }
}

impl Coins for DailyRow {
    fn coins(&self) -> i64 {
        self.coins
    }

    fn coins_mut(&mut self) -> &mut i64 {
        &mut self.coins
    }
}

impl Gems for DailyRow {
    fn gems(&self) -> i64 {
        self.gems
    }

    fn gems_mut(&mut self) -> &mut i64 {
        &mut self.gems
    }
}

impl Prestige for DailyRow {
    fn prestige(&self) -> i64 {
        self.prestige.unwrap_or_default()
    }
}

impl MaxBet for DailyRow {
    fn level(&self) -> i32 {
        self.level.unwrap_or_default()
    }
}

impl Commands {
    pub async fn daily(
        ctx: &Context,
        interaction: &CommandInteraction,
        pool: &PgPool,
        slot: Slot,
    ) -> Result<()> {
        interaction.defer(&ctx.http).await?;

        let mut row = DailyManager::daily_row(pool, slot, interaction.user.id)
            .await?
            .unwrap_or_else(|| DailyRow::new(interaction.user.id));

        let now = jiff::Timestamp::now();
        let today = now.to_zoned_datetime(TimeZone::UTC).date();

        if row.daily.to_jiff() == today {
            return Err(GamblingError::DailyClaimed(tomorrow(Some(now))?));
        }

        let amount = START_AMOUNT * (row.prestige.unwrap_or_default() + 1);

        let claimed =
            DailyManager::claim_daily(pool, slot, interaction.user.id, amount)
                .await?;
        if !claimed {
            return Err(GamblingError::DailyClaimed(tomorrow(Some(now))?));
        }

        *row.coins_mut() += amount;
        row.daily = today.to_sqlx();

        let mut goals =
            DailyManager::goal_rows(pool, slot, interaction.user.id).await?;
        if goals.is_empty() || !goals.first().is_some_and(GamblingGoalsRow::is_today)
        {
            goals = GoalHandler::daily_reset(pool, slot, interaction.user.id, &row)
                .await?;
        }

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

        let coin = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis().emoji("heads").map_err(|n| {
                GamblingError::Internal(format!("emoji '{n}' not in cache"))
            })?
        };

        let embed = CreateEmbed::new()
            .description(format!(
                "**Collected {} <:coin:{coin}>**\n\n__Daily Goals__: {goals_str}",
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
