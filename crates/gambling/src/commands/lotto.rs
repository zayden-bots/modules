use contracts::eligibility::newest_eligible;
use jiff::Timestamp;
use serenity::all::{
    CommandInteraction,
    CommandOptionType,
    Context,
    CreateCommandOption,
    CreateEmbed,
    EditInteractionResponse,
    UserId,
};
use sqlx::PgPool;
use tokio::sync::RwLock;
use zayden_app::applications::Slot;
use zayden_core::{FormatNum, RuntimeState};

use crate::close::next_draw;
use crate::shop::LOTTO_TICKET;
use crate::{Commands, GamblingError, LottoManager, LottoRow, Result, jackpot};

impl Commands {
    pub async fn lotto(
        ctx: &Context,
        interaction: &CommandInteraction,
        pool: &PgPool,
        slot: Slot,
        bot: UserId,
    ) -> Result<()> {
        interaction.defer(&ctx.http).await?;

        let now = Timestamp::now();
        let mut tx = pool.begin().await?;

        let total_tickets =
            LottoManager::total_tickets(&mut tx, slot, newest_eligible(now), bot)
                .await?;

        let row = LottoManager::row(&mut tx, slot, interaction.user().id)
            .await?
            .unwrap_or_else(|| LottoRow::new(interaction.user().id));

        let emojis = {
            let data_lock = ctx.data::<RwLock<RuntimeState>>();
            let data = data_lock.read().await;
            data.emojis()
        };

        let lotto_emoji = LOTTO_TICKET.emoji(&emojis)?;

        let timestamp = next_draw(now)?;

        let coin = emojis.emoji("heads").map_err(|n| {
            GamblingError::Internal(format!("emoji '{n}' not in cache"))
        })?;

        let embed = CreateEmbed::new()
            .title(format!(
                "<:coin:{coin}> <:coin:{coin}> Lottery!! <:coin:{coin}> <:coin:{coin}>"
            ))
            .description(format!("Draws are at <t:{timestamp}:F>"))
            .field(
                "Tickets Bought",
                format!("{} {lotto_emoji}", total_tickets.format()),
                false,
            )
            .field(
                "Jackpot Value",
                format!("{} <:coin:{coin}>", jackpot(total_tickets).format()),
                false,
            )
            .field(
                "Your Tickets",
                format!("{} {lotto_emoji}", row.quantity().format()),
                false,
            );

        interaction
            .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register_lotto<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "lotto",
            "Show the lottery information",
        )
    }
}
