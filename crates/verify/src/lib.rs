mod discord;
pub mod error;
mod stats;
pub use discord::VerifyModule;
pub use error::{Result, VerifyError};
use serenity::all::{
    ButtonStyle,
    Colour,
    CommandInteraction,
    CommandOptionType,
    ComponentInteraction,
    CreateButton,
    CreateCommandOption,
    CreateEmbed,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    CreateMessage,
    EditInteractionResponse,
    GuildId,
    Http,
    RoleId,
};
use sqlx::PgPool;
use stats::notify_verified;
pub use stats::{VERIFIED, VerifyStats};
use tracing::warn;
use zayden_app::config::{RolesSettingsRow, SettingsStore};
use zayden_app::role_grants::{RuleRef, Source};
use zayden_core::{
    Capabilities,
    Give,
    Granted,
    Identity,
    RoleError,
    as_i64,
    as_u64,
    grant_now,
};

/// The `rule` of every verification grant.
const RULE: &str = "verified";

pub async fn verified_role(
    store: &SettingsStore<RolesSettingsRow>,
    guild_id: GuildId,
) -> Result<RoleId> {
    store
        .get(as_i64(guild_id.get()))
        .await?
        .verified_role_id
        .map(|id| RoleId::new(as_u64(id)))
        .ok_or(VerifyError::RoleNotConfigured)
}

/// Gives the verified role, records why and tells whoever counts verified members.
pub async fn grant_verified(
    http: &Http,
    pool: &PgPool,
    caps: &Capabilities,
    me: Identity,
    guild_id: GuildId,
    give: Give<'_>,
) -> std::result::Result<Granted, RoleError> {
    let rule = RuleRef {
        guild: as_i64(guild_id.get()),
        slot: me.slot,
        source: Source::Verify,
        rule: RULE,
    };
    let granted = grant_now(http, pool, me, rule, give).await;
    match &granted {
        Ok(_) => {
            // The member is verified already, so a failure here is not theirs.
            if let Err(error) =
                notify_verified(pool, caps, me.slot, guild_id, give.user).await
            {
                warn!(%guild_id, user_id = %give.user, ?error, "verification not announced to stat listeners");
            }
        },
        Err(error @ (RoleError::Refused(_) | RoleError::Discord(_))) => {
            warn!(%guild_id, role_id = %give.role, ?error, "verification role not given");
        },
        Err(RoleError::Db(_)) => {},
    }
    granted
}

const fn verified_reply(granted: Granted) -> &'static str {
    match granted {
        Granted::Placed | Granted::AlreadyHeld => "You have been verified.",
        Granted::Queued => "You have been verified. The role follows in a minute.",
    }
}

pub struct Panel;

impl Panel {
    pub async fn run_command(
        http: &Http,
        interaction: &CommandInteraction,
    ) -> Result<()> {
        let embed = CreateEmbed::new()
            .description("Click the green button below to verify")
            .colour(Colour::DARK_GREEN);

        let button =
            CreateButton::new("verify").label("Verify").style(ButtonStyle::Success);

        interaction
            .channel_id
            .send_message(http, CreateMessage::new().embed(embed).button(button))
            .await?;

        interaction
            .create_response(
                http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content("Panel sent!")
                        .ephemeral(true),
                ),
            )
            .await?;

        Ok(())
    }

    pub fn register<'a>() -> CreateCommandOption<'a> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "panel",
            "Send a verification panel/button in this channel",
        )
    }

    pub async fn run_component(
        http: &Http,
        interaction: &ComponentInteraction,
        store: &SettingsStore<RolesSettingsRow>,
        pool: &PgPool,
        caps: &Capabilities,
        me: Identity,
    ) -> Result<()> {
        let Some(member) = interaction.member.as_ref() else {
            return Err(VerifyError::NotGuildMember);
        };

        interaction.defer_ephemeral(http).await?;

        let role = verified_role(store, member.guild_id).await?;

        let granted = grant_verified(http, pool, caps, me, member.guild_id, Give {
            user: member.user.id,
            role,
            held: Some(&member.roles),
            reason: None,
        })
        .await
        .map_err(|error| VerifyError::from_grant(error, VerifyError::NotVerified))?;

        interaction
            .edit_response(
                http,
                EditInteractionResponse::new().content(verified_reply(granted)),
            )
            .await?;

        Ok(())
    }
}
