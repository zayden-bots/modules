use serenity::all::{
    CommandInteraction,
    CommandOptionType,
    CreateCommandOption,
    CreateEmbed,
    EditInteractionResponse,
    Http,
    ResolvedOption,
    ResolvedValue,
};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::parse_options;

use crate::{LevelsRow, Result, XpRow};

pub struct Xp;

impl Xp {
    pub async fn xp(
        http: &Http,
        interaction: &CommandInteraction,
        options: Vec<ResolvedOption<'_>>,
        pool: &PgPool,
        slot: Slot,
    ) -> Result<()> {
        let mut options = parse_options(options);

        match options.remove("ephemeral") {
            Some(ResolvedValue::Boolean(true)) => {
                interaction.defer_ephemeral(http).await?;
            },
            _ => interaction.defer(http).await?,
        }

        let global =
            matches!(options.remove("global"), Some(ResolvedValue::Boolean(true)));

        let (row, scope_label) = match interaction.guild_id {
            Some(guild_id) if !global => (
                XpRow::guild_get(pool, slot, guild_id, interaction.user.id)
                    .await?
                    .unwrap_or_default(),
                "Server",
            ),
            _ => (
                XpRow::get(pool, slot, interaction.user.id)
                    .await?
                    .unwrap_or_default(),
                "Global",
            ),
        };

        let embed = CreateEmbed::default()
            .title(format!("{scope_label} XP"))
            .description(format!(
                "Current XP: {}\nLevel: {}\nTotal XP: {}",
                row.xp(),
                row.level(),
                row.total_xp()
            ));

        interaction
            .edit_response(http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "xp",
            "Get your current xp",
        )
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Boolean,
            "global",
            "Show global (cross-server) xp instead of this server",
        ))
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Boolean,
            "ephemeral",
            "Whether the response should be ephemeral",
        ))
    }
}
