mod common;
#[path = "common/wallet.rs"]
mod wallet;

use std::sync::Arc;

use async_trait::async_trait;
use common::{app, caps};
use contracts::profile::Field;
use contracts::{
    ContractError,
    PrivacyFeature,
    PrivacyGroup,
    ProfileSection,
    Section,
    SectionCx,
    SectionInfo,
};
use gambling::section::{may_see_level, may_see_wallet};
use gambling::{GamblingModule, GamblingSection};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use wallet::{USER, raw, wallet};
use zayden_app::applications::Slot;
use zayden_app::privacy;
use zayden_core::Module;

const GUILD: GuildId = GuildId::new(1_001);
const FRIEND: UserId = UserId::new(2_002);

async fn section(
    pool: &PgPool,
    slot: Slot,
) -> Result<Option<Section>, ContractError> {
    let cx = SectionCx { pool, slot, guild: GUILD, user: USER, stats: &[] };
    GamblingSection.section(&cx).await
}

fn with(fields: &[(&'static str, &str)]) -> Section {
    let fields = fields
        .iter()
        .map(|&(label, value)| Field { label, value: value.to_owned() })
        .collect();
    Section { fields, ..Section::default() }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_section_shows_the_wallet(pool: PgPool) {
    assert_eq!(section(&pool, Slot::Zayden).await.unwrap(), None, "no wallet");

    wallet(&pool, USER, 12_345).await.unwrap();
    assert_eq!(
        section(&pool, Slot::Zayden).await.unwrap(),
        Some(with(&[("Coins", "12,345"), ("Gems", "0")]))
    );
    assert_eq!(
        section(&pool, Slot::Maria).await.unwrap(),
        None,
        "the other bot's wallet"
    );

    sqlx::query!(
        "INSERT INTO gambling_mine (slot, user_id, prestige) VALUES ('zayden', $1, 2)",
        raw(USER)
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!("UPDATE gambling SET coins = $1", i64::MAX)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        section(&pool, Slot::Zayden).await.unwrap(),
        Some(with(&[
            ("Coins", "9223372036854775807"),
            ("Gems", "0"),
            ("Prestige", "2")
        ])),
        "too long with commas"
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_private_wallet_is_shown_to_its_owner_only(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    assert!(may_see_wallet(&pool, FRIEND, USER).await.unwrap());

    let mut conn = pool.acquire().await.unwrap();
    privacy::set(&mut conn, raw(USER), &[("profile.gambling", false)])
        .await
        .unwrap();

    assert!(!may_see_wallet(&pool, FRIEND, USER).await.unwrap());
    assert!(may_see_wallet(&pool, USER, USER).await.unwrap());
}

static LEVELS: SectionInfo = SectionInfo {
    feature: PrivacyFeature {
        key: "profile.levels",
        label: "Level",
        description: "",
        group: PrivacyGroup::Profile,
        default: true,
    },
    order: 10,
};

struct Levels;

#[async_trait]
impl ProfileSection for Levels {
    fn info(&self) -> &'static SectionInfo {
        &LEVELS
    }

    async fn section(
        &self,
        _cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        Ok(None)
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_wallet_leaves_out_a_private_level(pool: PgPool) {
    let app = app(&pool);
    let none = caps(&app, |_| {});
    let levels = caps(&app, |builder| {
        builder.offer::<dyn ProfileSection>("levels", Arc::new(Levels));
    });
    assert!(may_see_level(&pool, &levels, FRIEND, USER).await.unwrap());
    assert!(!may_see_level(&pool, &none, FRIEND, USER).await.unwrap());

    let mut conn = pool.acquire().await.unwrap();
    privacy::set(&mut conn, raw(USER), &[("profile.levels", false)]).await.unwrap();

    assert!(!may_see_level(&pool, &levels, FRIEND, USER).await.unwrap());
    assert!(may_see_level(&pool, &levels, USER, USER).await.unwrap());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_module_offers_the_section(pool: PgPool) {
    let caps = caps(&app(&pool), |builder| GamblingModule.provide(builder));
    let sections = caps.offered::<dyn ProfileSection>();

    let [(module, section)] = sections.as_slice() else {
        panic!("one section is expected");
    };
    assert_eq!(*module, "gambling");
    assert_eq!(section.info().feature.key, "profile.gambling");
}
