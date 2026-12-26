use std::borrow::Cow;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::board::MAX_PAGE;
use contracts::umbrella::TOP;
use contracts::{
    BoardDef,
    BoardProvider,
    BoardQuery,
    Place,
    PrivacySource,
    ProfileSection,
    ScopeKind,
};
use jiff::Timestamp;
use serenity::all::{
    CommandInteraction,
    CommandOptionType,
    ComponentInteraction,
    Context,
    CreateCommandOption,
    CreateComponent,
    CreateEmbed,
    CreateInteractionResponse,
    CreateInteractionResponseMessage,
    EditInteractionResponse,
    GuildId,
    Http,
    MessageFlags,
    UserId,
};
use sqlx::PgPool;
use tokio::sync::RwLock;
use tracing::error;
use zayden_app::tasks::Task;
use zayden_core::paginate::{PAGE_SIZE, page_of_rank};
use zayden_core::{
    Capabilities,
    CapabilityBuilder,
    CommandFragment,
    ComponentCtx,
    CronJob,
    CronResult,
    Guard,
    HandlerError,
    IdMatch,
    Identity,
    InvocationCtx,
    Module,
    ModuleComponent,
    OverlapError,
    RegistryBuilder,
    RuntimeState,
    Scope,
    TaskCtx,
    Umbrella,
    as_u64,
    display_safe,
    reply,
    update,
};

use crate::announce::ANNOUNCE;
use crate::custom_id::{self, LbId, LbNav};
use crate::error::{LeaderboardError, Result};
use crate::names::{Label, Names};
use crate::privacy::{Audience, LeaderboardPrivacy};
use crate::tasks::board_in;
use crate::wins::WinsSection;
use crate::{announce, close, me, options, posts, render, tasks};

const ID: &str = "leaderboard";
const TICK_ID: &str = "leaderboard_tick";
/// A minute past, so a period has closed and its last writes are in.
const TICK_SCHEDULE: &str = "0 1-59/10 * * * * *";

pub struct LeaderboardModule {
    names: Arc<Names>,
}

impl LeaderboardModule {
    #[must_use]
    pub fn new() -> Self {
        Self { names: Arc::new(Names::new()) }
    }
}

impl Default for LeaderboardModule {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Module for LeaderboardModule {
    fn id(&self) -> &'static str {
        ID
    }

    fn register(&self, b: &mut RegistryBuilder) -> Result<(), OverlapError> {
        b.add_component(BoardComponent { names: Arc::clone(&self.names) })?;
        Ok(())
    }

    fn register_shared(
        &self,
        b: &mut RegistryBuilder,
        caps: &Capabilities,
    ) -> Result<(), OverlapError> {
        let providers = caps.offered::<dyn BoardProvider>();
        if providers.is_empty() {
            return Ok(());
        }
        for (module, provider) in providers {
            b.add_fragment(BoardFragment {
                module: zayden_app::modules::find(module).map(|def| def.id),
                provider,
                names: Arc::clone(&self.names),
            })?;
        }
        b.add_fragment(MeFragment)?;
        Ok(())
    }

    fn provide(&self, caps: &mut CapabilityBuilder) {
        caps.offer::<dyn PrivacySource>(ID, Arc::new(LeaderboardPrivacy));
        caps.offer::<dyn ProfileSection>(ID, Arc::new(WinsSection));
    }

    fn entity_jobs(&self, me: Identity) -> Vec<CronResult> {
        vec![CronJob::new(TICK_ID, TICK_SCHEDULE).map(|job| {
            job.set_action(move |_ctx: Context, pool: PgPool| async move {
                if let Err(error) = tasks::tick(&pool, me, Timestamp::now()).await {
                    error!(?error, "leaderboard tick failed");
                }
            })
        })]
    }

    fn task_kinds(&self) -> &'static [&'static str] {
        tasks::KINDS
    }

    async fn run_task(
        &self,
        cx: &TaskCtx<'_>,
        task: &Task,
    ) -> Result<(), HandlerError> {
        self.run(cx, task).await.map_err(HandlerError::from)
    }
}

impl LeaderboardModule {
    async fn run(&self, cx: &TaskCtx<'_>, task: &Task) -> Result<()> {
        let (http, pool, slot) = (&cx.ctx.http, &cx.app.db, cx.me.slot);
        match task.kind.as_str() {
            tasks::GUILD => {
                let payload: tasks::GuildPayload = task.payload()?;
                let guild = GuildId::new(as_u64(payload.guild));
                tasks::run_guild(cx, &self.names, guild).await
            },
            tasks::CLOSE => {
                let now = Timestamp::now();
                close::run(pool, &cx.caps, slot, cx.me.user_id, now).await;
                Ok(())
            },
            ANNOUNCE => {
                let post = task.payload()?;
                announce::run(pool, http, &self.names, slot, &task.key, post).await
            },
            tasks::TAKE_DOWN => {
                posts::take_down(http, task.payload()?).await?;
                Ok(())
            },
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Command(&'a CommandInteraction),
    Component(&'a ComponentInteraction),
}

impl Target<'_> {
    /// Whether the button is on a message that only its presser sees.
    fn is_private(self) -> bool {
        match self {
            Self::Command(_) => false,
            Self::Component(interaction) => interaction
                .message
                .flags
                .is_some_and(|flags| flags.contains(MessageFlags::EPHEMERAL)),
        }
    }

    /// `secret` answers with a new message that only the reader sees.
    async fn defer(self, http: &Http, secret: bool) -> serenity::Result<()> {
        match (self, secret) {
            (Self::Command(interaction), false) => interaction.defer(http).await,
            (Self::Command(interaction), true) => {
                interaction.defer_ephemeral(http).await
            },
            (Self::Component(interaction), false) => interaction.defer(http).await,
            (Self::Component(interaction), true) => {
                interaction.defer_ephemeral(http).await
            },
        }
    }

    async fn respond(
        self,
        http: &Http,
        secret: bool,
        embed: CreateEmbed<'static>,
        components: Vec<CreateComponent<'static>>,
    ) -> serenity::Result<()> {
        if secret {
            let message = CreateInteractionResponseMessage::new()
                .embed(embed)
                .components(components)
                .ephemeral(true);
            let response = CreateInteractionResponse::Message(message);
            return match self {
                Self::Command(interaction) => {
                    interaction.create_response(http, response).await
                },
                Self::Component(interaction) => {
                    interaction.create_response(http, response).await
                },
            };
        }
        match self {
            Self::Command(interaction) => {
                reply(http, interaction, embed, components).await
            },
            Self::Component(interaction) => {
                update(http, interaction, embed, components).await
            },
        }
    }

    async fn edit(
        self,
        http: &Http,
        embed: CreateEmbed<'static>,
        components: Vec<CreateComponent<'static>>,
    ) -> serenity::Result<()> {
        let edit =
            EditInteractionResponse::new().embed(embed).components(components);
        match self {
            Self::Command(interaction) => {
                interaction.edit_response(http, edit).await?;
            },
            Self::Component(interaction) => {
                interaction.edit_response(http, edit).await?;
            },
        }
        Ok(())
    }
}

/// Loads the page before acknowledging, so a failure can still be answered.
async fn show(
    ctx: &Context,
    pool: &PgPool,
    names: &Names,
    provider: &dyn BoardProvider,
    query: &BoardQuery,
    target: Target<'_>,
    audience: Audience,
) -> Result<()> {
    let secret = audience != Audience::Everyone && !target.is_private();
    let page = provider.page(pool, query).await?;
    let slow = page.entries.iter().any(|entry| {
        matches!(Label::of(query.place, entry.subject), Label::Name(_))
    });
    if slow {
        target.defer(&ctx.http, secret).await?;
    }

    let labels =
        names.resolve(&ctx.http, pool, audience, query.place, &page.entries).await;
    let emojis = ctx.data::<RwLock<RuntimeState>>().read().await.emojis();
    let (embed, components) = render::render(query, &page, &labels, &emojis);
    if slow {
        target.edit(&ctx.http, embed, components).await?;
    } else {
        target.respond(&ctx.http, secret, embed, components).await?;
    }
    Ok(())
}

async fn page_with(
    pool: &PgPool,
    provider: &dyn BoardProvider,
    query: &BoardQuery,
    user: UserId,
) -> Result<Option<u32>> {
    let rank = provider.rank_of(pool, query, user).await?;
    Ok(rank.map(|rank| page_of_rank(rank, PAGE_SIZE).min(MAX_PAGE)))
}

struct BoardFragment {
    module: Option<&'static str>,
    provider: Arc<dyn BoardProvider>,
    names: Arc<Names>,
}

impl BoardFragment {
    async fn open(&self, cx: &InvocationCtx<'_>) -> Result<()> {
        let guild = cx.interaction.guild_id.ok_or(LeaderboardError::GuildOnly)?;
        let selection = options::parse(
            self.provider.group(),
            self.provider.boards(),
            cx.options(),
        )?;
        let mut query = BoardQuery {
            slot: cx.me.slot,
            board: selection.board,
            place: match selection.scope {
                ScopeKind::Server => Place::Server(guild),
                ScopeKind::Channel => {
                    Place::Channel { guild, channel: cx.interaction.channel_id }
                },
                ScopeKind::Global => Place::Global,
            },
            period: selection.period,
            start: None,
            page: 1,
        };

        let pool = &cx.app.db;
        let mut audience = Audience::Everyone;
        if let Some(user) = selection.user {
            audience =
                Audience::of(pool, query.place, cx.interaction.user().id, user.id)
                    .await?;
            query.page = page_with(pool, &*self.provider, &query, user.id)
                .await?
                .ok_or_else(|| {
                    LeaderboardError::MemberNotRanked(display_safe(
                        user.display_name(),
                    ))
                })?;
        }
        show(
            cx.ctx,
            pool,
            &self.names,
            &*self.provider,
            &query,
            Target::Command(cx.interaction),
            audience,
        )
        .await
    }
}

#[async_trait]
impl CommandFragment for BoardFragment {
    fn umbrella(&self) -> &'static Umbrella {
        &TOP
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        options::definition(self.provider.group(), self.provider.boards())
    }

    fn module(&self) -> Option<&'static str> {
        self.module
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        self.open(cx).await.map_err(HandlerError::from)
    }
}

struct MeFragment;

async fn show_ranks(cx: &InvocationCtx<'_>) -> Result<()> {
    let guild = cx.interaction.guild_id.ok_or(LeaderboardError::GuildOnly)?;
    let user = cx.interaction.user().id;
    // The reply names who asked.
    match Audience::of(&cx.app.db, Place::Server(guild), user, user).await? {
        Audience::Everyone => cx.interaction.defer(&cx.ctx.http).await?,
        Audience::Only(_) => cx.interaction.defer_ephemeral(&cx.ctx.http).await?,
    }

    let slot = cx.me.slot;
    let providers =
        cx.caps.all::<dyn BoardProvider>(Scope::new(Some(guild), slot)).await;
    let ranked = me::ranks(&cx.app.db, slot, guild, user, providers).await;
    cx.interaction
        .edit_response(
            &cx.ctx.http,
            EditInteractionResponse::new().embed(me::render(ranked)),
        )
        .await?;
    Ok(())
}

#[async_trait]
impl CommandFragment for MeFragment {
    fn umbrella(&self) -> &'static Umbrella {
        &TOP
    }

    fn definition(&self) -> CreateCommandOption<'static> {
        CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "me",
            "Your rank on every board.",
        )
    }

    async fn run(&self, cx: &InvocationCtx<'_>) -> Result<(), HandlerError> {
        show_ranks(cx).await.map_err(HandlerError::from)
    }
}

/// The enabled provider that owns the board `key`.
pub async fn find_board(
    caps: &Capabilities,
    scope: Scope,
    key: &str,
) -> Result<(Arc<dyn BoardProvider>, &'static BoardDef)> {
    let enabled = caps.all::<dyn BoardProvider>(scope).await;
    if let Some(found) = board_in(&enabled, key) {
        return Ok(found);
    }
    Err(if board_in(&caps.offered(), key).is_some() {
        LeaderboardError::TurnedOff
    } else {
        LeaderboardError::OutOfDate
    })
}

struct BoardComponent {
    names: Arc<Names>,
}

impl BoardComponent {
    async fn turn(&self, cx: &ComponentCtx<'_>) -> Result<()> {
        let id = LbId::parse(&cx.interaction.data.custom_id)
            .ok_or(LeaderboardError::OutOfDate)?;
        let guild = cx.interaction.guild_id.ok_or(LeaderboardError::GuildOnly)?;
        let slot = cx.me.slot;
        let (provider, board) =
            find_board(&cx.caps, Scope::new(Some(guild), slot), id.key).await?;
        let mut query =
            id.query(slot, guild, board).ok_or(LeaderboardError::OutOfDate)?;

        let pool = &cx.app.db;
        let user = cx.interaction.user().id;
        let target = Target::Component(cx.interaction);
        let mut audience = if target.is_private() {
            Audience::Only(user)
        } else {
            Audience::Everyone
        };
        if id.nav == LbNav::Me {
            if audience == Audience::Everyone {
                audience = Audience::of(pool, query.place, user, user).await?;
            }
            query.page = page_with(pool, &*provider, &query, user)
                .await?
                .ok_or(LeaderboardError::NotRanked)?;
        }
        show(cx.ctx, pool, &self.names, &*provider, &query, target, audience).await
    }
}

#[async_trait]
impl ModuleComponent for BoardComponent {
    fn id_match(&self) -> IdMatch {
        IdMatch::Prefix(Cow::Borrowed(custom_id::PREFIX))
    }

    fn guard(&self, _custom_id: &str) -> Guard {
        Guard::Anyone
    }

    async fn run(&self, cx: &ComponentCtx<'_>) -> Result<(), HandlerError> {
        self.turn(cx).await.map_err(HandlerError::from)
    }
}
