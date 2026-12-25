use serenity::all::{
    Colour,
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateCommandOption,
    CreateEmbed,
    EditInteractionResponse,
    Http,
    ResolvedOption,
    UserId,
};
use sqlx::PgPool;
use sqlx::prelude::FromRow;
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::{
    EmojiCache,
    FormatNum,
    RuntimeState,
    as_i64,
    optional_option,
    parse_options,
};

use super::Commands;
use crate::shop::ShopCurrency;
use crate::{GamblingError, Result};

pub struct CraftManager;

impl CraftManager {
    pub async fn row(
        pool: &PgPool,
        slot: Slot,
        id: UserId,
    ) -> sqlx::Result<Option<CraftRow>> {
        sqlx::query_file_as!(
            CraftRow,
            "sql/CraftManager/craft-row.sql",
            slot.as_str(),
            as_i64(id.get())
        )
        .fetch_optional(pool)
        .await
    }

    pub async fn commit_craft(
        pool: &PgPool,
        slot: Slot,
        id: UserId,
        delta: &CraftDelta,
    ) -> sqlx::Result<Option<CraftCommit>> {
        sqlx::query_as!(
            CraftCommit,
            "UPDATE gambling_mine SET
                coal = coal + $3,
                iron = iron + $4,
                gold = gold + $5,
                redstone = redstone + $6,
                lapis = lapis + $7,
                diamonds = diamonds + $8,
                emeralds = emeralds + $9,
                tech = tech + $10,
                utility = utility + $11,
                production = production + $12
            WHERE slot = $1
                AND user_id = $2
                AND ($3::bigint = 0 OR coal + $3 >= 0)
                AND ($4::bigint = 0 OR iron + $4 >= 0)
                AND ($5::bigint = 0 OR gold + $5 >= 0)
                AND ($6::bigint = 0 OR redstone + $6 >= 0)
                AND ($7::bigint = 0 OR lapis + $7 >= 0)
                AND ($8::bigint = 0 OR diamonds + $8 >= 0)
                AND ($9::bigint = 0 OR emeralds + $9 >= 0)
                AND ($10::bigint = 0 OR tech + $10 >= 0)
                AND ($11::bigint = 0 OR utility + $11 >= 0)
                AND ($12::bigint = 0 OR production + $12 >= 0)
            RETURNING tech, utility, production;",
            slot.as_str(),
            as_i64(id.get()),
            delta.coal,
            delta.iron,
            delta.gold,
            delta.redstone,
            delta.lapis,
            delta.diamonds,
            delta.emeralds,
            delta.tech,
            delta.utility,
            delta.production,
        )
        .fetch_optional(pool)
        .await
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct CraftRow {
    pub user_id: i64,
    pub coal: i64,
    pub iron: i64,
    pub gold: i64,
    pub redstone: i64,
    pub lapis: i64,
    pub diamonds: i64,
    pub emeralds: i64,
    pub tech: i64,
    pub utility: i64,
    pub production: i64,
}

impl CraftRow {
    #[must_use]
    pub const fn new(id: UserId) -> Self {
        Self {
            user_id: as_i64(id.get()),
            coal: 0,
            iron: 0,
            gold: 0,
            redstone: 0,
            lapis: 0,
            diamonds: 0,
            emeralds: 0,
            tech: 0,
            utility: 0,
            production: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CraftDelta {
    pub coal: i64,
    pub iron: i64,
    pub gold: i64,
    pub redstone: i64,
    pub lapis: i64,
    pub diamonds: i64,
    pub emeralds: i64,
    pub tech: i64,
    pub utility: i64,
    pub production: i64,
}

impl CraftDelta {
    #[must_use]
    pub const fn between(before: &CraftRow, after: &CraftRow) -> Self {
        Self {
            coal: after.coal - before.coal,
            iron: after.iron - before.iron,
            gold: after.gold - before.gold,
            redstone: after.redstone - before.redstone,
            lapis: after.lapis - before.lapis,
            diamonds: after.diamonds - before.diamonds,
            emeralds: after.emeralds - before.emeralds,
            tech: after.tech - before.tech,
            utility: after.utility - before.utility,
            production: after.production - before.production,
        }
    }
}

#[derive(Debug, FromRow)]
pub struct CraftCommit {
    pub tech: i64,
    pub utility: i64,
    pub production: i64,
}

impl Commands {
    pub async fn craft(
        ctx: &Context,
        interaction: &CommandInteraction,
        options: Vec<ResolvedOption<'_>>,
        pool: &PgPool,
        slot: Slot,
    ) -> Result<()> {
        interaction.defer(&ctx.http).await?;

        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let mut row = CraftManager::row(pool, slot, interaction.user().id)
            .await?
            .unwrap_or_else(|| CraftRow::new(interaction.user().id));

        let mut options = parse_options(options);

        let kind: &str = match optional_option(&mut options, "type") {
            Some(k) => k,
            None => {
                menu(&ctx.http, interaction, &emojis, row).await?;

                return Ok(());
            },
        };

        let amount: i64 = optional_option(&mut options, "amount").unwrap_or(1);

        if amount.is_negative() {
            return Err(GamblingError::NegativeAmount);
        }

        if amount == 0 {
            return Err(GamblingError::ZeroAmount);
        }

        let item: ShopCurrency =
            kind.parse().map_err(|_e| GamblingError::InvalidAmount)?;

        let costs = item
            .craft_req(&emojis)
            .into_iter()
            .flatten()
            .map(|(currency, cost)| (currency, i64::from(cost) * amount))
            .collect::<Vec<_>>();

        let before = row.clone();

        for (currency, cost) in costs {
            let fund = match currency {
                ShopCurrency::Coal => &mut row.coal,
                ShopCurrency::Iron => &mut row.iron,
                ShopCurrency::Gold => &mut row.gold,
                ShopCurrency::Redstone => &mut row.redstone,
                ShopCurrency::Lapis => &mut row.lapis,
                ShopCurrency::Diamonds => &mut row.diamonds,
                ShopCurrency::Emeralds => &mut row.emeralds,
                ShopCurrency::Coins
                | ShopCurrency::Gems
                | ShopCurrency::Tech
                | ShopCurrency::Utility
                | ShopCurrency::Production => {
                    return Err(GamblingError::InvalidAmount);
                },
            };

            *fund -= cost;
            if *fund < 0 {
                return Err(GamblingError::InsufficientFunds {
                    required: fund.abs(),
                    currency,
                });
            }
        }

        match item {
            ShopCurrency::Tech => row.tech += amount,
            ShopCurrency::Utility => row.utility += amount,
            ShopCurrency::Production => row.production += amount,
            ShopCurrency::Coins
            | ShopCurrency::Gems
            | ShopCurrency::Coal
            | ShopCurrency::Iron
            | ShopCurrency::Gold
            | ShopCurrency::Redstone
            | ShopCurrency::Lapis
            | ShopCurrency::Diamonds
            | ShopCurrency::Emeralds => return Err(GamblingError::InvalidAmount),
        }

        let delta = CraftDelta::between(&before, &row);

        let commit =
            CraftManager::commit_craft(pool, slot, interaction.user().id, &delta)
                .await?
                .ok_or(GamblingError::TransactionConflict)?;

        let quantity = match item {
            ShopCurrency::Tech => commit.tech,
            ShopCurrency::Utility => commit.utility,
            ShopCurrency::Production => commit.production,
            ShopCurrency::Coins
            | ShopCurrency::Gems
            | ShopCurrency::Coal
            | ShopCurrency::Iron
            | ShopCurrency::Gold
            | ShopCurrency::Redstone
            | ShopCurrency::Lapis
            | ShopCurrency::Diamonds
            | ShopCurrency::Emeralds => return Err(GamblingError::InvalidAmount),
        };

        let embed = CreateEmbed::new()
            .description(format!(
                "Crafted {0} `{1}` {item:?}s\nYou now  have {0} `{2}` {item:?}s",
                item.emoji(&emojis)?,
                amount.format(),
                quantity.format()
            ))
            .colour(Colour::ORANGE);

        interaction
            .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register_craft<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "craft",
            "Craft packs to buy mining units",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "type",
                "The type of pack to craft",
            )
            .add_string_choice("Tech Pack", "tech")
            .add_string_choice("Utility Pack", "utility")
            .add_string_choice("Production Pack", "production"),
        )
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Integer,
            "amount",
            "The amount to craft",
        ))
    }
}

async fn menu(
    http: &Http,
    interaction: &CommandInteraction,
    emojis: &EmojiCache,
    row: CraftRow,
) -> Result<()> {
    let mut sections = Vec::new();

    for item in [ShopCurrency::Tech, ShopCurrency::Utility, ShopCurrency::Production]
    {
        let owned = match item {
            ShopCurrency::Tech => row.tech.format(),
            ShopCurrency::Utility => row.utility.format(),
            ShopCurrency::Production => row.production.format(),
            ShopCurrency::Coins
            | ShopCurrency::Gems
            | ShopCurrency::Coal
            | ShopCurrency::Iron
            | ShopCurrency::Gold
            | ShopCurrency::Redstone
            | ShopCurrency::Lapis
            | ShopCurrency::Diamonds
            | ShopCurrency::Emeralds => String::new(),
        };

        let mut req_lines = Vec::new();
        for (currency, cost) in item.craft_req(emojis).into_iter().flatten() {
            let inv = match currency {
                ShopCurrency::Coal => row.coal.format(),
                ShopCurrency::Iron => row.iron.format(),
                ShopCurrency::Gold => row.gold.format(),
                ShopCurrency::Redstone => row.redstone.format(),
                ShopCurrency::Lapis => row.lapis.format(),
                ShopCurrency::Diamonds => row.diamonds.format(),
                ShopCurrency::Emeralds => row.emeralds.format(),
                ShopCurrency::Coins
                | ShopCurrency::Gems
                | ShopCurrency::Tech
                | ShopCurrency::Utility
                | ShopCurrency::Production => String::new(),
            };
            req_lines
                .push(format!("(`{inv}`) `{cost}` {}", currency.emoji(emojis)?));
        }

        sections.push(format!(
            "{} **{item:?}**\nOwned: `{owned}`\n{}",
            item.emoji(emojis)?,
            req_lines.join("\n")
        ));
    }

    let mut desc = sections.join("\n\n");

    desc.push_str("\n------------------\n`/economy craft <id> <amount>`");

    let embed = CreateEmbed::new()
        .title("Craftable Items")
        .description(desc)
        .colour(Colour::ORANGE);

    interaction
        .edit_response(http, EditInteractionResponse::new().embed(embed))
        .await?;

    Ok(())
}
