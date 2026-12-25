use std::fmt::Write as _;

use contracts::levels::global_level;
use serenity::all::{
    Colour,
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateCommandOption,
    CreateEmbed,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    EditInteractionResponse,
    ResolvedOption,
    ResolvedValue,
    UserId,
};
use sqlx::PgPool;
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, EmojiCache, FormatNum, RuntimeState, as_i64};

use super::Commands;
use crate::commands::inventory::InventoryManager;
use crate::section::{may_see_level, may_see_wallet};
use crate::{
    Coins,
    GamblingError,
    GamblingItems,
    Gems,
    MaxBet,
    Prestige,
    Result,
    ShopItem,
};

#[derive(Default)]
pub struct ProfileRow {
    pub coins: i64,
    pub gems: i64,
    pub level: i32,
    pub prestige: i64,
}

impl ProfileRow {
    pub async fn get(
        pool: &PgPool,
        caps: &Capabilities,
        slot: Slot,
        id: UserId,
    ) -> Result<Option<Self>> {
        let mut conn = pool.acquire().await?;

        let Some(row) = sqlx::query!(
            r#"SELECT
            g.coins,
            g.gems,

            COALESCE(m.prestige, 0) AS "prestige!"

            FROM gambling g
            LEFT JOIN gambling_mine m on m.slot = g.slot AND m.user_id = g.user_id
            WHERE g.slot = $1 AND g.user_id = $2;"#,
            slot.as_str(),
            as_i64(id.get())
        )
        .fetch_optional(&mut *conn)
        .await?
        else {
            return Ok(None);
        };

        Ok(Some(Self {
            coins: row.coins,
            gems: row.gems,
            level: global_level(&mut conn, caps, slot, id).await?,
            prestige: row.prestige,
        }))
    }

    /// Without `shows_level`, leaves out the betting maximum too: it gives the
    /// level away.
    pub fn into_embed<'a>(
        self,
        inventory: &GamblingItems,
        emojis: &EmojiCache,
        shows_level: bool,
    ) -> Result<CreateEmbed<'a>> {
        let mut betting_max = self.max_bet_str();
        if self.prestige() != 0 {
            let _ = write!(
                betting_max,
                "\n(Prestige Boost: +{}%)",
                10 * self.prestige()
            );
        }

        let loot_str = if inventory.0.is_empty() {
            String::from("You've got no loot, not even a 🥄")
        } else {
            let mut lines = Vec::new();
            for inv in inventory.0.iter().filter(|item| item.quantity > 0) {
                let item = ShopItem::try_from(inv)?;
                lines.push(format!(
                    "{} {} {}s",
                    item.emoji(emojis)?,
                    inv.quantity,
                    item.name
                ));
            }
            lines.join("\n")
        };

        let coin = emojis.emoji("heads").map_err(|n| {
            GamblingError::Internal(format!("emoji '{n}' not in cache"))
        })?;

        let mut embed = CreateEmbed::new()
            .field(format!("Coins <:coin:{coin}>"), self.coins_str(), false)
            .field("Gems 💎", self.gems_str(), false);
        if shows_level {
            embed = embed.field("Level", self.level.format(), false).field(
                "Betting Maximum",
                betting_max,
                false,
            );
        }

        Ok(embed.field("Loot", loot_str, false).colour(Colour::TEAL))
    }
}

impl Coins for ProfileRow {
    fn coins(&self) -> i64 {
        self.coins
    }

    fn coins_mut(&mut self) -> &mut i64 {
        &mut self.coins
    }
}

impl Gems for ProfileRow {
    fn gems(&self) -> i64 {
        self.gems
    }

    fn gems_mut(&mut self) -> &mut i64 {
        &mut self.gems
    }
}

impl Prestige for ProfileRow {
    fn prestige(&self) -> i64 {
        self.prestige
    }
}

impl MaxBet for ProfileRow {
    fn level(&self) -> i32 {
        self.level
    }
}

impl Commands {
    pub async fn profile(
        ctx: &Context,
        interaction: &CommandInteraction,
        mut options: Vec<ResolvedOption<'_>>,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        let user = match options.pop() {
            Some(option) => {
                let ResolvedValue::User(user, _) = option.value else {
                    return Err(GamblingError::InvalidAmount);
                };
                user
            },
            None => interaction.user(),
        };

        if !may_see_wallet(pool, interaction.user().id, user.id).await? {
            let refusal = CreateInteractionResponseMessage::new()
                .content("They keep their wallet private.")
                .ephemeral(true);
            interaction
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(refusal),
                )
                .await?;
            return Ok(());
        }

        interaction.defer(&ctx.http).await?;

        let shows_level =
            may_see_level(pool, caps, interaction.user().id, user.id).await?;
        let row =
            ProfileRow::get(pool, caps, slot, user.id).await?.unwrap_or_default();
        let inventory_row =
            InventoryManager::inventory_items(pool, slot, user.id).await?;

        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let mut embed = row
            .into_embed(&inventory_row, &emojis, shows_level)?
            .title(user.display_name());

        if let Some(avatar) = user.avatar_url() {
            embed = embed.thumbnail(avatar, None);
        }

        interaction
            .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register_profile<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "wallet",
            "Your coins, gems and stats.",
        )
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::User,
            "user",
            "The user's profile to show",
        ))
    }
}
