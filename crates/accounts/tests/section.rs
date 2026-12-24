use accounts::AccountsSection;
use accounts::links::AccountLink;
use accounts::provider::Provider;
use contracts::profile::Field;
use contracts::{ProfileSection, SectionCx};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const STEAM_ID: &str = "76561197960287930";

const fn cx(pool: &PgPool, user: u64) -> SectionCx<'_> {
    SectionCx {
        pool,
        slot: Slot::Zayden,
        guild: GuildId::new(7),
        user: UserId::new(user),
        stats: &[],
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_linked_platform_shows_without_its_id(pool: PgPool) {
    AccountLink::upsert_transfer(&pool, 1, Provider::Steam, STEAM_ID).await.unwrap();

    let section = AccountsSection.section(&cx(&pool, 1)).await.unwrap().unwrap();

    assert_eq!(section.fields, [Field {
        label: "Steam",
        value: "Linked".to_owned()
    }]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn there_is_no_section_without_links(pool: PgPool) {
    assert_eq!(AccountsSection.section(&cx(&pool, 1)).await.unwrap(), None);
}

#[test]
fn accounts_are_hidden_by_default() {
    assert!(!AccountsSection.info().feature.default);
}
