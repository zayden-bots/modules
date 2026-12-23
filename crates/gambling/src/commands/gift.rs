use jiff::tz::TimeZone;
use jiff_sqlx::{Timestamp, ToSqlx};
use serenity::all::{
    Colour,
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateCommandOption,
    CreateEmbed,
    EditInteractionResponse,
    Mentionable,
    ResolvedOption,
    ResolvedValue,
    UserId,
};
use sqlx::PgPool;
use sqlx::prelude::FromRow;
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::{FormatNum, RuntimeState, as_i64};

use crate::events::{Dispatch, SendEvent};
use crate::transfer::{fire_goals, reserve};
use crate::{
    Coins,
    GamblingError,
    Gems,
    MaxBet,
    Prestige,
    Result,
    START_AMOUNT,
    tomorrow,
};

const GIFT_AMOUNT: i64 = START_AMOUNT * 5 / 2;

use super::Commands;

pub struct GiftManager;

impl GiftManager {
    pub async fn sender(
        pool: &PgPool,
        slot: Slot,
        id: UserId,
    ) -> sqlx::Result<Option<SenderRow>> {
        sqlx::query_as!(
            SenderRow,
            r#"SELECT
                g.user_id,
                g.coins,
                g.gems,
                g.gift as "gift: jiff_sqlx::Timestamp",

                COALESCE(l.level, 0) AS "level!",
                
                m.prestige

                FROM gambling g
                LEFT JOIN global_levels l ON l.slot = g.slot AND l.user_id = g.user_id
                LEFT JOIN gambling_mine m on m.slot = g.slot AND m.user_id = g.user_id
                WHERE g.slot = $1 AND g.user_id = $2;"#,
            slot.as_str(),
            as_i64(id.get())
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn claim(
        pool: &PgPool,
        slot: Slot,
        sender: UserId,
        recipient: UserId,
        amount: i64,
    ) -> Result<bool> {
        let mut tx = pool.begin().await?;

        let now = jiff::Timestamp::now();
        reserve(&mut tx, slot, sender, recipient, amount, now).await?;

        let claim = sqlx::query!(
            "INSERT INTO gambling (slot, user_id, gift)
            VALUES ($1, $2, (now() AT TIME ZONE 'UTC')::date)
            ON CONFLICT (slot, user_id) DO UPDATE
            SET gift = (now() AT TIME ZONE 'UTC')::date
            WHERE gambling.gift < (now() AT TIME ZONE 'UTC')::date",
            slot.as_str(),
            as_i64(sender.get())
        )
        .execute(&mut *tx)
        .await?;

        if claim.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }

        sqlx::query_file!(
            "sql/GamblingManager/add_coins.sql",
            slot.as_str(),
            as_i64(recipient.get()),
            amount
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(true)
    }
}

#[derive(FromRow)]
pub struct SenderRow {
    pub user_id: i64,
    pub coins: i64,
    pub gems: i64,
    pub gift: Timestamp,
    pub level: Option<i32>,
    pub prestige: Option<i64>,
}

impl SenderRow {
    #[must_use]
    pub fn new(id: UserId) -> Self {
        Self {
            user_id: as_i64(id.get()),
            coins: 0,
            gems: 0,
            gift: jiff::Timestamp::default().to_sqlx(),
            level: Some(0),
            prestige: Some(0),
        }
    }
}

impl Coins for SenderRow {
    fn coins(&self) -> i64 {
        self.coins
    }

    fn coins_mut(&mut self) -> &mut i64 {
        &mut self.coins
    }
}

impl Gems for SenderRow {
    fn gems(&self) -> i64 {
        self.gems
    }

    fn gems_mut(&mut self) -> &mut i64 {
        &mut self.gems
    }
}

impl Prestige for SenderRow {
    fn prestige(&self) -> i64 {
        self.prestige.unwrap_or_default()
    }
}

impl MaxBet for SenderRow {
    fn level(&self) -> i32 {
        self.level.unwrap_or_default()
    }
}

#[derive(FromRow)]
pub struct RecipientRow {
    pub id: i64,
    pub coins: i64,
}

impl RecipientRow {
    #[must_use]
    pub const fn new(id: UserId) -> Self {
        Self { id: as_i64(id.get()), coins: 0 }
    }
}

impl Coins for RecipientRow {
    fn coins(&self) -> i64 {
        self.coins
    }

    fn coins_mut(&mut self) -> &mut i64 {
        &mut self.coins
    }
}

impl Commands {
    pub async fn gift(
        ctx: &Context,
        interaction: &CommandInteraction,
        options: Vec<ResolvedOption<'_>>,
        pool: &PgPool,
        slot: Slot,
    ) -> Result<()> {
        interaction.defer(&ctx.http).await?;

        let Some(option) = options.first() else {
            return Err(GamblingError::InvalidAmount);
        };
        let ResolvedValue::User(recipient, member) = option.value else {
            return Err(GamblingError::InvalidAmount);
        };

        if recipient == &interaction.user {
            return Err(GamblingError::SelfGift);
        }
        if member.is_none() {
            return Err(GamblingError::NotInServer);
        }

        let mut user_row = GiftManager::sender(pool, slot, interaction.user.id)
            .await?
            .unwrap_or_else(|| SenderRow::new(interaction.user.id));

        let now = jiff::Timestamp::now().to_zoned_datetime(TimeZone::UTC);

        if user_row.gift.to_jiff().to_zoned_datetime(TimeZone::UTC).date()
            == now.date()
        {
            return Err(GamblingError::GiftUsed(tomorrow(Some(now.timestamp()))?));
        }

        let amount = GIFT_AMOUNT * (user_row.prestige() + 1);

        if !GiftManager::claim(pool, slot, interaction.user.id, recipient.id, amount)
            .await?
        {
            return Err(GamblingError::GiftUsed(tomorrow(Some(now.timestamp()))?));
        }

        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        fire_goals(
            &Dispatch::new(&ctx.http, pool, slot, &emojis),
            interaction.channel_id,
            &mut user_row,
            SendEvent::new(amount, interaction.user.id),
        )
        .await;

        let embed = CreateEmbed::new()
            .description(format!(
                "🎁 You sent a gift of {} to {}",
                amount.format(),
                recipient.mention()
            ))
            .colour(Colour::GOLD);

        interaction
            .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register_gift<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "gift",
            "Send a free gift to a user!",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "recipient",
                "The user to receive the free gift",
            )
            .required(true),
        )
    }
}
