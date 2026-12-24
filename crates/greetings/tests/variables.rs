use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use contracts::{
    ContractError,
    Kinship,
    LevelReader,
    PrivacyFeature,
    PrivacyGroup,
    ProfileSection,
    Relation,
    Section,
    SectionCx,
    SectionInfo,
};
use greetings::{GreetingKind, VARIABLES, Values, compose, reply};
use secrecy::SecretString;
use serde_json::json;
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::config::BotConfig;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder};

const TARGET: UserId = UserId::new(1);
const INVOKER: UserId = UserId::new(2);
const GUILD: GuildId = GuildId::new(9);
const BOTH: &str = "Partner: {partner}\nLevel: {level}";

static FAMILY: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.family",
        label: "Family",
        description: "Family.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 70,
};

static LEVELS: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.levels",
        label: "Level",
        description: "Level.",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 10,
};

struct Shared(&'static SectionInfo);

#[async_trait]
impl ProfileSection for Shared {
    fn info(&self) -> &'static SectionInfo {
        self.0
    }

    async fn section(
        &self,
        _cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        Ok(None)
    }
}

struct Partners(&'static [u64]);

#[async_trait]
impl Kinship for Partners {
    async fn relation(
        &self,
        _conn: &mut PgConnection,
        _guild: GuildId,
        _a: UserId,
        _b: UserId,
    ) -> Result<Relation, ContractError> {
        Ok(Relation::None)
    }

    async fn partners(
        &self,
        _conn: &mut PgConnection,
        _guild: GuildId,
        _user: UserId,
    ) -> Result<Vec<UserId>, ContractError> {
        Ok(self.0.iter().copied().map(UserId::new).collect())
    }
}

/// `None` fails the read.
struct Level(Option<i32>);

#[async_trait]
impl LevelReader for Level {
    async fn global_level(
        &self,
        _conn: &mut PgConnection,
        _slot: Slot,
        _user: UserId,
    ) -> Result<i32, ContractError> {
        Ok(99)
    }

    async fn guild_level(
        &self,
        _conn: &mut PgConnection,
        _slot: Slot,
        _guild: GuildId,
        _user: UserId,
    ) -> Result<i32, ContractError> {
        self.0.ok_or(ContractError::InvalidAmount(0))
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

fn caps(
    app: &Arc<AppState>,
    partners: &'static [u64],
    level: Option<i32>,
) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn Kinship>("family", Arc::new(Partners(partners)));
    builder.offer::<dyn ProfileSection>("family", Arc::new(Shared(&FAMILY)));
    builder.offer::<dyn LevelReader>("levels", Arc::new(Level(level)));
    builder.offer::<dyn ProfileSection>("levels", Arc::new(Shared(&LEVELS)));
    builder.build(Arc::clone(app))
}

async fn load(template: &str, pool: &PgPool, caps: &Capabilities) -> Values {
    Values::load(template, pool, caps, Slot::Zayden, GUILD, TARGET).await
}

async fn hide(pool: &PgPool, user: i64, feature: &str) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    zayden_app::privacy::set(&mut conn, user, &[(feature, false)]).await
}

fn values(partners: &[u64], level: Option<i32>) -> Values {
    Values { partners: partners.iter().copied().map(UserId::new).collect(), level }
}

fn morning(template: &str, values: &Values) -> String {
    compose(template, GreetingKind::Morning, TARGET, INVOKER, values)
}

#[test]
fn both_variables_are_filled() {
    assert_eq!(
        morning(
            "Hi {user}, love to {partner}. Level {level}!",
            &values(&[3, 4], Some(12))
        ),
        "Hi <@1>, love to <@3> and <@4>. Level 12!"
    );
}

#[test]
fn every_listed_variable_is_filled() {
    for (name, _) in VARIABLES {
        let message = morning(name, &values(&[3], Some(1)));

        assert!(!message.contains(name), "{name} was left in {message}");
    }
}

#[test]
fn a_line_without_a_value_is_left_out() {
    let template = "Hi {user}\nSay hi to {partner} too\nLevel {level}!";

    assert_eq!(morning(template, &values(&[], Some(2))), "Hi <@1>\nLevel 2!");
    assert_eq!(
        morning(template, &values(&[3], None)),
        "Hi <@1>\nSay hi to <@3> too"
    );
    assert_eq!(morning(template, &values(&[], None)), "Hi <@1>");
}

#[test]
fn a_line_needs_every_variable_it_names() {
    assert_eq!(
        morning("{partner} is level {level}\nBye", &values(&[3], None)),
        "Bye"
    );
}

#[test]
fn nothing_left_sends_the_default_message() {
    let none = Values::default();

    assert_eq!(morning("Level {level}", &none), "Good morning, <@1>!");
    assert_eq!(morning("{partner}\n\n{level}", &none), "Good morning, <@1>!");
    assert_eq!(
        compose("{level}", GreetingKind::Night, TARGET, INVOKER, &none),
        "Good night, <@1>!"
    );
}

#[test]
fn unknown_variables_stay() {
    assert_eq!(
        morning("{server} {Level} {author}", &Values::default()),
        "{server} {Level} <@2>"
    );
}

#[test]
fn only_the_greeted_member_is_pinged() {
    let response = serde_json::to_value(reply(Some("<@1> <@3>".into()), TARGET))
        .unwrap_or_default();

    assert_eq!(
        response.get("allowed_mentions"),
        Some(&json!({ "parse": [], "users": ["1"], "roles": [] }))
    );
    assert_eq!(response.get("content"), Some(&json!("<@1> <@3>")));
}

#[test]
fn an_image_alone_has_no_content() {
    let response = serde_json::to_value(reply(None, TARGET)).unwrap_or_default();

    assert_eq!(response.get("content"), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn values_come_from_the_providers(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, &[3, 4], Some(7));

    assert_eq!(load(BOTH, &pool, &caps).await, values(&[3, 4], Some(7)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_named_variables_are_looked_up(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, &[3], Some(7));

    assert_eq!(load("Hi {user}", &pool, &caps).await, Values::default());
    assert_eq!(load("{level}", &pool, &caps).await, values(&[], Some(7)));
    assert_eq!(load("{partner}", &pool, &caps).await, values(&[3], None));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_member_who_hides_a_section_gives_no_value(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, &[3], Some(7));

    hide(&pool, 1, "profile.family").await.unwrap();
    assert_eq!(load(BOTH, &pool, &caps).await, values(&[], Some(7)));

    hide(&pool, 1, "profile.levels").await.unwrap();
    assert_eq!(load(BOTH, &pool, &caps).await, Values::default());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_partner_who_hides_their_family_is_left_out(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, &[3, 4], None);

    hide(&pool, 3, "profile.family").await.unwrap();

    assert_eq!(load("{partner}", &pool, &caps).await, values(&[4], None));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn level_zero_is_no_value(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, &[], Some(0));

    assert_eq!(load(BOTH, &pool, &caps).await, Values::default());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failed_read_is_no_value(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, &[3], None);

    assert_eq!(load(BOTH, &pool, &caps).await, values(&[3], None));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_switched_off_module_gives_no_value(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, &[3], Some(7));
    app.modules.set(9, Slot::Zayden, "family", false).await.unwrap();

    assert_eq!(load(BOTH, &pool, &caps).await, values(&[], Some(7)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn without_providers_there_are_no_values(pool: PgPool) {
    let caps = Capabilities::empty(app(&pool));

    assert_eq!(load(BOTH, &pool, &caps).await, Values::default());
}
