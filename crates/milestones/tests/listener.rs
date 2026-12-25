#[path = "common/caps.rs"]
mod caps;
mod common;

use std::sync::Arc;
use std::time::Duration;

use caps::{app, ledger};
use common::{NONE, OF, add_rule, register_apps, roles_of};
use contracts::levels::LEVEL_STAT;
use contracts::stats::{notify, record};
use contracts::{
    LedgerStats,
    LevelUp,
    LevelUpListener,
    StatChange,
    StatInfo,
    StatListener,
    StatRef,
    StatSource,
};
use milestones::{MilestonesModule, rules};
use serde_json::Value;
use serenity::all::UserId;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use zayden_app::state::AppState;
use zayden_app::stats::{Bump, StatDef};
use zayden_core::fragment::{assemble, check_limits, fragment_path};
use zayden_core::{
    Capabilities,
    CapabilityBuilder,
    Module,
    OverlapError,
    RegistryBuilder,
    RegistryParts,
    Scope,
    as_u64,
};

const USER: i64 = 100;
const VERIFIED: StatInfo = StatInfo {
    key: "verify.verified",
    label: "Verified",
    prefix: "",
    suffix: "",
    flag: true,
};

static FLAGS: [StatInfo; 1] = [VERIFIED];

fn module_caps(pool: &PgPool) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    MilestonesModule::new().provide(&mut builder);
    builder.build(app(pool))
}

fn flags(app: &Arc<AppState>) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn StatSource>("verify", Arc::new(LedgerStats(&FLAGS)));
    builder.build(Arc::clone(app))
}

fn stat_listener(caps: &Capabilities) -> Option<Arc<dyn StatListener>> {
    caps.offered::<dyn StatListener>().pop().map(|(_, listener)| listener)
}

const fn points(amount: i64) -> Bump {
    Bump { user: USER, stat: StatDef::counter(OF.stat), amount }
}

fn shared_parts(caps: &Capabilities) -> Result<RegistryParts, OverlapError> {
    let mut builder = RegistryBuilder::new();
    MilestonesModule::new().register_shared(&mut builder, caps)?;
    Ok(builder.into_parts())
}

fn paths(parts: &RegistryParts) -> Vec<String> {
    parts.fragments.iter().map(|fragment| fragment_path(&**fragment)).collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_recorded_stat_grants_in_the_same_transaction(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    let caps = module_caps(&pool);
    let (slot, guild) = (OF.slot, Some(OF.guild));

    let mut tx = pool.begin().await.unwrap();
    record(&mut tx, &caps, slot, guild, "a", &[points(9)]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), NONE);

    let mut tx = pool.begin().await.unwrap();
    record(&mut tx, &caps, slot, guild, "b", &[points(1)]).await.unwrap();
    assert_eq!(roles_of(&mut *tx, OF, USER).await.unwrap(), [110]);
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), NONE);
    tx.rollback().await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), NONE);

    let mut tx = pool.begin().await.unwrap();
    record(&mut tx, &caps, slot, guild, "c", &[points(1)]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [110]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn watched_stats_are_known_after_the_first_change(pool: PgPool) {
    let (slot, guild) = (OF.slot, OF.guild);
    add_rule(&pool, OF, 10, 110, true).await.unwrap();
    let caps = module_caps(&pool);
    let listener = stat_listener(&caps).unwrap();
    assert!(listener.watches(slot, guild, "arcade.pie").await, "unsure means yes");

    let mut conn = pool.acquire().await.unwrap();
    record(&mut conn, &caps, slot, Some(guild), "a", &[points(1)]).await.unwrap();

    assert!(listener.watches(slot, guild, OF.stat).await);
    assert!(!listener.watches(slot, guild, "arcade.pie").await);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_change_needs_no_second_connection(
    _: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        .connect_with(connect)
        .await
        .unwrap();
    register_apps(&pool).await.unwrap();
    add_rule(&pool, OF, 1, 110, true).await.unwrap();
    let caps = module_caps(&pool);
    // Bots know the module states before a game starts.
    caps.all::<dyn StatListener>(Scope::new(Some(OF.guild), OF.slot)).await;

    let mut tx = pool.begin().await.unwrap();
    record(&mut tx, &caps, OF.slot, Some(OF.guild), "a", &[points(1)])
        .await
        .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), [110]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_guild_level_up_gives_the_level_role(pool: PgPool) {
    let levels = StatRef { stat: LEVEL_STAT, ..OF };
    register_apps(&pool).await.unwrap();
    add_rule(&pool, levels, 10, 110, true).await.unwrap();
    let caps = module_caps(&pool);
    let (_, listener) = caps.offered::<dyn LevelUpListener>().pop().unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let global = LevelUp {
        slot: OF.slot,
        guild: None,
        user: UserId::new(as_u64(USER)),
        level: 10,
    };

    listener.on_level_up(&mut conn, &global).await.unwrap();
    assert_eq!(roles_of(&pool, levels, USER).await.unwrap(), NONE);

    let in_guild = LevelUp { guild: Some(OF.guild), ..global };
    listener.on_level_up(&mut conn, &in_guild).await.unwrap();
    assert_eq!(roles_of(&pool, levels, USER).await.unwrap(), [110]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn commands_appear_only_when_a_stat_is_offered(pool: PgPool) {
    let app = app(&pool);

    let none = shared_parts(&Capabilities::empty(Arc::clone(&app))).unwrap();
    assert_eq!(paths(&none), Vec::<String>::new());

    let parts = shared_parts(&ledger(&app)).unwrap();

    assert_eq!(paths(&parts), [
        "admin milestones add",
        "admin milestones remove",
        "admin milestones list"
    ]);
    assert_eq!(parts.commands.len(), 0);
    let commands = assemble(&parts.fragments, |_| true);
    assert_eq!(commands.len(), 1);
    assert_eq!(check_limits(&commands), Ok(()));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_yes_or_no_stat_gives_its_role_at_one(pool: PgPool) {
    let flag = StatRef { stat: VERIFIED.key, ..OF };
    register_apps(&pool).await.unwrap();
    let goal = rules::goal(&VERIFIED, Some(5)).unwrap();
    add_rule(&pool, flag, goal, 110, true).await.unwrap();
    let caps = module_caps(&pool);
    let change = StatChange {
        slot: flag.slot,
        guild: flag.guild,
        user: UserId::new(as_u64(USER)),
        stat: flag.stat.to_owned(),
        value: 1,
    };

    let mut conn = pool.acquire().await.unwrap();
    notify(&mut conn, &caps, flag.slot, flag.guild, &[change]).await.unwrap();

    assert_eq!(roles_of(&pool, flag, USER).await.unwrap(), [110]);
}

/// The options of `add` and `remove` as `(name, required)`.
fn options(caps: &Capabilities) -> Vec<Vec<(String, bool)>> {
    let parts =
        shared_parts(caps).unwrap_or_else(|_| RegistryBuilder::new().into_parts());
    parts
        .fragments
        .iter()
        .take(2)
        .map(|fragment| {
            let json =
                serde_json::to_value(fragment.definition()).unwrap_or_default();
            let options = json.get("options").and_then(Value::as_array).cloned();
            options
                .unwrap_or_default()
                .iter()
                .map(|option| {
                    let name = option.get("name").and_then(Value::as_str);
                    let required = option.get("required").and_then(Value::as_bool);
                    (
                        name.unwrap_or_default().to_owned(),
                        required.unwrap_or_default(),
                    )
                })
                .collect()
        })
        .collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_number_is_optional_once_a_stat_needs_none(pool: PgPool) {
    let app = app(&pool);
    let list = |options: &[(&str, bool)]| -> Vec<(String, bool)> {
        options
            .iter()
            .map(|(name, required)| ((*name).to_owned(), *required))
            .collect()
    };

    assert_eq!(options(&ledger(&app)), [
        list(&[("stat", true), ("role", true), ("value", true), ("keep", false)]),
        list(&[("stat", true), ("value", true), ("role", false)]),
    ]);
    assert_eq!(options(&flags(&app)), [
        list(&[("stat", true), ("role", true), ("value", false), ("keep", false)]),
        list(&[("stat", true), ("value", false), ("role", false)]),
    ]);
}

#[test]
fn only_a_number_stat_needs_a_number() {
    let number = StatInfo { flag: false, ..VERIFIED };
    assert_eq!(rules::goal(&VERIFIED, None), Some(1));
    assert_eq!(rules::goal(&VERIFIED, Some(9)), Some(1));
    assert_eq!(rules::goal(&number, None), None);
    assert_eq!(rules::goal(&number, Some(9)), Some(9));
}
