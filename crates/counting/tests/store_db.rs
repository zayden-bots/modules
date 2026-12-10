use counting::CountingError;
use counting::engine::{self, FailReason, SaveSource};
use counting::leaderboard::{self, Board, Period, Row, Scope};
use counting::saves::{self, GuildSaves};
use counting::sequence::Sequence;
use counting::settings::{self, Added, RulesPatch};
use counting::store::{self, Applied, FailRole, LastCount, Submission, Verdict};
use counting::system::NumberSystem;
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
    let system = store::channel(pool, channel)
        .await?
        .map_or_else(NumberSystem::default, |row| row.system);
    let sub = Submission {
        user_id: user,
        message_id: message,
        value,
        lenient: false,
        system,
    };
    store::apply(pool, channel, sub).await?.ok_or(CountingError::NoCountingChannels)
}

const fn decimal(user: i64, message: i64, value: i64) -> Submission {
    Submission {
        user_id: user,
        message_id: message,
        value,
        lenient: false,
        system: NumberSystem::Decimal,
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn render_math_defaults_off_and_round_trips(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let loaded = settings::load(&pool, 10).await?;
    assert_eq!(loaded.map(|c| c.render_math), Some(false));

    let on = RulesPatch { render_math: Some(true), ..RulesPatch::default() };
    assert!(settings::update_rules(&pool, 1, 10, on).await?.render_math);
    let loaded = settings::load(&pool, 10).await?;
    assert_eq!(loaded.map(|c| c.render_math), Some(true));

    let off = RulesPatch { render_math: Some(false), ..RulesPatch::default() };
    assert!(!settings::update_rules(&pool, 1, 10, off).await?.render_math);
    Ok(())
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
        last_value: 1,
        best: 1,
        restart: 1,
        checkpoint: false,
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
    assert!(store::apply(&pool, 10, decimal(1, 100, 1)).await?.is_none());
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

    assert!(store::apply(&pool, 10, decimal(1, 100, 1)).await?.is_none());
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
        Some(LastCount {
            message_id: 101,
            user_id: 2,
            value: 2,
            next: 3,
            system: NumberSystem::Decimal
        })
    );

    store::set_mode(&pool, 1, 10, Some(NumberSystem::Hex), None).await?;
    count(&pool, 10, 1, 102, 1).await?;
    let last = store::last_count(&pool, 10).await?.ok_or("missing last count")?;
    assert_eq!(last.system, NumberSystem::Hex);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_mode_records_an_admin_reset(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    for value in 1..=3 {
        count(&pool, 10, 1 + value % 2, 100 + value, value).await?;
    }

    let row = store::set_mode(&pool, 1, 10, Some(NumberSystem::Hex), None).await?;
    assert_eq!(row.system, NumberSystem::Hex);
    assert_eq!(row.state.idx, 0);
    assert_eq!(engine::expected(&row.state, row.rules), row.rules.sequence.nth(1));

    let run = sqlx::query!(
        "SELECT reached, ruined_by, reason FROM counting_runs WHERE channel_id = $1",
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(run.reached, 3);
    assert_eq!(run.ruined_by, None);
    assert_eq!(run.reason, "admin_reset");
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_mode_validates(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    assert!(matches!(
        store::set_mode(
            &pool,
            1,
            10,
            Some(NumberSystem::Roman),
            Some(Sequence::Step { start: 0, step: 1 })
        )
        .await,
        Err(CountingError::Unrepresentable)
    ));
    assert!(matches!(
        store::set_mode(
            &pool,
            1,
            10,
            None,
            Some(Sequence::Step { start: 1, step: 0 })
        )
        .await,
        Err(CountingError::InvalidStep)
    ));
    assert!(matches!(
        store::set_mode(&pool, 2, 10, None, Some(Sequence::Primes)).await,
        Err(CountingError::NotCountingChannel)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn primes_channel_counts_primes(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    store::set_mode(&pool, 1, 10, None, Some(Sequence::Primes)).await?;
    for (i, value) in [2, 3, 5].into_iter().enumerate() {
        let user = 1 + i64::try_from(i)? % 2;
        let applied = count(&pool, 10, user, 100 + value, value).await?;
        assert!(matches!(applied.verdict, Verdict::Counted { .. }));
    }
    let failed = count(&pool, 10, 2, 200, 6).await?;
    assert!(matches!(failed.verdict, Verdict::Failed {
        reason: FailReason::WrongNumber { expected: 7 },
        ..
    }));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_count_moves_the_run(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let row = store::set_count(&pool, 1, 10, Some(10)).await?;
    assert_eq!(row.state.idx, 10);
    assert_eq!(engine::expected(&row.state, row.rules), Some(11));

    store::set_mode(&pool, 1, 10, None, Some(Sequence::Step { start: 1, step: 2 }))
        .await?;
    assert!(matches!(
        store::set_count(&pool, 1, 10, Some(4)).await,
        Err(CountingError::NotInSequence)
    ));
    let row = store::set_count(&pool, 1, 10, Some(7)).await?;
    assert_eq!(row.state.idx, 4);

    let row = store::set_count(&pool, 1, 10, None).await?;
    assert_eq!(row.state.idx, 0);

    store::set_mode(&pool, 1, 10, None, Some(Sequence::Primes)).await?;
    assert!(matches!(
        store::set_count(&pool, 1, 10, Some(20_000_000)).await,
        Err(CountingError::CountTooLarge)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn checkpoints_restore_after_a_fail(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let patch = RulesPatch {
        consecutive: Some(0),
        checkpoint_every: Some(2),
        ..RulesPatch::default()
    };
    let config = settings::update_rules(&pool, 1, 10, patch).await?;
    assert_eq!(config.checkpoint_every, 2);
    for value in 1..=5 {
        count(&pool, 10, 1, 100 + value, value).await?;
    }

    let failed = count(&pool, 10, 1, 200, 99).await?;
    assert!(matches!(failed.verdict, Verdict::Failed {
        checkpoint: true,
        restart: 5,
        ..
    }));
    for value in 5..=9 {
        let applied = count(&pool, 10, 1, 300 + value, value).await?;
        assert!(matches!(applied.verdict, Verdict::Counted { .. }), "{value}");
    }

    let off = RulesPatch { checkpoint_every: Some(0), ..RulesPatch::default() };
    assert_eq!(settings::update_rules(&pool, 1, 10, off).await?.checkpoint_every, 0);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn cooldown_blocks_quick_recounts(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let patch = RulesPatch {
        consecutive: Some(0),
        cooldown_secs: Some(3600),
        ..RulesPatch::default()
    };
    settings::update_rules(&pool, 1, 10, patch).await?;
    let first = count(&pool, 10, 1, 100, 1).await?;
    assert!(matches!(first.verdict, Verdict::Counted { .. }));
    let second = count(&pool, 10, 1, 101, 2).await?;
    assert!(matches!(second.verdict, Verdict::Cooldown { .. }));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn bypass_roles(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let config = settings::add_bypass_role(&pool, 1, 10, 500).await?;
    assert_eq!(config.bypass_role_ids, vec![500]);
    let again = settings::add_bypass_role(&pool, 1, 10, 500).await?;
    assert_eq!(again.bypass_role_ids, vec![500]);
    let removed = settings::remove_bypass_role(&pool, 1, 10, 500).await?;
    assert_eq!(removed.bypass_role_ids, Vec::<i64>::new());

    for role in 1..=25 {
        settings::add_bypass_role(&pool, 1, 10, role).await?;
    }
    assert!(matches!(
        settings::add_bypass_role(&pool, 1, 10, 26).await,
        Err(CountingError::BypassRoleLimit)
    ));
    assert!(matches!(
        settings::add_bypass_role(&pool, 2, 10, 1).await,
        Err(CountingError::NotCountingChannel)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn webhook_credentials(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let (config, inserted) =
        settings::enable_webhook(&pool, 1, 10, Some((5, "s3cr3t"))).await?;
    assert!(config.webhook);
    assert!(inserted);

    let creds = settings::webhook_creds(&pool, 10).await?.ok_or("missing creds")?;
    assert_eq!(creds.id, 5);
    assert_eq!(creds.token.expose_secret(), "s3cr3t");
    assert!(!format!("{creds:?}").contains("s3cr3t"));

    let (_, inserted) =
        settings::enable_webhook(&pool, 1, 10, Some((6, "other"))).await?;
    assert!(!inserted);
    let kept = settings::webhook_creds(&pool, 10).await?.ok_or("missing creds")?;
    assert_eq!(kept.id, 5);

    settings::drop_broken_webhook(&pool, 10, 6).await?;
    assert!(settings::webhook_creds(&pool, 10).await?.is_some());
    settings::drop_broken_webhook(&pool, 10, 5).await?;
    assert!(settings::webhook_creds(&pool, 10).await?.is_none());
    assert!(settings::stored_webhook(&pool, 1, 10).await?.is_none());
    let config = settings::load(&pool, 10).await?.ok_or("missing config")?;
    assert!(!config.webhook);

    settings::enable_webhook(&pool, 1, 10, Some((8, "a"))).await?;
    let (config, old) = settings::disable_webhook(&pool, 1, 10).await?;
    assert!(!config.webhook);
    assert_eq!(old.map(|old| old.id), Some(8));
    assert!(settings::webhook_creds(&pool, 10).await?.is_none());

    settings::enable_webhook(&pool, 1, 10, Some((9, "b"))).await?;
    let taken = settings::take_webhook(&pool, 10).await?;
    assert_eq!(taken.map(|taken| taken.id), Some(9));
    assert!(settings::take_webhook(&pool, 10).await?.is_none());
    assert!(matches!(
        settings::enable_webhook(&pool, 2, 10, None).await,
        Err(CountingError::NotCountingChannel)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn mismatched_or_lenient_submissions_write_nothing(
    pool: PgPool,
) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 1, 100, 1).await?;

    let wrong_system =
        Submission { system: NumberSystem::Hex, ..decimal(2, 101, 2) };
    let applied =
        store::apply(&pool, 10, wrong_system).await?.ok_or("missing channel")?;
    assert_eq!(applied.verdict, Verdict::Ignored);

    let guess = Submission { lenient: true, ..decimal(2, 102, 99) };
    let applied = store::apply(&pool, 10, guess).await?.ok_or("missing channel")?;
    assert_eq!(applied.verdict, Verdict::Ignored);

    let row = store::channel(&pool, 10).await?.ok_or("missing channel")?;
    assert_eq!(row.state.idx, 1);
    let stats = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!" FROM counting_user_stats WHERE channel_id = $1 AND user_id = $2"#,
        10_i64,
        2_i64
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(stats, 0);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn finishing_a_sequence_restarts_it(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    store::set_mode(&pool, 1, 10, Some(NumberSystem::Roman), None).await?;
    assert!(matches!(
        store::set_count(&pool, 1, 10, Some(3999)).await,
        Err(CountingError::Unrepresentable)
    ));
    assert!(matches!(
        store::set_mode(
            &pool,
            1,
            10,
            None,
            Some(Sequence::Step { start: 4000, step: 1 })
        )
        .await,
        Err(CountingError::Unrepresentable)
    ));
    store::set_count(&pool, 1, 10, Some(3998)).await?;

    let applied = count(&pool, 10, 1, 100, 3999).await?;
    assert!(matches!(applied.verdict, Verdict::Completed {
        value: 3999,
        reached: 3999,
        restart: 1,
        ..
    }));
    let run = sqlx::query!(
        "SELECT reached, ruined_by, reason FROM counting_runs WHERE channel_id = $1",
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(run.reason, "completed");
    assert_eq!(run.reached, 3999);
    assert_eq!(run.ruined_by, None);
    let row = store::channel(&pool, 10).await?.ok_or("missing channel")?;
    assert_eq!(row.state.idx, 0);
    assert_eq!(engine::expected(&row.state, row.rules), Some(1));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn last_message_swap(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 1, 100, 1).await?;
    assert!(store::set_last_message(&pool, 10, 100, 200).await?);
    assert!(!store::set_last_message(&pool, 10, 100, 300).await?);
    let row = store::channel(&pool, 10).await?.ok_or("missing channel")?;
    assert_eq!(row.last_message_id, Some(200));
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

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn removing_a_channel_turns_reposts_off(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    settings::enable_webhook(&pool, 1, 10, Some((5, "s3cr3t"))).await?;
    assert!(settings::remove_channel(&pool, 1, 10).await?);
    assert_eq!(settings::add_channel(&pool, 1, 10, true).await?, Added::Reenabled);
    let config = settings::load(&pool, 10).await?.ok_or("missing config")?;
    assert!(!config.webhook);
    assert!(settings::webhook_creds(&pool, 10).await?.is_none());
    Ok(())
}
