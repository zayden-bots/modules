use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::privacy::LEADERBOARDS;
use contracts::umbrella::TOP;
use contracts::{
    BoardDef,
    BoardGroup,
    BoardPage,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    PrivacySource,
    ProfileSection,
    ScopeKind,
    Unit,
};
use leaderboard::{LeaderboardError, LeaderboardModule, find_board};
use secrecy::SecretString;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::config::BotConfig;
use zayden_app::state::AppState;
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{
    Capabilities,
    CapabilityBuilder,
    Module,
    OverlapError,
    RegistryBuilder,
    RegistryParts,
    Scope,
};

const GUILD: GuildId = GuildId::new(1_234_567_890);
const SCOPE: Scope = Scope::new(Some(GUILD), Slot::Zayden);

const BASE: BoardDef = BoardDef {
    key: "arcade.pie",
    choice: "pie",
    label: "Pie",
    emoji: "🥧",
    value_label: "Points",
    prefix: "",
    unit: Unit::None,
    extra: &[],
    scopes: &[ScopeKind::Server, ScopeKind::Global],
    periods: &[BoardPeriod::All],
    note: None,
    empty: "Empty.",
    ranks_users: true,
};

static ARCADE: BoardGroup =
    BoardGroup { name: "arcade", description: "Arcade scores.", option: "game" };
static ARCADE_BOARDS: [BoardDef; 2] =
    [BASE, BoardDef { key: "arcade.word", choice: "word", label: "Word", ..BASE }];
static LEVELS: BoardGroup =
    BoardGroup { name: "levels", description: "XP and levels.", option: "board" };
static LEVEL_BOARDS: [BoardDef; 1] = [BoardDef { key: "levels.xp", ..BASE }];

struct Fake {
    group: &'static BoardGroup,
    boards: &'static [BoardDef],
}

#[async_trait]
impl BoardProvider for Fake {
    fn group(&self) -> &'static BoardGroup {
        self.group
    }

    fn boards(&self) -> &'static [BoardDef] {
        self.boards
    }

    async fn page(
        &self,
        _pool: &PgPool,
        _q: &BoardQuery,
    ) -> Result<BoardPage, ContractError> {
        Ok(BoardPage { entries: Vec::new(), has_next: false })
    }

    async fn rank_of(
        &self,
        _pool: &PgPool,
        _q: &BoardQuery,
        _user: UserId,
    ) -> Result<Option<u64>, ContractError> {
        Ok(None)
    }
}

fn config() -> BotConfig {
    BotConfig {
        discord_token: SecretString::from("test-bot-token"),
        bungie_api_key: None,
        ai_provider_key: None,
        google_api_key: None,
        discord_client_secret: None,
        spotify: None,
        ai_api_endpoint: String::new(),
        ai_model: String::new(),
        ai_model_structured: String::new(),
        ai_model_pro: String::new(),
        bot_owner: 0,
        zayden_guild: 0,
        llamad2_guild: 0,
        zayden_id: 0,
        maria_id: None,
        auto_leave: false,
        error_log_webhook: None,
        normal_log_webhook: None,
        cf_proxy_url: None,
        deadlock_api_key: None,
        youtube_cookies: None,
        palworld_paldex_url: None,
        palworld_palcalc_url: None,
        palworld_save_dir: None,
        palworld_uploads_dir: PathBuf::new(),
        pelican: None,
        jellyfin: None,
        hosting: None,
        redirect_uri: String::new(),
        dashboard_url: String::new(),
        bind_addr: String::new(),
        invite_url: None,
        upgrade_url: None,
        kofi_verification_token: None,
        patreon: None,
        youtube: None,
        discord_sku_pro: None,
        discord_sku_ultra: None,
        radio_stations: Arc::from(Vec::new()),
    }
}

fn app(pool: &PgPool) -> Arc<AppState> {
    Arc::new(AppState::new(pool.clone(), &config()))
}

fn providers(app: &Arc<AppState>) -> Capabilities {
    let mut caps = CapabilityBuilder::new();
    caps.offer::<dyn BoardProvider>(
        "arcade",
        Arc::new(Fake { group: &ARCADE, boards: &ARCADE_BOARDS }),
    );
    caps.offer::<dyn BoardProvider>(
        "levels",
        Arc::new(Fake { group: &LEVELS, boards: &LEVEL_BOARDS }),
    );
    caps.build(Arc::clone(app))
}

fn registered(caps: &Capabilities) -> Result<RegistryParts, OverlapError> {
    let module = LeaderboardModule::new();
    let mut builder = RegistryBuilder::new();
    module.register(&mut builder)?;
    module.register_shared(&mut builder, caps)?;
    builder.check()?;
    Ok(builder.into_parts())
}

async fn found(caps: &Capabilities, key: &str) -> Result<&'static str, String> {
    find_board(caps, SCOPE, key)
        .await
        .map(|(_, board)| board.key)
        .map_err(|e| e.to_string())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn no_provider_means_no_fragments(pool: PgPool) {
    let parts = registered(&Capabilities::empty(app(&pool))).unwrap();

    assert!(parts.fragments.is_empty());
    assert!(parts.commands.is_empty());
    let component = parts.components.lookup("lb:1:arcade.pie:s:a:1:n").unwrap();
    assert_eq!(component.module(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn every_provider_gets_a_fragment_before_me(pool: PgPool) {
    let parts = registered(&providers(&app(&pool))).unwrap();

    let fragments: Vec<_> = parts
        .fragments
        .iter()
        .map(|fragment| (fragment_path(&**fragment), fragment.module()))
        .collect();

    // `levels` has no toggle, and boot validation rejects ids it does not know.
    assert_eq!(fragments, [
        ("top arcade".to_owned(), Some("arcade")),
        ("top levels".to_owned(), None),
        ("top me".to_owned(), None),
    ]);
    for fragment in &parts.fragments {
        assert_eq!(fragment.umbrella(), &TOP);
        assert_eq!(fragment.group(), None);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_assembled_command_fits_discords_limits(pool: PgPool) {
    let parts = registered(&providers(&app(&pool))).unwrap();

    let commands = assemble(&parts.fragments, |_| true);

    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_board_is_found_by_key(pool: PgPool) {
    let caps = providers(&app(&pool));

    assert_eq!(found(&caps, "arcade.word").await.as_deref(), Ok("arcade.word"));
    assert_eq!(found(&caps, "levels.xp").await.as_deref(), Ok("levels.xp"));
    assert_eq!(
        found(&caps, "arcade.gone").await,
        Err(LeaderboardError::OutOfDate.to_string())
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_disabled_modules_board_is_turned_off(pool: PgPool) {
    let app = app(&pool);
    let caps = providers(&app);
    app.modules
        .set(GUILD.get().cast_signed(), Slot::Zayden, "arcade", false)
        .await
        .unwrap();

    assert_eq!(
        found(&caps, "arcade.pie").await,
        Err("This board is turned off for this server.".to_owned())
    );
    assert_eq!(found(&caps, "levels.xp").await.as_deref(), Ok("levels.xp"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_privacy_choice_and_the_wins_are_offered(pool: PgPool) {
    let mut builder = CapabilityBuilder::new();
    LeaderboardModule::new().provide(&mut builder);
    let caps = builder.build(app(&pool));

    let features: Vec<_> = caps
        .offered::<dyn PrivacySource>()
        .iter()
        .flat_map(|(_, source)| source.features())
        .copied()
        .collect();
    assert_eq!(features, [&LEADERBOARDS]);
    let sections: Vec<_> = caps
        .offered::<dyn ProfileSection>()
        .iter()
        .map(|(_, section)| section.info().feature.key)
        .collect();
    assert_eq!(sections, ["profile.wins"]);
}
