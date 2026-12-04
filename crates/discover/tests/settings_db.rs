use discover::settings::{self, DiscoverSettings};
use jiff::civil::date;
use sqlx::PgPool;

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn get_defaults_without_a_row(pool: PgPool) {
    assert_eq!(settings::get(&pool, 1).await.unwrap(), DiscoverSettings::empty(1));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_chess_creates_the_guild_and_stores_the_hour(pool: PgPool) {
    settings::set_chess(&pool, 1, 10, Some(5)).await.unwrap();
    let row = settings::get(&pool, 1).await.unwrap();
    assert_eq!((row.chess_channel_id, row.chess_hour_utc), (Some(10), 5));
    let guilds = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM guilds WHERE id = $1"#,
        1_i64
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(guilds, 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_chess_without_an_hour_keeps_or_defaults(pool: PgPool) {
    settings::set_chess(&pool, 1, 10, None).await.unwrap();
    assert_eq!(settings::get(&pool, 1).await.unwrap().chess_hour_utc, 12);
    settings::set_chess(&pool, 1, 10, Some(7)).await.unwrap();
    settings::set_chess(&pool, 1, 11, None).await.unwrap();
    let row = settings::get(&pool, 1).await.unwrap();
    assert_eq!((row.chess_channel_id, row.chess_hour_utc), (Some(11), 7));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn clear_chess_keeps_hour_and_last_posted(pool: PgPool) {
    settings::set_chess(&pool, 1, 10, Some(5)).await.unwrap();
    settings::claim_chess(&pool, 1, date(2026, 12, 4)).await.unwrap();
    settings::clear_chess(&pool, 1).await.unwrap();
    let row = settings::get(&pool, 1).await.unwrap();
    assert_eq!(row.chess_channel_id, None);
    assert_eq!(row.chess_hour_utc, 5);
    assert_eq!(row.chess_last_posted, Some(date(2026, 12, 4)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn list_chess_only_returns_rows_with_a_channel(pool: PgPool) {
    settings::set_chess(&pool, 1, 10, None).await.unwrap();
    settings::set_freegames(&pool, 2, 20).await.unwrap();
    settings::set_chess(&pool, 3, 30, None).await.unwrap();
    settings::clear_chess(&pool, 3).await.unwrap();
    let ids: Vec<i64> = settings::list_chess(&pool)
        .await
        .unwrap()
        .iter()
        .map(|r| r.guild_id)
        .collect();
    assert_eq!(ids, [1]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn claim_chess_once_per_day(pool: PgPool) {
    let today = date(2026, 12, 4);
    assert!(!settings::claim_chess(&pool, 1, today).await.unwrap());
    settings::set_chess(&pool, 1, 10, None).await.unwrap();
    assert!(settings::claim_chess(&pool, 1, today).await.unwrap());
    assert!(!settings::claim_chess(&pool, 1, today).await.unwrap());
    assert!(settings::claim_chess(&pool, 1, date(2026, 12, 5)).await.unwrap());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn release_chess_only_while_still_today(pool: PgPool) {
    let today = date(2026, 12, 4);
    settings::set_chess(&pool, 1, 10, None).await.unwrap();
    assert!(settings::claim_chess(&pool, 1, today).await.unwrap());
    settings::release_chess(&pool, 1, today, None).await.unwrap();
    assert_eq!(settings::get(&pool, 1).await.unwrap().chess_last_posted, None);

    assert!(settings::claim_chess(&pool, 1, date(2026, 12, 5)).await.unwrap());
    settings::release_chess(&pool, 1, today, None).await.unwrap();
    assert_eq!(
        settings::get(&pool, 1).await.unwrap().chess_last_posted,
        Some(date(2026, 12, 5))
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_freegames_keeps_seen_ids(pool: PgPool) {
    settings::set_freegames(&pool, 1, 10).await.unwrap();
    assert!(settings::claim_freegames(&pool, 1, &[], &[5, 6]).await.unwrap());
    settings::set_freegames(&pool, 1, 20).await.unwrap();
    let row = settings::get(&pool, 1).await.unwrap();
    assert_eq!(row.freegames_channel_id, Some(20));
    assert_eq!(row.freegames_seen_ids, [5, 6]);
    settings::clear_freegames(&pool, 1).await.unwrap();
    let row = settings::get(&pool, 1).await.unwrap();
    assert_eq!(row.freegames_channel_id, None);
    assert_eq!(row.freegames_seen_ids, [5, 6]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn claim_freegames_needs_the_expected_array(pool: PgPool) {
    settings::set_freegames(&pool, 1, 10).await.unwrap();
    assert!(settings::claim_freegames(&pool, 1, &[], &[1]).await.unwrap());
    assert!(!settings::claim_freegames(&pool, 1, &[], &[2]).await.unwrap());
    assert!(settings::claim_freegames(&pool, 1, &[1], &[2]).await.unwrap());
    assert_eq!(settings::get(&pool, 1).await.unwrap().freegames_seen_ids, [2]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn release_freegames_only_while_claimed(pool: PgPool) {
    settings::set_freegames(&pool, 1, 10).await.unwrap();
    assert!(settings::claim_freegames(&pool, 1, &[], &[1]).await.unwrap());
    settings::release_freegames(&pool, 1, &[9], &[]).await.unwrap();
    assert_eq!(settings::get(&pool, 1).await.unwrap().freegames_seen_ids, [1]);
    settings::release_freegames(&pool, 1, &[1], &[]).await.unwrap();
    assert_eq!(
        settings::get(&pool, 1).await.unwrap().freegames_seen_ids,
        Vec::<i64>::new()
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn oversized_claim_is_rejected(pool: PgPool) {
    settings::set_freegames(&pool, 1, 10).await.unwrap();
    let ids: Vec<i64> = (1..=501).collect();
    assert!(settings::claim_freegames(&pool, 1, &[], &ids).await.is_err());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn list_freegames_only_returns_rows_with_a_channel(pool: PgPool) {
    settings::set_freegames(&pool, 1, 10).await.unwrap();
    settings::set_chess(&pool, 2, 20, None).await.unwrap();
    let ids: Vec<i64> = settings::list_freegames(&pool)
        .await
        .unwrap()
        .iter()
        .map(|r| r.guild_id)
        .collect();
    assert_eq!(ids, [1]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn deleting_the_guild_cascades(pool: PgPool) {
    settings::set_chess(&pool, 1, 10, None).await.unwrap();
    sqlx::query!("DELETE FROM guilds WHERE id = $1", 1_i64)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(settings::get(&pool, 1).await.unwrap(), DiscoverSettings::empty(1));
    assert_eq!(settings::list_chess(&pool).await.unwrap(), Vec::new());
}

#[test]
fn hour_validation() {
    assert_eq!(settings::validate_hour(0).unwrap(), 0);
    assert_eq!(settings::validate_hour(23).unwrap(), 23);
    assert!(settings::validate_hour(24).is_err());
    assert!(settings::validate_hour(-1).is_err());
}
