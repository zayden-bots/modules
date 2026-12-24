mod common;
#[path = "common/seed.rs"]
mod seed;

use std::sync::Arc;

use common::app;
use contracts::levels::global_level;
use contracts::profile::{Field, Progress};
use contracts::{ContractError, LevelReader, ProfileSection, Section, SectionCx};
use levels::{LevelsModule, LevelsReader, LevelsSection, may_see_level};
use seed::{seed_carryover, seed_guild_row};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::privacy;
use zayden_core::{Capabilities, CapabilityBuilder, Module};

const GUILD: GuildId = GuildId::new(1_001);
const OTHER_GUILD: GuildId = GuildId::new(1_002);
const USER: UserId = UserId::new(2_001);
const LEADER: UserId = UserId::new(2_002);

async fn section(
    pool: &PgPool,
    guild: GuildId,
    user: UserId,
) -> Result<Option<Section>, ContractError> {
    let cx = SectionCx { pool, slot: Slot::Zayden, guild, user, stats: &[] };
    LevelsSection.section(&cx).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_section_shows_level_xp_and_rank(pool: PgPool) {
    let zayden = Slot::Zayden;
    seed_guild_row(&pool, zayden, GUILD, LEADER, 0, 20, 90_000).await.unwrap();
    seed_guild_row(&pool, zayden, GUILD, USER, 37, 14, 12_345).await.unwrap();
    seed_guild_row(&pool, zayden, OTHER_GUILD, USER, 0, 0, 0).await.unwrap();

    let shown = section(&pool, GUILD, USER).await.unwrap().unwrap();
    assert_eq!(shown, Section {
        fields: vec![Field { label: "Rank", value: "#2".to_owned() }, Field {
            label: "XP",
            value: "12,345".to_owned()
        },],
        progress: Some(Progress {
            label: "Level 14".to_owned(),
            done: 37,
            of: 1_388,
        }),
        badges: Vec::new(),
    });

    assert_eq!(section(&pool, OTHER_GUILD, USER).await.unwrap(), None, "no XP yet");
    assert_eq!(section(&pool, OTHER_GUILD, LEADER).await.unwrap(), None, "no row");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_private_level_is_shown_to_its_owner_only(pool: PgPool) {
    assert!(may_see_level(&pool, LEADER, USER).await.unwrap());

    let key = LevelsSection.info().feature.key;
    assert_eq!(key, "profile.levels");
    let mut conn = pool.acquire().await.unwrap();
    let user = USER.get().cast_signed();
    privacy::set(&mut conn, user, &[(key, false)]).await.unwrap();

    assert!(!may_see_level(&pool, LEADER, USER).await.unwrap());
    assert!(may_see_level(&pool, USER, USER).await.unwrap());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn other_modules_can_read_levels(pool: PgPool) {
    let zayden = Slot::Zayden;
    seed_guild_row(&pool, zayden, GUILD, USER, 0, 1, 100).await.unwrap();
    seed_carryover(&pool, zayden, USER, 153).await.unwrap();

    let app = app(&pool);
    app.modules
        .set(GUILD.get().cast_signed(), zayden, "levels", false)
        .await
        .unwrap();
    let mut builder = CapabilityBuilder::new();
    LevelsModule::new().provide(&mut builder);
    let caps = builder.build(Arc::clone(&app));
    let none = Capabilities::empty(app);

    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(global_level(&mut conn, &caps, zayden, USER).await.unwrap(), 2);
    assert_eq!(global_level(&mut conn, &caps, zayden, LEADER).await.unwrap(), 0);
    assert_eq!(global_level(&mut conn, &caps, Slot::Maria, USER).await.unwrap(), 0);
    assert_eq!(global_level(&mut conn, &none, zayden, USER).await.unwrap(), 0);

    for (guild, level) in [(GUILD, 1), (OTHER_GUILD, 0)] {
        let found =
            LevelsReader.guild_level(&mut conn, zayden, guild, USER).await.unwrap();
        assert_eq!(found, level);
    }
}
