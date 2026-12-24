#[expect(dead_code, reason = "each test file uses only part of the helpers")]
mod common;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use common::{BADGES, CASINO, Fake, LEVEL, MEMBER, STREAK, cx, fields};
use contracts::{ContractError, ProfileSection, Section, SectionCx, SectionInfo};
use profile::{ProfileError, View, collect};
use serenity::all::UserId;
use sqlx::PgPool;
use tokio::sync::Barrier;
use zayden_core::as_i64;

async fn choose(pool: &PgPool, choices: &[(&str, bool)]) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    zayden_app::privacy::set(&mut conn, as_i64(MEMBER.get()), choices).await
}

fn keys(sections: &[(&'static SectionInfo, Section)]) -> Vec<&'static str> {
    sections.iter().map(|(info, _)| info.feature.key).collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn hidden_sections_are_never_loaded_for_the_public_view(pool: PgPool) {
    choose(&pool, &[(LEVEL.feature.key, false)]).await.unwrap();
    let sections: Vec<Arc<dyn ProfileSection>> = vec![
        Arc::new(Fake::Panics(&LEVEL)),
        Arc::new(Fake::Panics(&STREAK)),
        Arc::new(Fake::shows(&CASINO, fields(&[("Coins", "5")]))),
    ];

    let shown = collect(&cx(&pool), &sections, View::Public).await.unwrap();

    assert_eq!(keys(&shown), ["test.casino"]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn choices_win_over_defaults_in_card_order(pool: PgPool) {
    choose(&pool, &[(STREAK.feature.key, true)]).await.unwrap();
    let sections: Vec<Arc<dyn ProfileSection>> = vec![
        Arc::new(Fake::shows(&STREAK, fields(&[("Current streak", "3 days")]))),
        Arc::new(Fake::shows(&LEVEL, fields(&[("Rank", "#1")]))),
    ];

    let shown = collect(&cx(&pool), &sections, View::Public).await.unwrap();

    assert_eq!(keys(&shown), ["test.level", "test.streak"]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unreadable_choices_give_an_error_and_load_nothing(pool: PgPool) {
    pool.close().await;
    let sections: Vec<Arc<dyn ProfileSection>> =
        vec![Arc::new(Fake::Panics(&LEVEL)), Arc::new(Fake::Panics(&CASINO))];

    let result = collect(&cx(&pool), &sections, View::Public).await;

    assert!(matches!(result, Err(ProfileError::Choices(_))), "{result:?}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn members_see_everything_in_their_own_view(pool: PgPool) {
    choose(&pool, &[(LEVEL.feature.key, false)]).await.unwrap();
    let sections: Vec<Arc<dyn ProfileSection>> = vec![
        Arc::new(Fake::shows(&STREAK, fields(&[("Current streak", "3 days")]))),
        Arc::new(Fake::shows(&LEVEL, fields(&[("Rank", "#1")]))),
    ];

    let shown = collect(&cx(&pool), &sections, View::Own).await.unwrap();

    assert_eq!(keys(&shown), ["test.level", "test.streak"]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn failing_and_empty_sections_are_left_out(pool: PgPool) {
    let sections: Vec<Arc<dyn ProfileSection>> = vec![
        Arc::new(Fake::Fails(&LEVEL)),
        Arc::new(Fake::shows(&CASINO, fields(&[("Coins", "5")]))),
        Arc::new(Fake::Nothing(&BADGES)),
        Arc::new(Fake::shows(&STREAK, Section::default())),
    ];

    for view in [View::Public, View::Own] {
        let shown = collect(&cx(&pool), &sections, view).await.unwrap();
        assert_eq!(keys(&shown), ["test.casino"], "{view:?}");
    }
}

struct Meets(&'static SectionInfo, Arc<Barrier>);

#[async_trait]
impl ProfileSection for Meets {
    fn info(&self) -> &'static SectionInfo {
        self.0
    }

    async fn section(
        &self,
        _cx: &SectionCx<'_>,
    ) -> Result<Option<Section>, ContractError> {
        self.1.wait().await;
        Ok(Some(fields(&[("Met", "yes")])))
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn sections_load_at_the_same_time(pool: PgPool) {
    let barrier = Arc::new(Barrier::new(2));
    let sections: Vec<Arc<dyn ProfileSection>> = vec![
        Arc::new(Meets(&LEVEL, Arc::clone(&barrier))),
        Arc::new(Meets(&CASINO, barrier)),
    ];

    let shown = tokio::time::timeout(
        Duration::from_secs(10),
        collect(&cx(&pool), &sections, View::Public),
    )
    .await
    .expect("one section waited for the other")
    .unwrap();

    assert_eq!(shown.len(), 2);
}

#[test]
fn the_private_view_is_only_for_the_member() {
    let other = UserId::new(43);

    assert_eq!(View::choose(MEMBER, MEMBER, true).unwrap(), View::Own);
    assert_eq!(View::choose(MEMBER, MEMBER, false).unwrap(), View::Public);
    assert_eq!(View::choose(other, MEMBER, false).unwrap(), View::Public);
    assert!(matches!(
        View::choose(other, MEMBER, true),
        Err(ProfileError::NotYours)
    ));
}
