use contracts::privacy::is_allowed;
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

use crate::section::INFO;
use crate::{GoldStarError, GoldStarRow, Result, Stars};

impl Stars {
    pub async fn run(
        http: &Http,
        interaction: &CommandInteraction,
        options: Vec<ResolvedOption<'_>>,
        pool: &PgPool,
        slot: Slot,
    ) -> Result<()> {
        let mut options = parse_options(options);

        let user = match options.remove("user") {
            Some(ResolvedValue::User(user, _)) => user,
            _ => interaction.user(),
        };
        Self::check(pool, interaction.user().id, user.id).await?;

        interaction.defer(http).await?;

        let row = GoldStarRow::get_row(pool, slot, user.id)
            .await?
            .unwrap_or_else(|| GoldStarRow::new(user.id));

        let username = user.global_name.as_deref().unwrap_or(&user.name);

        interaction
            .edit_response(
                http,
                EditInteractionResponse::new().embed(
                    CreateEmbed::new()
                        .title(format!("{username}'s Stars"))
                        .field(
                            "Number of Stars",
                            row.number_of_stars.to_string(),
                            true,
                        )
                        .field("Given Stars", row.given_stars.to_string(), true)
                        .field(
                            "Received Stars",
                            row.received_stars.to_string(),
                            true,
                        ),
                ),
            )
            .await?;

        Ok(())
    }

    /// Refuses another member's stars when they keep them private.
    pub async fn check(pool: &PgPool, viewer: UserId, target: UserId) -> Result<()> {
        if viewer == target || is_allowed(pool, &INFO.feature, target).await? {
            Ok(())
        } else {
            Err(GoldStarError::Private)
        }
    }

    pub fn register<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "stars",
            "Get the number of stars a user has.",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "user",
                "The user to get the stars for.",
            )
            .required(false),
        )
    }
}
