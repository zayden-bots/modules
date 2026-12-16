use counting::automation::{Action, FREE_RULES, NotifyMode, PRO_RULES, Trigger};
use counting::engine::{self, FailReason, SaveSource};
use counting::error::RuleError;
use counting::leaderboard::{self, Board, Period, Row, Scope};
use counting::saves::{self, GuildSaves};
use counting::sequence::Sequence;
use counting::settings::{self, Added, RulesPatch, TimeoutRole, UniqueRoleKind};
use counting::store::{self, Applied, FailRole, LastCount, Submission, Verdict};
use counting::system::NumberSystem;
use counting::{CountingError, automation_store, holders};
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
        pro: false,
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
        pro: false,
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
        new_record: false,
        user_correct: 1,
    });
    assert!(first.earned_quarter);
    let second = count(&pool, 10, 2, 101, 2).await?;
    assert!(second.earned_quarter);
    let third = count(&pool, 10, 1, 102, 3).await?;
    assert_eq!(third.verdict, Verdict::Counted {
        value: 3,
        idx: 3,
        next: 4,
        new_record: false,
        user_correct: 2,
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
        ruined_by_recent: 0,
        timeout: None,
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

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn user_correct_counts_each_users_hits(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let mut seen = Vec::new();
    for value in 1..=5 {
        let user = 1 + value % 2;
        let applied = count(&pool, 10, user, 100 + value, value).await?;
        let Verdict::Counted { user_correct, .. } = applied.verdict else {
            return Err("expected counted".into());
        };
        seen.push(user_correct);
    }
    assert_eq!(seen, vec![1, 1, 2, 2, 3]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn timeout_role_fires_on_the_third_ruin(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let role = TimeoutRole { role_id: 777, fails: 3, window_secs: 3600, secs: 600 };
    let config = settings::set_timeout_role(&pool, 1, 10, Some(role)).await?;
    assert_eq!(config.timeout, Some(role));

    for ruin in 1..=3_i64 {
        count(&pool, 10, 1, 1000 + ruin * 10, 1).await?;
        let failed = count(&pool, 10, 1, 1001 + ruin * 10, 2).await?;
        let Verdict::Failed { ruined_by_recent, timeout, .. } = failed.verdict
        else {
            return Err("expected failed".into());
        };
        assert_eq!(ruined_by_recent, ruin);
        assert_eq!(
            timeout,
            (ruin == 3).then_some(FailRole { role_id: 777, secs: 600 }),
            "{ruin}"
        );
    }

    let cleared = settings::set_timeout_role(&pool, 1, 10, None).await?;
    assert_eq!(cleared.timeout, None);
    count(&pool, 10, 1, 2000, 1).await?;
    let failed = count(&pool, 10, 1, 2001, 2).await?;
    assert!(matches!(failed.verdict, Verdict::Failed {
        ruined_by_recent: 0,
        timeout: None,
        ..
    }));
    let bad = TimeoutRole { fails: 0, ..role };
    assert!(matches!(
        settings::set_timeout_role(&pool, 1, 10, Some(bad)).await,
        Err(CountingError::InvalidTimeoutRole)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn refill_runs_once_per_month(pool: PgPool) -> TestResult {
    assert!(!saves::refill_if_due(&pool, 1).await?);
    setup(&pool, 1, 10).await?;
    assert!(saves::refill_if_due(&pool, 1).await?);
    assert_eq!(saves::guild(&pool, 1).await?, GuildSaves { quarters: 8, cap: 2 });
    assert!(!saves::refill_if_due(&pool, 1).await?);

    give_guild_quarters(&pool, 1, 3, 0).await?;
    assert!(!saves::refill_if_due(&pool, 1).await?);
    assert_eq!(saves::guild(&pool, 1).await?.quarters, 0);

    sqlx::query!(
        "UPDATE counting_guild_saves
        SET refilled_at = date_trunc('month', now()) - interval '1 day'
        WHERE guild_id = $1",
        1_i64
    )
    .execute(&pool)
    .await?;
    assert!(saves::refill_if_due(&pool, 1).await?);
    assert_eq!(saves::guild(&pool, 1).await?, GuildSaves { quarters: 12, cap: 3 });
    assert!(!saves::refill_if_due(&pool, 1).await?);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pro_wrong_count_refills_before_saving(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 1, 100, 1).await?;
    count(&pool, 10, 2, 101, 2).await?;
    let sub = Submission { pro: true, ..decimal(1, 102, 99) };
    let applied = store::apply(&pool, 10, sub).await?.ok_or("missing channel")?;
    assert!(matches!(applied.verdict, Verdict::Saved {
        source: SaveSource::Guild,
        quarters_left: 4,
        ..
    }));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unique_swaps_leave_one_holder(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    assert_eq!(holders::swap_unique(&pool, 10, 5, 1).await?, Vec::<i64>::new());
    assert_eq!(holders::swap_unique(&pool, 10, 5, 2).await?, vec![1]);
    assert_eq!(holders::swap_unique(&pool, 10, 5, 2).await?, Vec::<i64>::new());
    assert_eq!(holders::holders(&pool, 10, 5).await?, vec![2]);
    assert!(holders::is_holder(&pool, 10, 5, 2).await?);
    assert!(!holders::is_holder(&pool, 10, 5, 1).await?);

    holders::restore_holder(&pool, 10, 5, 1).await?;
    assert_eq!(holders::holders(&pool, 10, 5).await?, vec![1, 2]);
    holders::remove_holder(&pool, 10, 5, 2).await?;
    assert_eq!(holders::holders(&pool, 10, 5).await?, vec![1]);
    holders::replace_holders(&pool, 10, 5, &[3, 4]).await?;
    assert_eq!(holders::holders(&pool, 10, 5).await?, vec![3, 4]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn changing_a_unique_role_drops_old_holders(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let config = settings::set_unique_role(
        &pool,
        1,
        10,
        UniqueRoleKind::LastCounter,
        Some(5),
    )
    .await?;
    assert_eq!(config.last_counter_role_id, Some(5));
    holders::swap_unique(&pool, 10, 5, 1).await?;
    settings::set_unique_role(&pool, 1, 10, UniqueRoleKind::Ruiner, Some(5)).await?;
    settings::set_unique_role(&pool, 1, 10, UniqueRoleKind::LastCounter, Some(6))
        .await?;
    assert_eq!(holders::holders(&pool, 10, 5).await?, vec![1]);
    let config =
        settings::set_unique_role(&pool, 1, 10, UniqueRoleKind::Ruiner, None)
            .await?;
    assert_eq!(config.ruiner_role_id, None);
    assert_eq!(holders::holders(&pool, 10, 5).await?, Vec::<i64>::new());
    assert!(matches!(
        settings::set_unique_role(&pool, 2, 10, UniqueRoleKind::Ruiner, None).await,
        Err(CountingError::NotCountingChannel)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rules_enforce_limits_and_clean_up(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let mut ids = Vec::new();
    for n in 1..=3 {
        ids.push(
            automation_store::add_rule(
                &pool,
                1,
                10,
                Trigger::At(n),
                &Action::UniqueRole(5),
                FREE_RULES,
            )
            .await?,
        );
    }
    assert!(matches!(
        automation_store::add_rule(
            &pool,
            1,
            10,
            Trigger::Fail,
            &Action::Pin,
            FREE_RULES
        )
        .await,
        Err(CountingError::RuleLimitFree)
    ));
    automation_store::add_rule(&pool, 1, 10, Trigger::Fail, &Action::Pin, PRO_RULES)
        .await?;
    assert!(matches!(
        automation_store::add_rule(
            &pool,
            2,
            10,
            Trigger::Fail,
            &Action::Pin,
            PRO_RULES
        )
        .await,
        Err(CountingError::NotCountingChannel)
    ));
    assert!(matches!(
        automation_store::add_rule(
            &pool,
            1,
            10,
            Trigger::AtLeast(1),
            &Action::Lock,
            PRO_RULES
        )
        .await,
        Err(CountingError::InvalidRule(RuleError::TooFrequent))
    ));

    let rules = automation_store::list_rules(&pool, 1, 10).await?;
    assert_eq!(rules.len(), 4);
    assert_eq!(rules.first().map(|rule| rule.trigger), Some(Trigger::At(1)));
    assert_eq!(automation_store::list_rules(&pool, 2, 10).await?.len(), 0);

    holders::swap_unique(&pool, 10, 5, 1).await?;
    let [first, second, third] = ids.as_slice() else {
        return Err("expected three ids".into());
    };
    assert!(!automation_store::remove_rule(&pool, 2, 10, *first).await?);
    assert!(automation_store::remove_rule(&pool, 1, 10, *first).await?);
    assert!(automation_store::remove_rule(&pool, 1, 10, *second).await?);
    assert_eq!(holders::holders(&pool, 10, 5).await?, vec![1]);
    assert!(automation_store::remove_rule(&pool, 1, 10, *third).await?);
    assert_eq!(holders::holders(&pool, 10, 5).await?, Vec::<i64>::new());
    assert!(!automation_store::remove_rule(&pool, 1, 10, *third).await?);

    let cache = automation_store::AutomationCache::new();
    let loaded = cache.get(&pool, 10).await?;
    assert_eq!(loaded.rules.len(), 1);
    assert!(!loaded.liveboard);
    assert!(!loaded.position_roles);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn notifications_validate_and_cap(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 1, 100, 1).await?;
    count(&pool, 10, 2, 101, 2).await?;
    let add = |user: i64, mode: NotifyMode, n: i64| {
        let pool = pool.clone();
        async move {
            automation_store::add_notification(&pool, 1, 10, user, mode, n).await
        }
    };
    assert!(matches!(
        add(1, NotifyMode::At, 2).await,
        Err(CountingError::NotifyBehind)
    ));
    assert!(matches!(
        add(1, NotifyMode::Each, 9).await,
        Err(CountingError::NotifyTooFrequent)
    ));
    add(1, NotifyMode::At, 3).await?;
    assert!(matches!(
        add(1, NotifyMode::At, 3).await,
        Err(CountingError::NotifyDuplicate)
    ));
    assert!(matches!(
        automation_store::add_notification(&pool, 2, 10, 1, NotifyMode::At, 5).await,
        Err(CountingError::NotCountingChannel)
    ));
    for n in 4..=12 {
        add(1, NotifyMode::At, n).await?;
    }
    assert!(matches!(
        add(1, NotifyMode::At, 50).await,
        Err(CountingError::NotifyLimit)
    ));
    for user in 2..=5 {
        for n in 0..10 {
            add(user, NotifyMode::Each, 10 + n).await?;
        }
    }
    assert!(matches!(
        add(6, NotifyMode::At, 50).await,
        Err(CountingError::NotifyChannelFull)
    ));

    let mine = automation_store::list_notifications(&pool, 1, 1).await?;
    assert_eq!(mine.len(), 10);
    assert!(mine.iter().all(|(channel, _)| *channel == 10));
    assert_eq!(automation_store::list_notifications(&pool, 1, 2).await?.len(), 0);

    let (_, first) = *mine.first().ok_or("missing notification")?;
    assert_eq!(
        automation_store::remove_notification(&pool, 2, first.id).await?,
        None
    );
    assert_eq!(
        automation_store::remove_notification(&pool, 1, first.id).await?,
        Some(10)
    );
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn fired_deletes_only_one_shot_notifications(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let at = automation_store::add_notification(&pool, 1, 10, 1, NotifyMode::At, 5)
        .await?;
    let each =
        automation_store::add_notification(&pool, 1, 10, 1, NotifyMode::Each, 10)
            .await?;
    assert_eq!(automation_store::delete_fired_at(&pool, &[at, each]).await?, vec![
        at
    ]);
    assert_eq!(
        automation_store::delete_fired_at(&pool, &[at]).await?,
        Vec::<i64>::new()
    );
    assert_eq!(
        automation_store::delete_fired_at(&pool, &[]).await?,
        Vec::<i64>::new()
    );
    let left = automation_store::list_notifications(&pool, 1, 1).await?;
    assert_eq!(left.iter().map(|(_, n)| n.id).collect::<Vec<_>>(), vec![each]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn goals_must_be_ahead_and_clear_once(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    count(&pool, 10, 1, 100, 1).await?;
    count(&pool, 10, 2, 101, 2).await?;
    assert!(matches!(
        settings::set_goal(&pool, 1, 10, Some(2)).await,
        Err(CountingError::GoalBehind)
    ));
    assert!(matches!(
        settings::set_goal(&pool, 2, 10, Some(5)).await,
        Err(CountingError::NotCountingChannel)
    ));
    assert_eq!(settings::set_goal(&pool, 1, 10, Some(3)).await?.goal, Some(3));
    assert!(!settings::clear_goal_if(&pool, 10, 4).await?);
    assert!(settings::clear_goal_if(&pool, 10, 3).await?);
    assert!(!settings::clear_goal_if(&pool, 10, 3).await?);
    settings::set_goal(&pool, 1, 10, Some(9)).await?;
    assert_eq!(settings::set_goal(&pool, 1, 10, None).await?.goal, None);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn new_settings_default_and_patch(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let config = settings::load(&pool, 10).await?.ok_or("missing config")?;
    assert!(!config.topic);
    assert!(config.easter_eggs);
    assert_eq!(config.timeout, None);
    let patch = RulesPatch {
        topic: Some(true),
        easter_eggs: Some(false),
        ..RulesPatch::default()
    };
    let config = settings::update_rules(&pool, 1, 10, patch).await?;
    assert!(config.topic);
    assert!(!config.easter_eggs);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn liveboard_upsert_keeps_message_for_same_target(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    assert_eq!(automation_store::upsert_liveboard(&pool, 1, 10, 500).await?, None);
    automation_store::set_liveboard_message(&pool, 10, 500, 900).await?;
    let old = automation_store::upsert_liveboard(&pool, 1, 10, 500).await?;
    assert_eq!(old.map(|b| b.message_id), Some(Some(900)));
    let kept = automation_store::liveboard(&pool, 10).await?;
    assert_eq!(kept.map(|b| b.message_id), Some(Some(900)));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn liveboard_new_target_resets_message_and_delete_returns_row(
    pool: PgPool,
) -> TestResult {
    setup(&pool, 1, 10).await?;
    automation_store::upsert_liveboard(&pool, 1, 10, 500).await?;
    automation_store::set_liveboard_message(&pool, 10, 500, 900).await?;
    let old = automation_store::upsert_liveboard(&pool, 1, 10, 600).await?;
    assert_eq!(old.map(|b| b.target_channel_id), Some(500));
    let moved = automation_store::liveboard(&pool, 10).await?;
    assert_eq!(
        moved.map(|b| (b.target_channel_id, b.message_id)),
        Some((600, None))
    );

    assert!(automation_store::delete_liveboard(&pool, 2, 10).await?.is_none());
    let deleted = automation_store::delete_liveboard(&pool, 1, 10).await?;
    assert_eq!(deleted.map(|b| b.target_channel_id), Some(600));
    assert!(automation_store::liveboard(&pool, 10).await?.is_none());
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn liveboard_rejects_foreign_guild(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let result = automation_store::upsert_liveboard(&pool, 2, 10, 500).await;
    assert!(matches!(result, Err(CountingError::NotCountingChannel)));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn position_roles_cap_at_five_and_allow_updates(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    for role in 100..105 {
        automation_store::add_position_role(&pool, 1, 10, role, 3).await?;
    }
    let sixth = automation_store::add_position_role(&pool, 1, 10, 105, 3).await;
    assert!(matches!(sixth, Err(CountingError::PositionRoleLimit)));
    automation_store::add_position_role(&pool, 1, 10, 100, 7).await?;
    let roles = automation_store::list_position_roles(&pool, 1, 10).await?;
    assert_eq!(roles.len(), 5);
    assert_eq!(roles.first().map(|r| r.top_n), Some(7));
    assert_eq!(automation_store::list_position_roles(&pool, 2, 10).await?.len(), 0);
    let foreign = automation_store::add_position_role(&pool, 2, 10, 106, 3).await;
    assert!(matches!(foreign, Err(CountingError::NotCountingChannel)));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn removing_position_role_clears_its_holders(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    automation_store::add_position_role(&pool, 1, 10, 100, 3).await?;
    holders::replace_holders(&pool, 10, 100, &[7, 8]).await?;
    assert!(!automation_store::remove_position_role(&pool, 2, 10, 100).await?);
    assert!(automation_store::remove_position_role(&pool, 1, 10, 100).await?);
    assert_eq!(holders::holders(&pool, 10, 100).await?, Vec::<i64>::new());
    assert!(!automation_store::remove_position_role(&pool, 1, 10, 100).await?);
    Ok(())
}
