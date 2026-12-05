use counting::CountingError;
use counting::engine::{FailReason, SaveSource};
use counting::leaderboard::{self, Board, Period, Row, Scope};
use counting::saves::{self, GuildSaves};
use counting::settings::{self, Added};
use counting::store::{self, Applied, FailRole, LastCount, Verdict};
use sqlx::PgPool;

type TestResult = Result<(), Box<dyn std::error::Error>>;

async fn setup(
    pool: &PgPool,
    guild: i64,
    channel: i64,
) -> Result<(), CountingError> {
    settings::add_channel(pool, guild, channel, true).await?;
    Ok(())
}

async fn count(
    pool: &PgPool,
    channel: i64,
    user: i64,
    message: i64,
    value: i64,
) -> Result<Applied, CountingError> {
    store::apply(pool, channel, user, message, value)
        .await?
        .ok_or(CountingError::NoCountingChannels)
}

async fn give_user_quarters(
    pool: &PgPool,
    user: i64,
    quarters: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO counting_user_saves (user_id, quarters) VALUES ($1, $2)
        ON CONFLICT (user_id) DO UPDATE SET quarters = EXCLUDED.quarters",
        user,
        quarters
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn give_guild_quarters(
    pool: &PgPool,
    guild: i64,
    cap: i16,
    quarters: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO counting_guild_saves (guild_id, cap, quarters) VALUES ($1, $2, $3)
        ON CONFLICT (guild_id) DO UPDATE SET cap = EXCLUDED.cap, quarters = EXCLUDED.quarters",
        guild,
        cap,
        quarters
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn correct_of(
    pool: &PgPool,
    channel: i64,
    user: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT correct FROM counting_user_stats WHERE channel_id = $1 AND user_id = $2",
        channel,
        user
    )
    .fetch_one(pool)
    .await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn counts_in_turn(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;

    let first = count(&pool, 10, 1, 100, 1).await?;
    assert_eq!(first.verdict, Verdict::Counted {
        value: 1,
        idx: 1,
        next: 2,
        new_record: false
    });
    assert!(first.earned_quarter);
    let second = count(&pool, 10, 2, 101, 2).await?;
    assert!(second.earned_quarter);
    let third = count(&pool, 10, 1, 102, 3).await?;
    assert_eq!(third.verdict, Verdict::Counted {
        value: 3,
        idx: 3,
        next: 4,
        new_record: false
    });
    assert!(!third.earned_quarter);

    assert_eq!(correct_of(&pool, 10, 1).await?, 2);
    assert_eq!(correct_of(&pool, 10, 2).await?, 1);
    let months = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!" FROM counting_monthly WHERE channel_id = $1"#,
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(months, 2);
    let row = store::channel(&pool, 10).await?.ok_or("missing channel")?;
    assert_eq!(row.state.idx, 3);
    assert_eq!(row.state.recent, vec![1, 2, 1]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn record_reports_only_on_the_first_count_past_the_best(
    pool: PgPool,
) -> TestResult {
    setup(&pool, 1, 10).await?;
    for value in 1..=4 {
        count(&pool, 10, 1 + value % 2, 100 + value, value).await?;
    }
    let failed = count(&pool, 10, 1, 110, 5).await?;
    assert!(matches!(failed.verdict, Verdict::Failed { best: 4, .. }));

    for value in 1..=6 {
        let applied = count(&pool, 10, 1 + value % 2, 120 + value, value).await?;
        let Verdict::Counted { new_record, .. } = applied.verdict else {
            return Err("expected counted".into());
        };
        assert_eq!(new_record, value == 5, "{value}");
    }
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn double_count_fails_the_run(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 1, 100, 1).await?;

    let failed = count(&pool, 10, 1, 101, 2).await?;
    assert_eq!(failed.verdict, Verdict::Failed {
        reason: FailReason::DoubleCount,
        reached: 1,
        best: 1,
        restart: 1,
        fail_role: None,
    });

    let run = sqlx::query!(
        "SELECT reached, ruined_by, reason FROM counting_runs WHERE channel_id = $1",
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(run.reached, 1);
    assert_eq!(run.ruined_by, Some(1));
    assert_eq!(run.reason, "double_count");

    let row = store::channel(&pool, 10).await?.ok_or("missing channel")?;
    assert_eq!(row.state.idx, 0);
    assert_eq!(row.state.fails, 1);
    assert_eq!(row.state.best, 1);
    assert!(row.last_message_id.is_none());
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn saves_absorb_mistakes(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 1, 100, 1).await?;
    count(&pool, 10, 2, 101, 2).await?;
    give_user_quarters(&pool, 1, 4).await?;
    give_guild_quarters(&pool, 1, 2, 4).await?;

    let personal = count(&pool, 10, 1, 102, 99).await?;
    assert_eq!(personal.verdict, Verdict::Saved {
        source: SaveSource::Personal,
        reason: FailReason::WrongNumber { expected: 3 },
        quarters_left: 0,
        next: 3,
    });
    let row = store::channel(&pool, 10).await?.ok_or("missing channel")?;
    assert_eq!(row.state.idx, 2);

    let guild = count(&pool, 10, 1, 103, 99).await?;
    assert!(matches!(guild.verdict, Verdict::Saved {
        source: SaveSource::Guild,
        quarters_left: 0,
        ..
    }));

    give_guild_quarters(&pool, 1, 2, 4).await?;
    let failed = count(&pool, 10, 1, 104, 99).await?;
    assert!(matches!(failed.verdict, Verdict::Failed {
        reason: FailReason::WrongNumber { expected: 3 },
        reached: 2,
        ..
    }));

    let used = sqlx::query_scalar!(
        "SELECT saves_used FROM counting_user_stats WHERE channel_id = $1 AND user_id = $2",
        10_i64,
        1_i64
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(used, 2);

    count(&pool, 10, 1, 105, 1).await?;
    count(&pool, 10, 2, 106, 2).await?;
    let again = count(&pool, 10, 1, 107, 99).await?;
    assert!(matches!(again.verdict, Verdict::Saved {
        source: SaveSource::Guild,
        ..
    }));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn guild_saves_need_a_correct_count(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 2, 100, 1).await?;
    give_guild_quarters(&pool, 1, 2, 4).await?;

    let failed = count(&pool, 10, 3, 101, 99).await?;
    assert!(matches!(failed.verdict, Verdict::Failed { .. }));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn guild_saves_skip_double_counts(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 1, 100, 1).await?;
    give_guild_quarters(&pool, 1, 2, 4).await?;

    let failed = count(&pool, 10, 1, 101, 2).await?;
    assert!(matches!(failed.verdict, Verdict::Failed {
        reason: FailReason::DoubleCount,
        ..
    }));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn daily_earn_stops_at_the_cap(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    give_user_quarters(&pool, 1, 12).await?;

    let applied = count(&pool, 10, 1, 100, 1).await?;
    assert!(!applied.earned_quarter);
    assert_eq!(saves::user(&pool, 1).await?, 12);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn deleted_channels_free_their_slot(pool: PgPool) -> TestResult {
    assert_eq!(settings::add_channel(&pool, 1, 10, false).await?, Added::New);
    assert!(settings::disable_deleted(&pool, 10).await?);
    assert!(store::apply(&pool, 10, 1, 100, 1).await?.is_none());
    assert_eq!(settings::add_channel(&pool, 1, 11, false).await?, Added::New);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn wrong_start_writes_nothing(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;

    let applied = count(&pool, 10, 1, 100, 5).await?;
    assert_eq!(applied.verdict, Verdict::WrongStart { expected: 1 });
    assert!(!applied.earned_quarter);

    let stats = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!" FROM counting_user_stats WHERE channel_id = $1"#,
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(stats, 0);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn disabled_channel_is_not_applied(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    assert!(settings::remove_channel(&pool, 1, 10).await?);

    assert!(store::apply(&pool, 10, 1, 100, 1).await?.is_none());
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn free_guilds_get_one_channel(pool: PgPool) -> TestResult {
    assert_eq!(settings::add_channel(&pool, 1, 10, false).await?, Added::New);
    assert!(matches!(
        settings::add_channel(&pool, 1, 11, false).await,
        Err(CountingError::ChannelLimitFree)
    ));
    assert_eq!(settings::add_channel(&pool, 1, 10, false).await?, Added::AlreadyOn);
    assert!(settings::remove_channel(&pool, 1, 10).await?);
    assert_eq!(settings::add_channel(&pool, 1, 10, false).await?, Added::Reenabled);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pro_guilds_cap_at_five(pool: PgPool) -> TestResult {
    for channel in 10..15 {
        settings::add_channel(&pool, 1, channel, true).await?;
    }
    assert!(matches!(
        settings::add_channel(&pool, 1, 15, true).await,
        Err(CountingError::ChannelLimit)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn donating_moves_a_whole_save(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    assert!(matches!(
        saves::donate(&pool, 1, 7).await,
        Err(CountingError::NotEnoughSaves)
    ));

    give_user_quarters(&pool, 7, 4).await?;
    give_guild_quarters(&pool, 1, 1, 4).await?;
    assert!(matches!(
        saves::donate(&pool, 1, 7).await,
        Err(CountingError::GuildSavesFull)
    ));

    give_guild_quarters(&pool, 1, 2, 0).await?;
    let donated = saves::donate(&pool, 1, 7).await?;
    assert_eq!(donated.user_quarters, 0);
    assert_eq!(donated.guild, GuildSaves { quarters: 4, cap: 2 });
    assert_eq!(saves::user(&pool, 7).await?, 0);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn lowering_the_cap_clamps_quarters(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    give_guild_quarters(&pool, 1, 2, 8).await?;

    let lowered = saves::set_cap(&pool, 1, 1).await?;
    assert_eq!(lowered, GuildSaves { quarters: 4, cap: 1 });
    assert!(matches!(
        saves::set_cap(&pool, 1, 6).await,
        Err(CountingError::InvalidCap)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn last_count_tracks_the_latest_message(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    assert!(store::last_count(&pool, 10).await?.is_none());

    count(&pool, 10, 1, 100, 1).await?;
    count(&pool, 10, 2, 101, 2).await?;

    assert_eq!(
        store::last_count(&pool, 10).await?,
        Some(LastCount { message_id: 101, user_id: 2, value: 2, next: 3 })
    );
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn users_board_orders_and_pages(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    for user in 1..=11 {
        count(&pool, 10, user, 100 + user, user).await?;
    }
    count(&pool, 10, 3, 200, 12).await?;

    let scope = Scope { guild_id: 1, channel_id: None };
    let first =
        leaderboard::page(&pool, Board::Users, scope, Period::All, 1).await?;
    assert_eq!(first.rows.len(), 10);
    assert!(first.has_next);
    assert_eq!(first.rows.first(), Some(&Row { id: 3, value: 2, live: false }));

    let second =
        leaderboard::page(&pool, Board::Users, scope, Period::All, 2).await?;
    assert_eq!(second.rows.len(), 1);
    assert!(!second.has_next);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn high_board_includes_live_run(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 1, 100, 1).await?;
    count(&pool, 10, 2, 101, 2).await?;
    count(&pool, 10, 2, 102, 3).await?;
    count(&pool, 10, 1, 103, 1).await?;

    let scope = Scope { guild_id: 1, channel_id: Some(10) };
    let page = leaderboard::page(&pool, Board::High, scope, Period::All, 1).await?;
    assert_eq!(page.rows, vec![Row { id: 10, value: 2, live: false }, Row {
        id: 10,
        value: 1,
        live: true
    }]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn failure_reports_the_fail_role(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    settings::set_fail_role(&pool, 1, 10, Some(555), 5).await?;
    count(&pool, 10, 1, 100, 1).await?;

    let failed = count(&pool, 10, 1, 101, 2).await?;
    assert!(matches!(failed.verdict, Verdict::Failed {
        fail_role: Some(FailRole { role_id: 555, secs: 300 }),
        ..
    }));
    Ok(())
}
