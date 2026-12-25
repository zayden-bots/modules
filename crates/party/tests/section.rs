use std::sync::atomic::{AtomicU64, Ordering};

use contracts::profile::Field;
use contracts::{ContractError, ProfileSection, Section, SectionCx, StatDef};
use party::TriviaSection;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::stats::{self, Bump};

/// Each call counts.
fn next_key() -> String {
    static KEYS: AtomicU64 = AtomicU64::new(0);
    format!("answer:{}", KEYS.fetch_add(1, Ordering::Relaxed))
}

async fn earn(
    pool: &PgPool,
    guild: i64,
    user: i64,
    amount: i64,
) -> sqlx::Result<()> {
    let bump = Bump { user, stat: StatDef::counter("party.trivia"), amount };
    let mut conn = pool.acquire().await?;
    stats::bump(&mut conn, Slot::Zayden, Some(guild), &next_key(), &[bump]).await?;
    Ok(())
}

async fn section(
    pool: &PgPool,
    slot: Slot,
    user: u64,
) -> Result<Option<Section>, ContractError> {
    let cx = SectionCx {
        pool,
        slot,
        guild: GuildId::new(1),
        user: UserId::new(user),
        stats: &[],
    };
    TriviaSection.section(&cx).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_section_shows_this_servers_answers_and_rank(pool: PgPool) {
    earn(&pool, 1, 10, 1500).await.unwrap();
    earn(&pool, 1, 11, 2).await.unwrap();
    earn(&pool, 2, 11, 9000).await.unwrap();

    let first = section(&pool, Slot::Zayden, 10).await.unwrap().unwrap();
    let second = section(&pool, Slot::Zayden, 11).await.unwrap().unwrap();

    assert_eq!(first.fields, [
        Field { label: "Correct answers", value: "1,500".to_owned() },
        Field { label: "Rank", value: "#1".to_owned() },
    ]);
    assert_eq!(second.fields, [
        Field { label: "Correct answers", value: "2".to_owned() },
        Field { label: "Rank", value: "#2".to_owned() },
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn someone_without_an_answer_has_no_section(pool: PgPool) {
    earn(&pool, 1, 10, 1).await.unwrap();

    assert_eq!(section(&pool, Slot::Zayden, 12).await.unwrap(), None);
    assert_eq!(section(&pool, Slot::Maria, 10).await.unwrap(), None);
}

#[test]
fn the_section_is_shown_by_default() {
    let info = TriviaSection.info();
    assert_eq!(info.feature.key, "profile.trivia");
    assert_eq!(info.order, 50);
    assert!(info.feature.default);
    assert!(info.feature.description.len() < 100);
}
