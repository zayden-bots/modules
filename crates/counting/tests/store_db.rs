use async_trait::async_trait;
use contracts::{Activity, ActivityEvent, ContractError, Reason, Wallet};
use counting::automation::{Action, FREE_RULES, NotifyMode, PRO_RULES, Trigger};
use counting::engine::{self, FailReason, SaveSource};
use counting::error::{PatternError, RuleError};
use counting::global::{self, GlobalRow};
use counting::leaderboard::{self, Board, Period, Row, Scope};
use counting::pattern::Pattern;
use counting::saves::{self, GuildSaves};
use counting::sequence::Sequence;
use counting::settings::{
    self,
    Added,
    ConfigRow,
    RulesPatch,
    TimeoutRole,
    UniqueRoleKind,
    config_of,
};
use counting::store::{
    self,
    Applied,
    FailRole,
    LastCount,
    RunEnd,
    Submission,
    Verdict,
};
use counting::system::NumberSystem;
use counting::{CountingError, automation_store, filter};
use serenity::all::{GenericChannelId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const ZAYDEN: Slot = Slot::Zayden;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

type TestResult = Result<(), Box<dyn std::error::Error>>;

async fn setup(
    pool: &PgPool,
    guild: i64,
    channel: i64,
) -> Result<(), CountingError> {
    settings::add_channel(pool, ZAYDEN, guild, channel, true, BY).await?;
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
        alt: None,
        lenient: false,
        system,
        pro: false,
        bot: false,
    };
    store::apply(pool, channel, sub).await?.ok_or(CountingError::NoCountingChannels)
}

const fn decimal(user: i64, message: i64, value: i64) -> Submission {
    Submission {
        user_id: user,
        message_id: message,
        value,
        alt: None,
        lenient: false,
        system: NumberSystem::Decimal,
        pro: false,
        bot: false,
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn render_math_defaults_off_and_round_trips(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let loaded = settings::load(&pool, 10).await?;
    assert_eq!(loaded.map(|c| c.render_math), Some(false));

    let on = RulesPatch { render_math: Some(true), ..RulesPatch::default() };
    assert!(settings::update_rules(&pool, 1, 10, on, BY).await?.render_math);
    let loaded = settings::load(&pool, 10).await?;
    assert_eq!(loaded.map(|c| c.render_math), Some(true));

    let off = RulesPatch { render_math: Some(false), ..RulesPatch::default() };
    assert!(!settings::update_rules(&pool, 1, 10, off, BY).await?.render_math);
    Ok(())
}

async fn give_user_quarters(
    pool: &PgPool,
    user: i64,
    quarters: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO counting_user_saves (slot, user_id, quarters) VALUES ('zayden', $1, $2)
        ON CONFLICT (slot, user_id) DO UPDATE SET quarters = EXCLUDED.quarters",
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
        "INSERT INTO counting_guild_saves (slot, guild_id, cap, quarters) VALUES ('zayden', $1, $2, $3)
        ON CONFLICT (slot, guild_id) DO UPDATE SET cap = EXCLUDED.cap, quarters = EXCLUDED.quarters",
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
    assert_eq!(saves::user(&pool, ZAYDEN, 1).await?, 12);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn deleted_channels_free_their_slot(pool: PgPool) -> TestResult {
    assert_eq!(
        settings::add_channel(&pool, ZAYDEN, 1, 10, false, BY).await?,
        Added::New
    );
    assert!(settings::disable_deleted(&pool, 10).await?);
    assert!(store::apply(&pool, 10, decimal(1, 100, 1)).await?.is_none());
    assert_eq!(
        settings::add_channel(&pool, ZAYDEN, 1, 11, false, BY).await?,
        Added::New
    );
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
    assert!(settings::remove_channel(&pool, 1, 10, BY).await?);

    assert!(store::apply(&pool, 10, decimal(1, 100, 1)).await?.is_none());
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn free_guilds_get_one_channel(pool: PgPool) -> TestResult {
    assert_eq!(
        settings::add_channel(&pool, ZAYDEN, 1, 10, false, BY).await?,
        Added::New
    );
    assert!(matches!(
        settings::add_channel(&pool, ZAYDEN, 1, 11, false, BY).await,
        Err(CountingError::ChannelLimitFree)
    ));
    assert_eq!(
        settings::add_channel(&pool, ZAYDEN, 1, 10, false, BY).await?,
        Added::AlreadyOn
    );
    assert!(settings::remove_channel(&pool, 1, 10, BY).await?);
    assert_eq!(
        settings::add_channel(&pool, ZAYDEN, 1, 10, false, BY).await?,
        Added::Reenabled
    );
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pro_guilds_cap_at_five(pool: PgPool) -> TestResult {
    for channel in 10..15 {
        settings::add_channel(&pool, ZAYDEN, 1, channel, true, BY).await?;
    }
    assert!(matches!(
        settings::add_channel(&pool, ZAYDEN, 1, 15, true, BY).await,
        Err(CountingError::ChannelLimit)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn donating_moves_a_whole_save(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    assert!(matches!(
        saves::donate(&pool, ZAYDEN, 1, 7).await,
        Err(CountingError::NotEnoughSaves)
    ));

    give_user_quarters(&pool, 7, 4).await?;
    give_guild_quarters(&pool, 1, 1, 4).await?;
    assert!(matches!(
        saves::donate(&pool, ZAYDEN, 1, 7).await,
        Err(CountingError::GuildSavesFull)
    ));

    give_guild_quarters(&pool, 1, 2, 0).await?;
    let donated = saves::donate(&pool, ZAYDEN, 1, 7).await?;
    assert_eq!(donated.user_quarters, 0);
    assert_eq!(donated.guild, GuildSaves { quarters: 4, cap: 2 });
    assert_eq!(saves::user(&pool, ZAYDEN, 7).await?, 0);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn lowering_the_cap_clamps_quarters(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    give_guild_quarters(&pool, 1, 2, 8).await?;

    let lowered = saves::set_cap(&pool, ZAYDEN, 1, 1, BY).await?;
    assert_eq!(lowered, GuildSaves { quarters: 4, cap: 1 });
    assert!(matches!(
        saves::set_cap(&pool, ZAYDEN, 1, 6, BY).await,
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

    store::set_mode(&pool, 1, 10, Some(NumberSystem::Hex), None, BY).await?;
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

    let row =
        store::set_mode(&pool, 1, 10, Some(NumberSystem::Hex), None, BY).await?;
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
            Some(Sequence::Step { start: 0, step: 1 }),
            BY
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
            Some(Sequence::Step { start: 1, step: 0 }),
            BY
        )
        .await,
        Err(CountingError::InvalidStep)
    ));
    assert!(matches!(
        store::set_mode(&pool, 2, 10, None, Some(Sequence::Primes), BY).await,
        Err(CountingError::NotCountingChannel)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn primes_channel_counts_primes(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    store::set_mode(&pool, 1, 10, None, Some(Sequence::Primes), BY).await?;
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
    let row = store::set_count(&pool, 1, 10, Some(10), BY).await?;
    assert_eq!(row.state.idx, 10);
    assert_eq!(engine::expected(&row.state, row.rules), Some(11));

    store::set_mode(
        &pool,
        1,
        10,
        None,
        Some(Sequence::Step { start: 1, step: 2 }),
        BY,
    )
    .await?;
    assert!(matches!(
        store::set_count(&pool, 1, 10, Some(4), BY).await,
        Err(CountingError::NotInSequence)
    ));
    let row = store::set_count(&pool, 1, 10, Some(7), BY).await?;
    assert_eq!(row.state.idx, 4);

    let row = store::set_count(&pool, 1, 10, None, BY).await?;
    assert_eq!(row.state.idx, 0);

    store::set_mode(&pool, 1, 10, None, Some(Sequence::Primes), BY).await?;
    assert!(matches!(
        store::set_count(&pool, 1, 10, Some(20_000_000), BY).await,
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
    let config = settings::update_rules(&pool, 1, 10, patch, BY).await?;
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
    assert_eq!(
        settings::update_rules(&pool, 1, 10, off, BY).await?.checkpoint_every,
        0
    );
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
    settings::update_rules(&pool, 1, 10, patch, BY).await?;
    let first = count(&pool, 10, 1, 100, 1).await?;
    assert!(matches!(first.verdict, Verdict::Counted { .. }));
    let second = count(&pool, 10, 1, 101, 2).await?;
    assert!(matches!(second.verdict, Verdict::Cooldown { .. }));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn bypass_roles(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let config = settings::add_bypass_role(&pool, 1, 10, 500, BY).await?;
    assert_eq!(config.bypass_role_ids, vec![500]);
    let again = settings::add_bypass_role(&pool, 1, 10, 500, BY).await?;
    assert_eq!(again.bypass_role_ids, vec![500]);
    let removed = settings::remove_bypass_role(&pool, 1, 10, 500, BY).await?;
    assert_eq!(removed.bypass_role_ids, Vec::<i64>::new());

    for role in 1..=25 {
        settings::add_bypass_role(&pool, 1, 10, role, BY).await?;
    }
    assert!(matches!(
        settings::add_bypass_role(&pool, 1, 10, 26, BY).await,
        Err(CountingError::BypassRoleLimit)
    ));
    assert!(matches!(
        settings::add_bypass_role(&pool, 2, 10, 1, BY).await,
        Err(CountingError::NotCountingChannel)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn webhook_credentials(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let (config, inserted) =
        settings::enable_webhook(&pool, 1, 10, Some((5, "s3cr3t")), BY).await?;
    assert!(config.webhook);
    assert!(inserted);

    let creds = settings::webhook_creds(&pool, 10).await?.ok_or("missing creds")?;
    assert_eq!(creds.id, 5);
    assert_eq!(creds.token.expose_secret(), "s3cr3t");
    assert!(!format!("{creds:?}").contains("s3cr3t"));

    let (_, inserted) =
        settings::enable_webhook(&pool, 1, 10, Some((6, "other")), BY).await?;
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

    settings::enable_webhook(&pool, 1, 10, Some((8, "a")), BY).await?;
    let (config, old) = settings::disable_webhook(&pool, 1, 10, BY).await?;
    assert!(!config.webhook);
    assert_eq!(old.map(|old| old.id), Some(8));
    assert!(settings::webhook_creds(&pool, 10).await?.is_none());

    settings::enable_webhook(&pool, 1, 10, Some((9, "b")), BY).await?;
    let taken = settings::take_webhook(&pool, 10).await?;
    assert_eq!(taken.map(|taken| taken.id), Some(9));
    assert!(settings::take_webhook(&pool, 10).await?.is_none());
    assert!(matches!(
        settings::enable_webhook(&pool, 2, 10, None, BY).await,
        Err(CountingError::NotCountingChannel)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn ambiguous_submission_counts_whichever_reading_is_next(
    pool: PgPool,
) -> TestResult {
    setup(&pool, 1, 10).await?;
    for (user, value) in (1..=5).enumerate() {
        count(&pool, 10, i64::try_from(user)? + 1, 100 + value, value).await?;
    }

    let factorial = Submission { alt: Some(6), ..decimal(9, 106, 3) };
    let applied =
        store::apply(&pool, 10, factorial).await?.ok_or("missing channel")?;
    assert!(matches!(applied.verdict, Verdict::Counted { value: 6, .. }));

    let literal = Submission { alt: Some(5040), ..decimal(1, 107, 7) };
    let applied =
        store::apply(&pool, 10, literal).await?.ok_or("missing channel")?;
    assert!(matches!(applied.verdict, Verdict::Counted { value: 7, .. }));

    let neither = Submission { alt: Some(120), ..decimal(2, 108, 5) };
    let applied =
        store::apply(&pool, 10, neither).await?.ok_or("missing channel")?;
    assert!(!matches!(applied.verdict, Verdict::Counted { .. }));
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
    store::set_mode(&pool, 1, 10, Some(NumberSystem::Roman), None, BY).await?;
    assert!(matches!(
        store::set_count(&pool, 1, 10, Some(3999), BY).await,
        Err(CountingError::Unrepresentable)
    ));
    assert!(matches!(
        store::set_mode(
            &pool,
            1,
            10,
            None,
            Some(Sequence::Step { start: 4000, step: 1 }),
            BY
        )
        .await,
        Err(CountingError::Unrepresentable)
    ));
    store::set_count(&pool, 1, 10, Some(3998), BY).await?;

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
        leaderboard::page(&pool, Board::Users, scope, Period::All, None, 1).await?;
    assert_eq!(first.rows.len(), 10);
    assert!(first.has_next);
    assert_eq!(first.rows.first(), Some(&Row { id: 3, value: 2, live: false }));

    let second =
        leaderboard::page(&pool, Board::Users, scope, Period::All, None, 2).await?;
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
    let page =
        leaderboard::page(&pool, Board::High, scope, Period::All, None, 1).await?;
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
    settings::set_fail_role(&pool, 1, 10, Some(555), 5, BY).await?;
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
    settings::enable_webhook(&pool, 1, 10, Some((5, "s3cr3t")), BY).await?;
    assert!(settings::remove_channel(&pool, 1, 10, BY).await?);
    assert_eq!(
        settings::add_channel(&pool, ZAYDEN, 1, 10, true, BY).await?,
        Added::Reenabled
    );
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
    let config = settings::set_timeout_role(&pool, 1, 10, Some(role), BY).await?;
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

    let cleared = settings::set_timeout_role(&pool, 1, 10, None, BY).await?;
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
        settings::set_timeout_role(&pool, 1, 10, Some(bad), BY).await,
        Err(CountingError::InvalidTimeoutRole)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn refill_runs_once_per_month(pool: PgPool) -> TestResult {
    assert!(!saves::refill_if_due(&pool, ZAYDEN, 1).await?);
    setup(&pool, 1, 10).await?;
    assert!(saves::refill_if_due(&pool, ZAYDEN, 1).await?);
    assert_eq!(saves::guild(&pool, ZAYDEN, 1).await?, GuildSaves {
        quarters: 8,
        cap: 2
    });
    assert!(!saves::refill_if_due(&pool, ZAYDEN, 1).await?);

    give_guild_quarters(&pool, 1, 3, 0).await?;
    assert!(!saves::refill_if_due(&pool, ZAYDEN, 1).await?);
    assert_eq!(saves::guild(&pool, ZAYDEN, 1).await?.quarters, 0);

    sqlx::query!(
        "UPDATE counting_guild_saves
        SET refilled_at = date_trunc('month', now()) - interval '1 day'
        WHERE slot = 'zayden' AND guild_id = $1",
        1_i64
    )
    .execute(&pool)
    .await?;
    assert!(saves::refill_if_due(&pool, ZAYDEN, 1).await?);
    assert_eq!(saves::guild(&pool, ZAYDEN, 1).await?, GuildSaves {
        quarters: 12,
        cap: 3
    });
    assert!(!saves::refill_if_due(&pool, ZAYDEN, 1).await?);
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

/// Every counting grant as `(rule, role, holder)`, for guild 1 and the Zayden slot.
async fn grants(pool: &PgPool) -> sqlx::Result<Vec<(String, i64, i64)>> {
    let rows = sqlx::query!(
        "SELECT rule, role_id, user_id FROM role_grants
        WHERE guild_id = 1 AND slot = 'zayden' AND source = 'counting'
        ORDER BY rule, user_id"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.rule, row.role_id, row.user_id)).collect())
}

fn unique(channel: i64, role: i64, user: i64) -> (String, i64, i64) {
    (format!("unique:{channel}:{role}"), role, user)
}

async fn hold(pool: &PgPool, role: i64, user: i64) -> Result<(), CountingError> {
    settings::set_unique_holder(pool, 10, role, user).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_second_counter_takes_the_unique_role_over(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    settings::set_unique_role(
        &pool,
        1,
        10,
        UniqueRoleKind::LastCounter,
        Some(5),
        BY,
    )
    .await?;
    hold(&pool, 5, 1).await?;
    assert_eq!(grants(&pool).await?, [unique(10, 5, 1)]);

    hold(&pool, 5, 2).await?;
    hold(&pool, 5, 2).await?;
    assert_eq!(grants(&pool).await?, [unique(10, 5, 2)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unique_roles_of_a_channel_keep_their_own_holders(
    pool: PgPool,
) -> TestResult {
    setup(&pool, 1, 10).await?;
    settings::set_unique_role(
        &pool,
        1,
        10,
        UniqueRoleKind::LastCounter,
        Some(5),
        BY,
    )
    .await?;
    settings::set_unique_role(&pool, 1, 10, UniqueRoleKind::Ruiner, Some(6), BY)
        .await?;
    hold(&pool, 5, 1).await?;
    hold(&pool, 6, 1).await?;
    hold(&pool, 6, 2).await?;
    assert_eq!(grants(&pool).await?, [unique(10, 5, 1), unique(10, 6, 2)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_unique_role_is_released_once_nothing_names_it(
    pool: PgPool,
) -> TestResult {
    setup(&pool, 1, 10).await?;
    let rule = automation_store::add_rule(
        &pool,
        1,
        10,
        &Trigger::At(5),
        &Action::UniqueRole(5),
        FREE_RULES,
        BY,
    )
    .await?;
    for kind in [UniqueRoleKind::LastCounter, UniqueRoleKind::Ruiner] {
        settings::set_unique_role(&pool, 1, 10, kind, Some(5), BY).await?;
    }
    hold(&pool, 5, 1).await?;
    let held = [unique(10, 5, 1)];

    assert!(automation_store::remove_rule(&pool, 1, 10, rule, BY).await?);
    assert_eq!(grants(&pool).await?, held);
    settings::set_unique_role(
        &pool,
        1,
        10,
        UniqueRoleKind::LastCounter,
        Some(6),
        BY,
    )
    .await?;
    assert_eq!(grants(&pool).await?, held);
    let config =
        settings::set_unique_role(&pool, 1, 10, UniqueRoleKind::Ruiner, None, BY)
            .await?;
    assert_eq!(config.ruiner_role_id, None);
    assert_eq!(grants(&pool).await?, []);

    // A count that was still being handled when the role was removed.
    hold(&pool, 5, 2).await?;
    assert_eq!(grants(&pool).await?, []);

    assert!(matches!(
        settings::set_unique_role(&pool, 2, 10, UniqueRoleKind::Ruiner, None, BY)
            .await,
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
                &Trigger::At(n),
                &Action::UniqueRole(5),
                FREE_RULES,
                BY,
            )
            .await?,
        );
    }
    assert!(matches!(
        automation_store::add_rule(
            &pool,
            1,
            10,
            &Trigger::Fail,
            &Action::Pin,
            FREE_RULES,
            BY
        )
        .await,
        Err(CountingError::RuleLimitFree)
    ));
    automation_store::add_rule(
        &pool,
        1,
        10,
        &Trigger::Fail,
        &Action::Pin,
        PRO_RULES,
        BY,
    )
    .await?;
    assert!(matches!(
        automation_store::add_rule(
            &pool,
            2,
            10,
            &Trigger::Fail,
            &Action::Pin,
            PRO_RULES,
            BY
        )
        .await,
        Err(CountingError::NotCountingChannel)
    ));
    assert!(matches!(
        automation_store::add_rule(
            &pool,
            1,
            10,
            &Trigger::AtLeast(1),
            &Action::Lock,
            PRO_RULES,
            BY
        )
        .await,
        Err(CountingError::InvalidRule(RuleError::TooFrequent))
    ));

    let rules = automation_store::list_rules(&pool, 1, 10).await?;
    assert_eq!(rules.len(), 4);
    assert_eq!(rules.first().map(|rule| &rule.trigger), Some(&Trigger::At(1)));
    assert_eq!(automation_store::list_rules(&pool, 2, 10).await?.len(), 0);

    hold(&pool, 5, 1).await?;
    let [first, second, third] = ids.as_slice() else {
        return Err("expected three ids".into());
    };
    assert!(!automation_store::remove_rule(&pool, 2, 10, *first, BY).await?);
    assert!(automation_store::remove_rule(&pool, 1, 10, *first, BY).await?);
    assert!(automation_store::remove_rule(&pool, 1, 10, *second, BY).await?);
    assert_eq!(grants(&pool).await?, [unique(10, 5, 1)]);
    assert!(automation_store::remove_rule(&pool, 1, 10, *third, BY).await?);
    assert_eq!(grants(&pool).await?, []);
    assert!(!automation_store::remove_rule(&pool, 1, 10, *third, BY).await?);

    let cache = automation_store::AutomationCache::new();
    let loaded = cache.get(&pool, 10).await?;
    assert_eq!(loaded.rules.len(), 1);
    assert!(!loaded.liveboard);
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
        settings::set_goal(&pool, 1, 10, Some(2), BY).await,
        Err(CountingError::GoalBehind)
    ));
    assert!(matches!(
        settings::set_goal(&pool, 2, 10, Some(5), BY).await,
        Err(CountingError::NotCountingChannel)
    ));
    assert_eq!(settings::set_goal(&pool, 1, 10, Some(3), BY).await?.goal, Some(3));
    assert!(!settings::clear_goal_if(&pool, 10, 4).await?);
    assert!(settings::clear_goal_if(&pool, 10, 3).await?);
    assert!(!settings::clear_goal_if(&pool, 10, 3).await?);
    settings::set_goal(&pool, 1, 10, Some(9), BY).await?;
    assert_eq!(settings::set_goal(&pool, 1, 10, None, BY).await?.goal, None);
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
    let config = settings::update_rules(&pool, 1, 10, patch, BY).await?;
    assert!(config.topic);
    assert!(!config.easter_eggs);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn liveboard_upsert_keeps_message_for_same_target(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    assert_eq!(
        automation_store::upsert_liveboard(&pool, 1, 10, 500, BY).await?,
        None
    );
    automation_store::set_liveboard_message(&pool, 10, 500, 900).await?;
    let old = automation_store::upsert_liveboard(&pool, 1, 10, 500, BY).await?;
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
    automation_store::upsert_liveboard(&pool, 1, 10, 500, BY).await?;
    automation_store::set_liveboard_message(&pool, 10, 500, 900).await?;
    let old = automation_store::upsert_liveboard(&pool, 1, 10, 600, BY).await?;
    assert_eq!(old.map(|b| b.target_channel_id), Some(500));
    let moved = automation_store::liveboard(&pool, 10).await?;
    assert_eq!(
        moved.map(|b| (b.target_channel_id, b.message_id)),
        Some((600, None))
    );

    assert!(automation_store::delete_liveboard(&pool, 2, 10, BY).await?.is_none());
    let deleted = automation_store::delete_liveboard(&pool, 1, 10, BY).await?;
    assert_eq!(deleted.map(|b| b.target_channel_id), Some(600));
    assert!(automation_store::liveboard(&pool, 10).await?.is_none());
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn liveboard_rejects_foreign_guild(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let result = automation_store::upsert_liveboard(&pool, 2, 10, 500, BY).await;
    assert!(matches!(result, Err(CountingError::NotCountingChannel)));
    Ok(())
}

async fn fill(
    pool: &PgPool,
    channel: i64,
    from: i64,
    to: i64,
    odd: i64,
    even: i64,
) -> Result<(), CountingError> {
    for value in from..=to {
        let user = if value % 2 == 1 { odd } else { even };
        count(pool, channel, user, 1_000 + value, value).await?;
    }
    Ok(())
}

async fn ruin(pool: &PgPool, channel: i64, user: i64) -> Result<(), CountingError> {
    let applied = count(pool, channel, user, 9_999, 987_654).await?;
    assert!(matches!(applied.verdict, Verdict::Failed { .. }));
    Ok(())
}

async fn ranked_of(
    pool: &PgPool,
    channel: i64,
    user: i64,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT ranked FROM counting_user_stats WHERE channel_id = $1 AND user_id = $2",
        channel,
        user
    )
    .fetch_one(pool)
    .await
}

async fn flags(pool: &PgPool, channel: i64) -> Result<(bool, bool), sqlx::Error> {
    let row = sqlx::query!(
        "SELECT run_solo, run_no_fail FROM counting_channels WHERE channel_id = $1",
        channel
    )
    .fetch_one(pool)
    .await?;
    Ok((row.run_solo, row.run_no_fail))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn ranked_counts_increment_on_a_default_channel(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    fill(&pool, 10, 1, 3, 1, 2).await?;
    assert_eq!(ranked_of(&pool, 10, 1).await?, 2);
    assert_eq!(ranked_of(&pool, 10, 2).await?, 1);
    let monthly = sqlx::query_scalar!(
        r#"SELECT SUM(ranked)::bigint AS "ranked!" FROM counting_monthly WHERE channel_id = $1"#,
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(monthly, 3);
    assert_eq!(flags(&pool, 10).await?, (false, false));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn solo_runs_stop_ranking_until_they_end(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let solo = RulesPatch { consecutive: Some(0), ..RulesPatch::default() };
    settings::update_rules(&pool, 1, 10, solo, BY).await?;
    assert_eq!(flags(&pool, 10).await?, (true, false));
    for value in 1..=3 {
        count(&pool, 10, 1, 100 + value, value).await?;
    }
    assert_eq!(correct_of(&pool, 10, 1).await?, 3);
    assert_eq!(ranked_of(&pool, 10, 1).await?, 0);

    let back = RulesPatch { consecutive: Some(1), ..RulesPatch::default() };
    settings::update_rules(&pool, 1, 10, back, BY).await?;
    assert_eq!(flags(&pool, 10).await?, (true, false));
    count(&pool, 10, 2, 200, 4).await?;
    assert_eq!(ranked_of(&pool, 10, 2).await?, 0);

    ruin(&pool, 10, 3).await?;
    assert_eq!(flags(&pool, 10).await?, (false, false));
    let run = sqlx::query!(
        "SELECT solo, no_fail FROM counting_runs WHERE channel_id = $1",
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert!(run.solo);
    assert!(!run.no_fail);

    count(&pool, 10, 1, 300, 1).await?;
    assert_eq!(correct_of(&pool, 10, 1).await?, 4);
    assert_eq!(ranked_of(&pool, 10, 1).await?, 1);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn checkpoint_runs_stay_no_fail_after_a_resume(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let on = RulesPatch { checkpoint_every: Some(2), ..RulesPatch::default() };
    settings::update_rules(&pool, 1, 10, on, BY).await?;
    assert_eq!(flags(&pool, 10).await?, (false, true));
    fill(&pool, 10, 1, 5, 1, 2).await?;
    assert_eq!(ranked_of(&pool, 10, 1).await?, 0);

    ruin(&pool, 10, 3).await?;
    let row = store::channel(&pool, 10).await?.ok_or("missing channel")?;
    assert!(row.state.idx > 0);
    assert_eq!((row.run_solo, row.run_no_fail), (false, true));
    let run = sqlx::query!(
        "SELECT solo, no_fail FROM counting_runs WHERE channel_id = $1",
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert!(run.no_fail);

    let off = RulesPatch { checkpoint_every: Some(0), ..RulesPatch::default() };
    settings::update_rules(&pool, 1, 10, off, BY).await?;
    assert_eq!(flags(&pool, 10).await?, (false, true));
    ruin(&pool, 10, 3).await?;
    let row = store::channel(&pool, 10).await?.ok_or("missing channel")?;
    assert_eq!(row.state.idx, 0);
    assert!(!row.run_no_fail);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_count_marks_no_fail_and_zero_is_ranked(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let row = store::set_count(&pool, 1, 10, Some(10), BY).await?;
    assert!(row.run_no_fail);
    assert!(!row.run_solo);
    count(&pool, 10, 1, 100, 11).await?;
    assert_eq!(ranked_of(&pool, 10, 1).await?, 0);

    let row = store::set_count(&pool, 1, 10, None, BY).await?;
    assert!(!row.run_no_fail);
    count(&pool, 10, 1, 101, 1).await?;
    assert_eq!(ranked_of(&pool, 10, 1).await?, 1);

    let run = sqlx::query!(
        "SELECT solo, no_fail FROM counting_runs WHERE channel_id = $1 AND reason = 'admin_reset'",
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert!(!run.solo);
    assert!(run.no_fail);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn admin_reset_and_completion_copy_the_run_flags(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let solo = RulesPatch { consecutive: Some(0), ..RulesPatch::default() };
    settings::update_rules(&pool, 1, 10, solo, BY).await?;
    for value in 1..=2 {
        count(&pool, 10, 1, 100 + value, value).await?;
    }
    store::set_mode(&pool, 1, 10, None, None, BY).await?;
    let reset = sqlx::query!(
        "SELECT solo, no_fail FROM counting_runs WHERE channel_id = $1 AND reason = 'admin_reset'",
        10_i64
    )
    .fetch_one(&pool)
    .await?;
    assert!(reset.solo);
    assert!(!reset.no_fail);
    assert_eq!(flags(&pool, 10).await?, (true, false));

    setup(&pool, 1, 11).await?;
    store::set_mode(&pool, 1, 11, Some(NumberSystem::Roman), None, BY).await?;
    store::set_count(&pool, 1, 11, Some(3998), BY).await?;
    let applied = count(&pool, 11, 5, 500, 3999).await?;
    assert!(matches!(applied.verdict, Verdict::Completed { .. }));
    assert_eq!(ranked_of(&pool, 11, 5).await?, 0);
    let done = sqlx::query!(
        "SELECT solo, no_fail FROM counting_runs WHERE channel_id = $1 AND reason = 'completed'",
        11_i64
    )
    .fetch_one(&pool)
    .await?;
    assert!(!done.solo);
    assert!(done.no_fail);
    assert_eq!(flags(&pool, 11).await?, (false, false));
    Ok(())
}

async fn seed_world(pool: &PgPool) -> TestResult {
    setup(pool, 1, 10).await?;
    setup(pool, 2, 20).await?;
    setup(pool, 3, 30).await?;
    setup(pool, 4, 40).await?;
    setup(pool, 5, 50).await?;
    let solo = RulesPatch { consecutive: Some(0), ..RulesPatch::default() };
    settings::update_rules(pool, 3, 30, solo, BY).await?;
    let hidden = RulesPatch { global_listed: Some(false), ..RulesPatch::default() };
    settings::update_rules(pool, 4, 40, hidden, BY).await?;
    store::set_count(pool, 5, 50, Some(10), BY).await?;

    fill(pool, 10, 1, 3, 1, 2).await?;
    fill(pool, 20, 1, 5, 3, 4).await?;
    for value in 1..=4 {
        count(pool, 30, 5, 3_000 + value, value).await?;
    }
    fill(pool, 40, 1, 2, 6, 7).await?;
    fill(pool, 50, 11, 12, 8, 9).await?;
    Ok(())
}

const fn row(id: i64, guild_id: i64, value: i64, live: bool) -> GlobalRow {
    GlobalRow { id, guild_id, value, live }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn global_boards_only_cover_the_requested_slot(pool: PgPool) -> TestResult {
    seed_world(&pool).await?;
    for board in [Board::Users, Board::Current, Board::High, Board::Total] {
        let page =
            global::global_page(&pool, Slot::Maria, board, Period::All, 1).await?;
        assert_eq!(page.rows, Vec::new());
    }
    sqlx::query!(
        "UPDATE counting_channels SET slot = 'maria' WHERE channel_id = 10"
    )
    .execute(&pool)
    .await?;
    let total =
        global::global_page(&pool, ZAYDEN, Board::Total, Period::All, 1).await?;
    assert!(total.rows.iter().all(|row| row.id != 10));
    let maria =
        global::global_page(&pool, Slot::Maria, Board::Total, Period::All, 1)
            .await?;
    assert_eq!(maria.rows.iter().map(|row| row.id).collect::<Vec<_>>(), vec![10]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn global_users_board_sums_ranked_counts_only(pool: PgPool) -> TestResult {
    seed_world(&pool).await?;
    let page =
        global::global_page(&pool, ZAYDEN, Board::Users, Period::All, 1).await?;
    assert!(!page.has_next);
    let rows: Vec<(i64, i64)> = page.rows.iter().map(|r| (r.id, r.value)).collect();
    assert_eq!(rows, vec![(3, 3), (1, 2), (4, 2), (2, 1), (6, 1), (7, 1)]);
    assert!(page.rows.iter().all(|r| r.guild_id == 0 && !r.live));

    let month =
        global::global_page(&pool, ZAYDEN, Board::Users, Period::Month, 1).await?;
    assert_eq!(month, page);

    sqlx::query!(
        "UPDATE counting_monthly SET month = (month - interval '1 month')::date WHERE channel_id = 20"
    )
    .execute(&pool)
    .await?;
    let month =
        global::global_page(&pool, ZAYDEN, Board::Users, Period::Month, 1).await?;
    let ids: Vec<i64> = month.rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![1, 2, 6, 7]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn global_channel_boards_exclude_solo_no_fail_and_unlisted(
    pool: PgPool,
) -> TestResult {
    seed_world(&pool).await?;
    let current =
        global::global_page(&pool, ZAYDEN, Board::Current, Period::All, 1).await?;
    assert_eq!(current.rows, vec![row(20, 2, 5, false), row(10, 1, 3, false)]);
    let total =
        global::global_page(&pool, ZAYDEN, Board::Total, Period::All, 1).await?;
    assert_eq!(total.rows, vec![row(20, 2, 5, false), row(10, 1, 3, false)]);
    let high =
        global::global_page(&pool, ZAYDEN, Board::High, Period::All, 1).await?;
    assert_eq!(high.rows, vec![row(20, 2, 5, true), row(10, 1, 3, true)]);

    let mut listed =
        global::listed_subset(&pool, ZAYDEN, &[10, 20, 30, 40, 50]).await?;
    listed.sort_unstable();
    assert_eq!(listed, vec![10, 20, 30, 50]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn global_high_board_prefers_the_live_run_when_higher(
    pool: PgPool,
) -> TestResult {
    seed_world(&pool).await?;
    ruin(&pool, 20, 9).await?;
    ruin(&pool, 10, 9).await?;
    fill(&pool, 10, 1, 4, 1, 2).await?;

    let high =
        global::global_page(&pool, ZAYDEN, Board::High, Period::All, 1).await?;
    assert_eq!(high.rows, vec![row(20, 2, 5, false), row(10, 1, 4, true)]);
    let current =
        global::global_page(&pool, ZAYDEN, Board::Current, Period::All, 1).await?;
    assert_eq!(current.rows, vec![row(10, 1, 4, false)]);

    fill(&pool, 10, 5, 6, 1, 2).await?;
    let high =
        global::global_page(&pool, ZAYDEN, Board::High, Period::All, 1).await?;
    assert_eq!(high.rows, vec![row(10, 1, 6, true), row(20, 2, 5, false)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn global_boards_filter_by_month(pool: PgPool) -> TestResult {
    seed_world(&pool).await?;
    ruin(&pool, 20, 9).await?;
    let high =
        global::global_page(&pool, ZAYDEN, Board::High, Period::Month, 1).await?;
    assert_eq!(high.rows, vec![row(20, 2, 5, false), row(10, 1, 3, true)]);

    sqlx::query!(
        "UPDATE counting_runs SET ended_at = ended_at - interval '40 days'"
    )
    .execute(&pool)
    .await?;
    let high =
        global::global_page(&pool, ZAYDEN, Board::High, Period::Month, 1).await?;
    assert_eq!(high.rows, vec![row(10, 1, 3, true)]);
    let all =
        global::global_page(&pool, ZAYDEN, Board::High, Period::All, 1).await?;
    assert_eq!(all.rows, vec![row(20, 2, 5, false), row(10, 1, 3, true)]);

    sqlx::query!(
        "UPDATE counting_monthly SET month = (month - interval '1 month')::date WHERE channel_id = 20"
    )
    .execute(&pool)
    .await?;
    let total =
        global::global_page(&pool, ZAYDEN, Board::Total, Period::Month, 1).await?;
    assert_eq!(total.rows, vec![row(10, 1, 3, false)]);
    let total =
        global::global_page(&pool, ZAYDEN, Board::Total, Period::All, 1).await?;
    assert_eq!(total.rows, vec![row(20, 2, 5, false), row(10, 1, 3, false)]);
    Ok(())
}

async fn give_coins(
    pool: &PgPool,
    user: i64,
    coins: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO users (id, username) VALUES ($1, 'tester') ON CONFLICT DO NOTHING",
        user
    )
        .execute(pool)
        .await?;
    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins) VALUES ('zayden', $1, $2)
        ON CONFLICT (slot, user_id) DO UPDATE SET coins = EXCLUDED.coins",
        user,
        coins
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn coins_of(pool: &PgPool, user: i64) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT coins FROM gambling WHERE slot = 'zayden' AND user_id = $1",
        user
    )
    .fetch_one(pool)
    .await
}

struct TestWallet;

#[async_trait]
impl Wallet for TestWallet {
    async fn balance(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
    ) -> Result<i64, ContractError> {
        let coins = sqlx::query_scalar!(
            "SELECT coins FROM gambling WHERE slot = $1 AND user_id = $2",
            slot.as_str(),
            user.get().cast_signed()
        )
        .fetch_optional(conn)
        .await?;
        Ok(coins.unwrap_or(0))
    }

    async fn credit(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        amount: i64,
        _reason: Reason,
    ) -> Result<(), ContractError> {
        sqlx::query!(
            "UPDATE gambling SET coins = coins + $3 WHERE slot = $1 AND user_id = $2",
            slot.as_str(),
            user.get().cast_signed(),
            amount
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    async fn debit(
        &self,
        conn: &mut PgConnection,
        slot: Slot,
        user: UserId,
        amount: i64,
        _reason: Reason,
    ) -> Result<bool, ContractError> {
        let done = sqlx::query!(
            "UPDATE gambling SET coins = coins - $3
            WHERE slot = $1 AND user_id = $2 AND coins >= $3",
            slot.as_str(),
            user.get().cast_signed(),
            amount
        )
        .execute(conn)
        .await?;
        Ok(done.rows_affected() == 1)
    }
}

struct BrokenWallet;

#[async_trait]
impl Wallet for BrokenWallet {
    async fn balance(
        &self,
        _conn: &mut PgConnection,
        _slot: Slot,
        _user: UserId,
    ) -> Result<i64, ContractError> {
        Err(ContractError::InvalidAmount(0))
    }

    async fn credit(
        &self,
        _conn: &mut PgConnection,
        _slot: Slot,
        _user: UserId,
        amount: i64,
        _reason: Reason,
    ) -> Result<(), ContractError> {
        Err(ContractError::InvalidAmount(amount))
    }

    async fn debit(
        &self,
        _conn: &mut PgConnection,
        _slot: Slot,
        _user: UserId,
        amount: i64,
        _reason: Reason,
    ) -> Result<bool, ContractError> {
        Err(ContractError::InvalidAmount(amount))
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_wallet_error_aborts_the_purchase(pool: PgPool) -> TestResult {
    assert!(matches!(
        saves::buy(&pool, ZAYDEN, 7, &BrokenWallet).await,
        Err(CountingError::Contract(ContractError::InvalidAmount(5_000)))
    ));
    assert_eq!(saves::user(&pool, ZAYDEN, 7).await?, 0);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn saves_and_purchases_are_isolated_by_slot(pool: PgPool) -> TestResult {
    give_coins(&pool, 7, 12_000).await?;
    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins) VALUES ('maria', 7, 1_000)"
    )
    .execute(&pool)
    .await?;

    saves::buy(&pool, ZAYDEN, 7, &TestWallet).await?;
    assert_eq!(saves::user(&pool, ZAYDEN, 7).await?, 4);
    assert_eq!(saves::user(&pool, Slot::Maria, 7).await?, 0);
    assert!(matches!(
        saves::buy(&pool, Slot::Maria, 7, &TestWallet).await,
        Err(CountingError::NotEnoughCoins(5_000))
    ));
    assert_eq!(coins_of(&pool, 7).await?, 7_000);

    saves::set_cap(&pool, ZAYDEN, 1, 4, BY).await?;
    assert_eq!(saves::guild(&pool, ZAYDEN, 1).await?.cap, 4);
    assert_eq!(saves::guild(&pool, Slot::Maria, 1).await?.cap, 2);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn buying_a_save_debits_coins_and_credits_a_save(pool: PgPool) -> TestResult {
    give_coins(&pool, 7, 12_000).await?;
    let bought = saves::buy(&pool, ZAYDEN, 7, &TestWallet).await?;
    assert_eq!(bought, saves::Bought { user_quarters: 4, price: 5_000 });
    assert_eq!(coins_of(&pool, 7).await?, 7_000);
    assert_eq!(saves::user(&pool, ZAYDEN, 7).await?, 4);

    assert!(matches!(
        saves::buy(&pool, ZAYDEN, 7, &TestWallet).await,
        Err(CountingError::SaveBoughtToday)
    ));
    assert_eq!(coins_of(&pool, 7).await?, 7_000);
    assert_eq!(saves::user(&pool, ZAYDEN, 7).await?, 4);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn buying_refuses_a_full_stack_without_charging(pool: PgPool) -> TestResult {
    give_coins(&pool, 7, 12_000).await?;
    give_user_quarters(&pool, 7, 9).await?;
    assert!(matches!(
        saves::buy(&pool, ZAYDEN, 7, &TestWallet).await,
        Err(CountingError::PersonalSavesFull)
    ));
    assert_eq!(coins_of(&pool, 7).await?, 12_000);
    assert_eq!(saves::user(&pool, ZAYDEN, 7).await?, 9);

    give_user_quarters(&pool, 7, 8).await?;
    assert_eq!(saves::buy(&pool, ZAYDEN, 7, &TestWallet).await?.user_quarters, 12);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn buying_without_enough_coins_changes_nothing(pool: PgPool) -> TestResult {
    assert!(matches!(
        saves::buy(&pool, ZAYDEN, 7, &TestWallet).await,
        Err(CountingError::NotEnoughCoins(5_000))
    ));
    assert_eq!(saves::user(&pool, ZAYDEN, 7).await?, 0);

    give_coins(&pool, 7, 4_999).await?;
    assert!(matches!(
        saves::buy(&pool, ZAYDEN, 7, &TestWallet).await,
        Err(CountingError::NotEnoughCoins(5_000))
    ));
    assert_eq!(coins_of(&pool, 7).await?, 4_999);
    assert_eq!(saves::user(&pool, ZAYDEN, 7).await?, 0);

    give_coins(&pool, 7, 5_000).await?;
    saves::buy(&pool, ZAYDEN, 7, &TestWallet).await?;
    assert_eq!(coins_of(&pool, 7).await?, 0);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn recent_runs_are_scoped_limited_and_oldest_first(
    pool: PgPool,
) -> TestResult {
    setup(&pool, 1, 10).await?;
    setup(&pool, 1, 11).await?;
    for run in 1..=3 {
        fill(&pool, 10, 1, run, 1, 2).await?;
        ruin(&pool, 10, 9).await?;
    }
    fill(&pool, 11, 1, 1, 1, 2).await?;
    ruin(&pool, 11, 9).await?;

    let runs = store::recent_runs(&pool, 1, 10, 100).await?;
    let reached: Vec<i64> = runs.iter().map(|r| r.reached).collect();
    assert_eq!(reached, vec![1, 2, 3]);
    assert!(runs.iter().all(|r| r.end == RunEnd::WrongNumber
        && r.ruined_by == Some(9)
        && r.ranked
        && r.ended_secs > 0));

    let last_two = store::recent_runs(&pool, 1, 10, 2).await?;
    let reached: Vec<i64> = last_two.iter().map(|r| r.reached).collect();
    assert_eq!(reached, vec![2, 3]);
    assert_eq!(store::recent_runs(&pool, 1, 10, 0).await?.len(), 1);
    assert_eq!(store::recent_runs(&pool, 2, 10, 10).await?.len(), 0);
    assert_eq!(store::recent_runs(&pool, 1, 11, 10).await?.len(), 1);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn filters_add_list_remove(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let first = filter::add(&pool, 1, 10, "(?i)^nice", BY).await?;
    let second = filter::add(&pool, 1, 10, "bad", BY).await?;
    let listed = filter::list(&pool, 1, 10).await?;
    assert_eq!(listed.iter().map(|f| f.id).collect::<Vec<_>>(), vec![
        first.id, second.id
    ]);
    assert_eq!(listed.first().map(|f| f.pattern.as_str()), Some("(?i)^nice"));
    assert_eq!(filter::list(&pool, 2, 10).await?, Vec::new());

    assert!(matches!(
        filter::add(&pool, 1, 10, "bad", BY).await,
        Err(CountingError::FilterExists)
    ));
    assert!(matches!(
        filter::add(&pool, 1, 10, "(", BY).await,
        Err(CountingError::InvalidFilter(PatternError::Invalid))
    ));
    assert!(matches!(
        filter::add(&pool, 2, 10, "x", BY).await,
        Err(CountingError::NotCountingChannel)
    ));
    assert!(!filter::remove(&pool, 2, 10, first.id, BY).await?);
    assert!(!filter::remove(&pool, 1, 11, first.id, BY).await?);
    assert!(filter::remove(&pool, 1, 10, first.id, BY).await?);
    assert!(!filter::remove(&pool, 1, 10, first.id, BY).await?);
    assert_eq!(filter::list(&pool, 1, 10).await?.len(), 1);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn filters_stop_at_ten(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    for n in 0..10 {
        filter::add(&pool, 1, 10, &format!("f{n}"), BY).await?;
    }
    assert!(matches!(
        filter::add(&pool, 1, 10, "extra", BY).await,
        Err(CountingError::FilterLimit)
    ));
    assert!(matches!(
        filter::add(&pool, 1, 10, "f3", BY).await,
        Err(CountingError::FilterExists)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn filter_cache_loads_and_invalidates(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let cache = filter::FilterCache::new();
    assert!(cache.get(&pool, 10).await?.is_empty());
    filter::add(&pool, 1, 10, "^x", BY).await?;
    assert!(cache.get(&pool, 10).await?.is_empty());
    cache.invalidate(10).await;
    let patterns = cache.get(&pool, 10).await?;
    assert!(patterns.iter().any(|p| p.is_match("xyz")));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn regex_and_set_count_rules_round_trip(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    let regex = Trigger::Regex(Pattern::new("(?i)^nice")?);
    automation_store::add_rule(
        &pool,
        1,
        10,
        &regex,
        &Action::AddRole(5),
        PRO_RULES,
        BY,
    )
    .await?;
    automation_store::add_rule(
        &pool,
        1,
        10,
        &Trigger::At(1000),
        &Action::SetCount(0),
        PRO_RULES,
        BY,
    )
    .await?;
    let rules = automation_store::list_rules(&pool, 1, 10).await?;
    assert_eq!(rules.len(), 2);
    assert_eq!(rules.first().map(|r| &r.trigger), Some(&regex));
    assert_eq!(rules.first().map(|r| &r.action), Some(&Action::AddRole(5)));
    assert_eq!(rules.get(1).map(|r| &r.action), Some(&Action::SetCount(0)));
    assert_eq!(rules.get(1).map(|r| &r.trigger), Some(&Trigger::At(1000)));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_count_if_checks_the_guard(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    for n in 1..=5 {
        count(&pool, 10, 100 + n, n, n).await?;
    }
    let runs = |pool: &PgPool| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar!(
                "SELECT COUNT(*) FROM counting_runs WHERE channel_id = 10"
            )
            .fetch_one(&pool)
            .await
        }
    };
    let before = runs(&pool).await?;

    assert!(store::set_count_if(&pool, 1, 10, 4, 4, 100).await?.is_none());
    assert!(store::set_count_if(&pool, 1, 10, 5, 4, 100).await?.is_none());
    assert!(store::set_count_if(&pool, 1, 10, 5, 5, 5).await?.is_none());
    let row = store::channel(&pool, 10).await?.ok_or("missing")?;
    assert_eq!((row.state.idx, row.state.current), (5, 5));
    assert_eq!(runs(&pool).await?, before);

    let moved =
        store::set_count_if(&pool, 1, 10, 5, 5, 100).await?.ok_or("moved")?;
    assert_eq!((moved.state.idx, moved.state.current), (100, 100));
    assert_eq!(runs(&pool).await?, before.map(|n| n + 1));

    assert!(matches!(
        store::set_count_if(&pool, 2, 10, 100, 100, 7).await,
        Err(CountingError::NotCountingChannel)
    ));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn new_systems_pass_the_database_check(pool: PgPool) -> TestResult {
    setup(&pool, 1, 10).await?;
    for system in [NumberSystem::Tenths, NumberSystem::Time, NumberSystem::Base64] {
        let row = store::set_mode(&pool, 1, 10, Some(system), None, BY).await?;
        assert_eq!(row.system, system);
        let config = settings::load(&pool, 10).await?.ok_or("config")?;
        assert_eq!(config.system, system);
    }
    Ok(())
}

#[test]
fn unknown_systems_have_no_config() {
    let row = |system: &str| ConfigRow {
        channel_id: 1,
        guild_id: 1,
        consecutive: 1,
        talking: false,
        ignore_bots: true,
        math: true,
        fail_role_id: None,
        fail_role_secs: 0,
        system: system.to_owned(),
        sequence: "step".to_owned(),
        start: 1,
        step: 1,
        delete_wrong: false,
        cooldown_secs: 0,
        fail_action: "reset".to_owned(),
        checkpoint_every: 0,
        bypass_role_ids: Vec::new(),
        webhook: false,
        render_math: false,
        goal: None,
        topic: false,
        easter_eggs: false,
        last_counter_role_id: None,
        ruiner_role_id: None,
        timeout_role_id: None,
        timeout_fails: 3,
        timeout_window_secs: 3600,
        timeout_secs: 3600,
        global_listed: false,
    };
    assert!(config_of(row("nope")).is_none());
    assert_eq!(
        config_of(row("tenths")).map(|config| config.system),
        Some(NumberSystem::Tenths)
    );
}

async fn register_app(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES (7001, 'zayden', 'default', 7001, 'zayden')"
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn queued(pool: &PgPool) -> sqlx::Result<Vec<ActivityEvent>> {
    let payloads = sqlx::query_scalar!(
        "SELECT payload FROM scheduled_tasks WHERE kind = 'activity' ORDER BY id"
    )
    .fetch_all(pool)
    .await?;
    payloads
        .into_iter()
        .map(|payload| {
            serde_json::from_value(payload)
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))
        })
        .collect()
}

/// The ledger rows as `(stat, channel, user, value)`.
async fn ledger(pool: &PgPool) -> sqlx::Result<Vec<(String, i64, i64, i64)>> {
    let rows = sqlx::query!(
        "SELECT stat, channel_id, user_id, value FROM activity_days ORDER BY user_id, stat"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.stat, row.channel_id, row.user_id, row.value))
        .collect())
}

fn counted_once(user: i64) -> [(String, i64, i64, i64); 2] {
    ["counting.counts", "counting.ranked"].map(|stat| (stat.to_owned(), 10, user, 1))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_count_is_totalled_and_queued_once(pool: PgPool) -> TestResult {
    register_app(&pool).await?;
    setup(&pool, 1, 10).await?;

    let applied = count(&pool, 10, 5, 101, 1).await?;
    assert!(matches!(applied.verdict, Verdict::Counted { .. }));
    let again = count(&pool, 10, 5, 101, 1).await?;
    assert!(!matches!(again.verdict, Verdict::Counted { .. }), "{again:?}");

    assert_eq!(correct_of(&pool, 10, 5).await?, 1);
    assert_eq!(ledger(&pool).await?, counted_once(5));
    let events = queued(&pool).await?;
    let [event] = &events[..] else { panic!("one event, got {events:?}") };
    assert_eq!((event.guild.get(), event.user.get()), (1, 5));
    assert_eq!(event.channel.map(GenericChannelId::get), Some(10));
    assert_eq!(event.key, "count:101");
    assert_eq!(event.kind, Activity::Counted);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_bot_moves_the_totals_and_queues_nothing(pool: PgPool) -> TestResult {
    register_app(&pool).await?;
    setup(&pool, 1, 10).await?;

    let sub = Submission { bot: true, ..decimal(5, 101, 1) };
    let applied = store::apply(&pool, 10, sub).await?;

    assert!(matches!(
        applied,
        Some(Applied { verdict: Verdict::Counted { .. }, .. })
    ));
    assert_eq!(correct_of(&pool, 10, 5).await?, 1);
    assert_eq!(ledger(&pool).await?, counted_once(5));
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_wrong_number_queues_nothing(pool: PgPool) -> TestResult {
    register_app(&pool).await?;
    setup(&pool, 1, 10).await?;

    let applied = count(&pool, 10, 5, 101, 7).await?;

    assert!(!matches!(applied.verdict, Verdict::Counted { .. }), "{applied:?}");
    assert_eq!(ledger(&pool).await?, []);
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}
