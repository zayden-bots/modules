use contracts::profile::Field;
use contracts::{ProfileSection, Section, SectionCx};
use deadlock::DeadlockSection;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const RANKS: &str = include_str!("fixtures/ranks.json");

async fn player(pool: &PgPool, badge: Option<i32>) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO account_links (discord_id, provider, external_id)
        VALUES (1, 'steam', '1')"
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO deadlock_players (account_id, discord_id, badge) VALUES (1, 1, $1)",
        badge
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Names whose cache entry ran out a day ago.
async fn names(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO deadlock_api_cache (key, kind, body, fetched_at, expires_at)
        VALUES ('ranks#latest', 'asset', $1, now() - interval '2 days',
            now() - interval '1 day')",
        RANKS
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn section(
    pool: &PgPool,
) -> Result<Option<Section>, contracts::ContractError> {
    let cx = SectionCx {
        pool,
        slot: Slot::Zayden,
        guild: GuildId::new(7),
        user: UserId::new(1),
        stats: &[],
    };
    DeadlockSection.section(&cx).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rank_is_named_from_the_stored_names(pool: PgPool) {
    player(&pool, Some(62)).await.unwrap();
    names(&pool).await.unwrap();

    let section = section(&pool).await.unwrap().unwrap();

    assert_eq!(section.fields, [Field {
        label: "Rank",
        value: "Ritualist 2".to_owned()
    }]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn there_is_no_section_without_a_stored_name(pool: PgPool) {
    player(&pool, Some(62)).await.unwrap();

    assert_eq!(section(&pool).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn there_is_no_section_without_a_rank(pool: PgPool) {
    names(&pool).await.unwrap();
    assert_eq!(section(&pool).await.unwrap(), None);

    player(&pool, None).await.unwrap();
    assert_eq!(section(&pool).await.unwrap(), None);

    for badge in [0, 129, -4] {
        sqlx::query!("UPDATE deadlock_players SET badge = $1", badge)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(section(&pool).await.unwrap(), None, "{badge}");
    }
}
