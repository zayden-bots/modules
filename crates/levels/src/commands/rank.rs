use serenity::all::{
    CommandInteraction,
    CommandOptionType,
    CreateCommandOption,
    CreateEmbed,
    EditInteractionResponse,
    Http,
    ResolvedOption,
    ResolvedValue,
    UserId,
};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::parse_options;

use crate::{RankRow, Result, level_up_xp};

pub struct Rank;

impl Rank {
    /// The member asked about, when it isn't left out.
    #[must_use]
    pub fn target(options: &[ResolvedOption<'_>]) -> Option<UserId> {
        options.iter().find(|option| option.name == "user").and_then(|option| {
            if let ResolvedValue::User(user, _) = option.value {
                Some(user.id)
            } else {
                None
            }
        })
    }

    pub async fn rank(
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

        let user = match options.remove("user") {
            Some(ResolvedValue::User(user, _)) => user,
            _ => interaction.user(),
        };

        let global =
            matches!(options.remove("global"), Some(ResolvedValue::Boolean(true)));

        let (row, user_rank, scope_label) = match interaction.guild_id {
            Some(guild_id) if !global => {
                let row = RankRow::guild_get(pool, slot, guild_id, user.id)
                    .await?
                    .unwrap_or_default();
                let rank =
                    RankRow::guild_user_rank(pool, slot, guild_id, user.id).await?;
                (row, rank, "Server")
            },
            _ => {
                let row =
                    RankRow::get(pool, slot, user.id).await?.unwrap_or_default();
                let rank = RankRow::user_rank(pool, slot, user.id).await?;
                (row, rank, "Global")
            },
        };

        let level = row.level;
        let xp_for_next_level = level_up_xp(level);

        let user_rank =
            user_rank.map_or_else(|| String::from("N/A"), |rank| format!("{rank}"));

        let xp = row.xp;

        let embed = CreateEmbed::new()
            .title(format!("{scope_label} XP stats for {}", user.name))
            .description(format!(
                "Rank: #{user_rank}\nLevel: {level}\nXP: {xp}/{xp_for_next_level} ({}%)",
                (f64::from(xp) / f64::from(xp_for_next_level) * 100.0).round()
            ));

        interaction
            .edit_response(http, EditInteractionResponse::new().embed(embed))
            .await?;

        Ok(())
    }

    pub fn register<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "rank",
            "Get your rank or another member's rank",
        )
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::User,
            "user",
            "The user to get the xp of",
        ))
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Boolean,
            "global",
            "Show global (cross-server) rank instead of this server",
        ))
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Boolean,
            "ephemeral",
            "Whether the response should be ephemeral",
        ))
    }
}
