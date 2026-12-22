#[path = "common/caps.rs"]
mod caps;
mod common;

use std::sync::Arc;
use std::time::Duration;

use caps::{app, ledger};
use common::{NONE, OF, add_rule, register_apps, roles_of};
use contracts::levels::LEVEL_STAT;
use contracts::stats::record;
use contracts::{LevelUp, LevelUpListener, StatListener, StatRef};
use milestones::MilestonesModule;
use serenity::all::UserId;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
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

fn module_caps(pool: &PgPool) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    MilestonesModule::new().provide(&mut builder);
    builder.build(app(pool))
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
    record(&mut tx, &caps, slot, guild, &[points(9)]).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), NONE);

    let mut tx = pool.begin().await.unwrap();
    record(&mut tx, &caps, slot, guild, &[points(1)]).await.unwrap();
    assert_eq!(roles_of(&mut *tx, OF, USER).await.unwrap(), [110]);
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), NONE);
    tx.rollback().await.unwrap();
    assert_eq!(roles_of(&pool, OF, USER).await.unwrap(), NONE);

    let mut tx = pool.begin().await.unwrap();
    record(&mut tx, &caps, slot, guild, &[points(1)]).await.unwrap();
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
    record(&mut conn, &caps, slot, Some(guild), &[points(1)]).await.unwrap();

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
    record(&mut tx, &caps, OF.slot, Some(OF.guild), &[points(1)]).await.unwrap();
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
