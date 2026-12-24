//! The order button other modules post: which titles get one, and that pressing it
//! passes the same checks as `/server host`.

use std::path::PathBuf;
use std::sync::Arc;

use contracts::HostCatalog;
use hosting::commands::order_form;
use hosting::{Catalog, HostingError, HostingModule, HostingRuntime};
use secrecy::SecretString;
use serenity::all::{ApplicationId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::{AppKind, Slot};
use zayden_app::config::{BotConfig, HostingConfig, HostingGame, PelicanConfig};
use zayden_app::state::AppState;
use zayden_core::{
    CapabilityBuilder,
    Identity,
    Module,
    ModuleCtx,
    RegistryBuilder,
    Scope,
};

const ME: Identity = Identity {
    application_id: ApplicationId::new(1),
    user_id: UserId::new(1),
    slot: Slot::Zayden,
    kind: AppKind::Default,
};

fn game(key: &str, name: &str) -> HostingGame {
    HostingGame {
        key: key.to_owned(),
        name: name.to_owned(),
        egg_id: 1,
        env: Vec::new(),
    }
}

fn hosting_config(max_servers: i64) -> HostingConfig {
    HostingConfig {
        panel_url: String::new(),
        kofi_url: String::new(),
        location_ids: Vec::new(),
        trial_hours: 2,
        grace_days: 3,
        reminder_days: 3,
        max_servers,
        max_ram_mib: 1_000_000,
        games: vec![game("paper", "Minecraft: Java"), game("palworld", "Palworld")],
    }
}

fn bot_config(hosting: Option<HostingConfig>) -> BotConfig {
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
        pelican: Some(PelicanConfig {
            base_url: "http://127.0.0.1:1".to_owned(),
            api_key: SecretString::from("test-panel-key"),
            save: None,
        }),
        jellyfin: None,
        hosting,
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

fn runtime(app: &AppState, config: HostingConfig) -> HostingRuntime {
    HostingRuntime::new(app.http.clone(), "http://127.0.0.1:1", "key", config)
}

async fn offered(pool: &PgPool, hosting: Option<HostingConfig>) -> Option<String> {
    let config = bot_config(hosting);
    let app = Arc::new(AppState::new(pool.clone(), &config));
    let module = HostingModule::from_config(&ModuleCtx {
        app: &app,
        config: &config,
        me: ME,
    });
    let mut builder = CapabilityBuilder::new();
    module.provide(&mut builder);
    let caps = builder.build(app);
    caps.get::<dyn HostCatalog>(Scope::new(Some(GuildId::new(1)), Slot::Zayden))
        .await?
        .find("palworld")
        .map(|offer| offer.button_id)
}

#[test]
fn titles_match_exactly_apart_from_case_and_punctuation() {
    let catalog = Catalog::new(&hosting_config(10).games);
    for title in ["Minecraft: Java", "MINECRAFT JAVA", "minecraft-java!"] {
        let offer = catalog.find(title).unwrap();
        assert_eq!(offer.name, "Minecraft: Java", "{title}");
        assert_eq!(offer.button_id, "hosting_order:paper", "{title}");
    }
    for title in ["Minecraft", "Minecraft Java 2", "paper", "", "!!!"] {
        assert_eq!(catalog.find(title), None, "{title}");
    }
}

#[test]
fn a_title_without_letters_matches_no_game() {
    let catalog = Catalog::new(&[game("odd", "???")]);
    assert_eq!(catalog.find("!"), None);
    assert_eq!(Catalog::new(&[]).find("Palworld"), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_button_belongs_to_the_module(pool: PgPool) {
    let config = bot_config(Some(hosting_config(10)));
    let app = Arc::new(AppState::new(pool, &config));
    let module = HostingModule::from_config(&ModuleCtx {
        app: &app,
        config: &config,
        me: ME,
    });
    let mut builder = RegistryBuilder::new();
    module.register(&mut builder).unwrap();
    let parts = builder.into_parts();
    let button = parts.components.lookup("hosting_order:palworld").unwrap();
    assert_eq!(button.module(), Some("hosting"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_a_configured_bot_offers_the_catalog(pool: PgPool) {
    let offer = offered(&pool, Some(hosting_config(10))).await;
    assert_eq!(offer.as_deref(), Some("hosting_order:palworld"));
    assert_eq!(offered(&pool, None).await, None);
}

#[sqlx::test(migrator = "schema::MIGRATOR", fixtures("hosting"))]
async fn the_order_form_checks_the_game_and_the_limits(pool: PgPool) {
    let app = AppState::new(pool.clone(), &bot_config(None));
    let roomy = runtime(&app, hosting_config(100));
    let newcomer = UserId::new(50);

    let form = order_form(&roomy, &pool, &app.entitlements, newcomer, "palworld")
        .await
        .unwrap();
    let form = serde_json::to_value(form).unwrap();
    assert_eq!(form["custom_id"], "hosting_spec:palworld");

    let unknown =
        order_form(&roomy, &pool, &app.entitlements, newcomer, "gone").await;
    assert!(matches!(unknown, Err(HostingError::UnknownGame(_))));

    let owner = UserId::new(1);
    let capped =
        order_form(&roomy, &pool, &app.entitlements, owner, "palworld").await;
    assert!(matches!(capped, Err(HostingError::ServerCap { .. })));

    let full = runtime(&app, hosting_config(1));
    let refused =
        order_form(&full, &pool, &app.entitlements, newcomer, "palworld").await;
    assert!(matches!(refused, Err(HostingError::NoCapacity(_))));

    let empty = HostingConfig { games: Vec::new(), ..hosting_config(100) };
    let empty = runtime(&app, empty);
    let disabled =
        order_form(&empty, &pool, &app.entitlements, newcomer, "palworld").await;
    assert!(matches!(disabled, Err(HostingError::Disabled)));
}
