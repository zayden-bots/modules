use std::fmt::Write as _;

use serenity::all::{
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateCommandOption,
    CreateEmbed,
    EditInteractionResponse,
};
use sqlx::PgPool;
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, RuntimeState};

use super::Commands;
use crate::{GamblingError, GoalsManager, Result, tomorrow};

impl Commands {
    pub async fn goals(
        ctx: &Context,
        interaction: &CommandInteraction,
        pool: &PgPool,
        slot: Slot,
        caps: &Capabilities,
    ) -> Result<()> {
        interaction.defer(&ctx.http).await?;

        let mut desc = GoalsManager::today(
            pool,
            caps,
            slot,
            interaction.guild_id,
            interaction.user().id,
        )
        .await?
        .into_iter()
        .fold(String::new(), |mut acc, goal| {
            let _ = write!(acc, "{}\n\n", goal.description());
            acc
        });

        let (coin, reset_ts) = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            let coin = data.emojis().emoji("heads").map_err(|n| {
                GamblingError::Internal(format!("emoji '{n}' not in cache"))
            })?;
            drop(data);
            let reset_ts = tomorrow(None)?;

            (coin, reset_ts)
        };

        let _ = write!(
            desc,
            "Reward for completing __**each goals**__: 5,000 <:coin:{coin}>\nReward for completing __**all goals**__: 1 💎\n\nGoals reset <t:{reset_ts}:R>",
        );

        let embed = CreateEmbed::new().title("Daily Goals 📋").description(desc);

        interaction
            .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register_goals<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "goals",
            "Show your daily goal progress",
        )
    }
}
