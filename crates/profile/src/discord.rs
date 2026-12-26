use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::umbrella::ME;
use contracts::{PrivacySource, ProfileSection, SectionCx, StatSource};
use futures::future::join3;
use serenity::all::{
    CommandOptionType,
    ComponentInteractionDataKind,
    CreateAttachment,
    CreateCommandOption,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    EditInteractionResponse,
    PartialMember,
    User,
};
use tracing::warn;
use zayden_core::names::guild_name;
use zayden_core::{
    CapabilityBuilder,
    CommandFragment,
    ComponentCtx,
    CoreError,
    Guard,
    HandlerError,
    IdMatch,
    InvocationCtx,
    Module,
    ModuleComponent,
    OverlapError,
    RegistryBuilder,
    Scope,
    Umbrella,
    optional_option,
    parse_options,
};
use zayden_graphics::text::clean;
use zayden_graphics::tiny_skia::Pixmap;
use zayden_graphics::{GraphicsError, Renderer, avatar};

use crate::card::{self, Card};
use crate::collect::{View, collect};
use crate::error::ProfileError;
use crate::privacy;

const ID: &str = "profile";
const FILE_NAME: &str = "profile.png";

pub struct ProfileModule;

impl ProfileModule {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for ProfileModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for ProfileModule {
    fn id(&self) -> &'static str {
        ID
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn PrivacySource>(ID, Arc::new(privacy::DirectMessages));
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_fragment(Profile)?
            .add_fragment(Privacy)?
            .add_component(PrivacyMenu)?;
        Ok(())
    }
}

struct Profile;

#[async_trait]
impl CommandFragment for Profile {
    fn umbrella(&self) -> &'static Umbrella {
        &ME
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "profile",
            "Show a profile card.",
        )
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::User,
            "user",
            "Whose profile. Leave blank for your own.",
        ))
        .add_sub_option(CreateCommandOption::new(
            CommandOptionType::Boolean,
            "private",
            "Show your whole profile, only to you.",
        ))
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let interaction = cx.interaction;
        let http = &cx.ctx.http;
        let guild = interaction.guild_id.ok_or(ProfileError::GuildOnly)?;

        let mut options = parse_options(cx.options());
        let private = optional_option(&mut options, "private").unwrap_or(false);
        let picked: Option<(&User, Option<&PartialMember>)> =
            optional_option(&mut options, "user");
        let (target, nick) = picked.map_or_else(
            || {
                let member = interaction.member();
                let nick = member.and_then(|member| member.nick.as_deref());
                (interaction.user(), nick)
            },
            |(user, member)| {
                (user, member.and_then(|member| member.nick.as_deref()))
            },
        );
        if target.bot() {
            return Err(ProfileError::Bot.into());
        }
        let view = View::choose(interaction.user().id, target.id, private)?;

        match view {
            View::Public => interaction.defer(http).await?,
            View::Own => interaction.defer_ephemeral(http).await?,
        }

        let scope = Scope::new(Some(guild), cx.me.slot);
        let sections = enabled::<dyn ProfileSection>(cx, scope).await;
        let stats = enabled::<dyn StatSource>(cx, scope).await;
        let section_cx = SectionCx {
            pool: &cx.app.db,
            slot: cx.me.slot,
            guild,
            user: target.id,
            stats: &stats,
        };
        let hash = target.avatar.map(|hash| hash.to_string());
        let (sections, avatar, server) = join3(
            collect(&section_cx, &sections, view),
            avatar::fetch(
                &cx.app.http,
                target.id.get(),
                hash.as_deref(),
                card::AVATAR_PX,
            ),
            guild_name(http, guild),
        )
        .await;
        let sections = sections?;

        let card = Card {
            name: drawable_name(target, nick),
            server: server.as_deref(),
            sections: &sections,
        };
        let response = match picture(&card, avatar).await {
            Ok(png) => EditInteractionResponse::new()
                .new_attachment(CreateAttachment::bytes(png, FILE_NAME)),
            Err(error) => {
                warn!(%error, "failed to draw a profile card");
                EditInteractionResponse::new().embed(card::embed(&card))
            },
        };
        interaction.edit_response(http, response).await?;
        Ok(())
    }
}

/// Names made of emoji alone can't be drawn; a username always can.
fn drawable_name<'a>(user: &'a User, nick: Option<&'a str>) -> &'a str {
    [nick, user.global_name.as_deref()]
        .into_iter()
        .flatten()
        .find(|name| clean(name, 1).is_some())
        .unwrap_or(&user.name)
}

async fn enabled<C: ?Sized + Send + Sync + 'static>(
    cx: &InvocationCtx<'_>,
    scope: Scope,
) -> Vec<Arc<C>> {
    cx.caps.all::<C>(scope).await.into_iter().map(|(_, cap)| cap).collect()
}

async fn picture(
    card: &Card<'_>,
    avatar: Option<Pixmap>,
) -> Result<Vec<u8>, GraphicsError> {
    card::render(Renderer::shared()?, card, avatar).await
}

struct Privacy;

#[async_trait]
impl CommandFragment for Privacy {
    fn umbrella(&self) -> &'static Umbrella {
        &ME
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "privacy",
            "Choose what others can see about you.",
        )
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        let features = privacy::features(&cx.caps);
        let choices = privacy::choices(&cx.app.db, cx.interaction.user().id).await?;
        cx.interaction
            .create_response(
                &cx.ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content(privacy::TEXT)
                        .components(vec![privacy::menu(&features, &choices)])
                        .ephemeral(true),
                ),
            )
            .await?;
        Ok(())
    }
}

struct PrivacyMenu;

#[async_trait]
impl ModuleComponent for PrivacyMenu {
    fn module(&self) -> Option<&'static str> {
        Some(ID)
    }

    fn id_match(&self) -> IdMatch {
        IdMatch::Exact(Cow::Borrowed(privacy::MENU_ID))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        let interaction = cx.interaction;
        let ComponentInteractionDataKind::StringSelect { values } =
            &interaction.data.kind
        else {
            return Err(CoreError::invalid_option(privacy::MENU_ID).into());
        };

        let user = interaction.user().id;
        let features = privacy::features(&cx.caps);
        let shown = privacy::shown(&interaction.message.components, &features);
        let changes = privacy::changes(&shown, values);
        privacy::save(&cx.app.db, user, &changes).await?;

        let choices = privacy::choices(&cx.app.db, user).await?;
        interaction
            .create_response(
                &cx.ctx.http,
                CreateInteractionResponse::UpdateMessage(
                    CreateInteractionResponseMessage::new()
                        .content(privacy::TEXT)
                        .components(vec![privacy::menu(&features, &choices)]),
                ),
            )
            .await?;
        Ok(())
    }
}
