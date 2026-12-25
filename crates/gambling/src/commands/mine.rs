use serenity::all::{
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

use crate::{GamblingError, MaxValues, MineHourly, Mining, Prestige, Result};

#[derive(Default, FromRow)]
pub struct MineRow {
    pub miners: i64,
    pub mines: i64,
    pub land: i64,
    pub countries: i64,
    pub continents: i64,
    pub planets: i64,
    pub solar_systems: i64,
    pub galaxies: i64,
    pub universes: i64,
    pub prestige: i64,
}

impl Mining for MineRow {
    fn miners(&self) -> i64 {
        self.miners
    }

    fn mines(&self) -> i64 {
        self.mines
    }

    fn land(&self) -> i64 {
        self.land
    }

    fn countries(&self) -> i64 {
        self.countries
    }

    fn continents(&self) -> i64 {
        self.continents
    }

    fn planets(&self) -> i64 {
        self.planets
    }

    fn solar_systems(&self) -> i64 {
        self.solar_systems
    }

    fn galaxies(&self) -> i64 {
        self.galaxies
    }

    fn universes(&self) -> i64 {
        self.universes
    }

    fn tech(&self) -> i64 {
        0
    }

    fn utility(&self) -> i64 {
        0
    }

    fn production(&self) -> i64 {
        0
    }

    fn coal(&self) -> i64 {
        0
    }

    fn iron(&self) -> i64 {
        0
    }

    fn gold(&self) -> i64 {
        0
    }

    fn redstone(&self) -> i64 {
        0
    }

    fn lapis(&self) -> i64 {
        0
    }

    fn diamonds(&self) -> i64 {
        0
    }

    fn emeralds(&self) -> i64 {
        0
    }
}

impl MineRow {
    pub async fn get(
        pool: &PgPool,
        slot: Slot,
        id: UserId,
    ) -> sqlx::Result<Option<Self>> {
        sqlx::query_as!(
            Self,
            "SELECT miners, mines, land, countries, continents, planets, solar_systems, galaxies, universes, prestige FROM gambling_mine WHERE slot = $1 AND user_id = $2",
            slot.as_str(),
            as_i64(id.get())
        )
        .fetch_optional(pool)
        .await
    }
}

impl Prestige for MineRow {
    fn prestige(&self) -> i64 {
        self.prestige
    }
}

impl MineHourly for MineRow {
    fn miners(&self) -> i64 {
        self.miners
    }
}

use super::Commands;

impl Commands {
    pub async fn mine(
        ctx: &Context,
        interaction: &CommandInteraction,
        pool: &PgPool,
        slot: Slot,
    ) -> Result<()> {
        interaction.defer(&ctx.http).await?;

        let row = MineRow::get(pool, slot, interaction.user().id)
            .await?
            .unwrap_or_default();

        let coin = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis().emoji("heads").map_err(|n| {
                GamblingError::Internal(format!("emoji '{n}' not in cache"))
            })?
        };

        let embed = CreateEmbed::new()
            .field(
                "Mine Income",
                format!("{} <:coin:{coin}> / hour", row.hourly().format()),
                false,
            )
            .field("Units", row.units(), false);

        interaction
            .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register_mine<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "mine",
            "Show the details of your mine",
        )
    }
}
