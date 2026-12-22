use jiff::{SignedDuration, Timestamp};
use punishment::PunishmentError;
use punishment::lines::Verdict;
use punishment::store::{self, Attempt, NewLines, Outcome, Recorded};
use sqlx::PgPool;
use zayden_app::applications::Slot;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const GUILD: i64 = 1;
const APP: i64 = 300;
const USER: i64 = 7;
const ISSUER: i64 = 8;
const THREAD: i64 = 50;
const SLOT: Slot = Slot::Maria;
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

/// A message id for a moment `secs` from now.
fn message(secs: i64) -> i64 {
    let at = Timestamp::now() + SignedDuration::from_secs(secs);
    (at.as_millisecond() - DISCORD_EPOCH_MS) << 22
}

fn new_lines(times: i32, due_in: SignedDuration) -> NewLines<'static> {
    NewLines {
        slot: SLOT,
        guild_id: GUILD,
        user_id: USER,
        issuer_id: ISSUER,
        line: "I will behave",
        times,
        reason: Some("being a brat"),
        due_at: Timestamp::now() + due_in,
    }
}

async fn start(pool: &PgPool, times: i32) -> TestResult<i64> {
    let lines = new_lines(times, SignedDuration::from_hours(1));
    let id = store::create(pool, &lines).await?;
    store::set_thread(pool, id, THREAD).await?;
    Ok(id)
}

async fn send(
    pool: &PgPool,
    message_id: i64,
    text: &str,
    pasted: bool,
) -> punishment::Result<Option<Recorded>> {
    let attempt =
        Attempt { thread_id: THREAD, user_id: USER, message_id, text, pasted };
    store::record(pool, &attempt).await
}

async fn serve(pool: &PgPool) -> TestResult {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES ($1, 'maria', 'default', $1, 'm')",
        APP
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn make_overdue(pool: &PgPool, id: i64) -> TestResult {
    sqlx::query!(
        "UPDATE punishments SET due_at = now() - interval '1 minute' WHERE id = $1",
        id
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_member_has_one_punishment_at_a_time(pool: PgPool) {
    let id = start(&pool, 5).await.unwrap();

    let again =
        store::create(&pool, &new_lines(5, SignedDuration::from_hours(1))).await;
    assert!(matches!(again, Err(PunishmentError::AlreadyActive)));

    assert!(store::cancel(&pool, id, false).await.unwrap());
    assert!(!store::cancel(&pool, id, false).await.unwrap());
    store::create(&pool, &new_lines(5, SignedDuration::from_hours(1)))
        .await
        .unwrap();
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn lines_count_up_and_finish(pool: PgPool) {
    serve(&pool).await.unwrap();
    let id = start(&pool, 2).await.unwrap();

    let first = send(&pool, message(10), "1. I will behave", true).await.unwrap();
    assert_eq!(
        first,
        Some(Recorded { id, verdict: Verdict::Counted, done: 1, target: 2 })
    );
    let last = send(&pool, message(20), "2. I will behave", false).await.unwrap();
    assert!(last.unwrap().is_finished());

    assert!(
        send(&pool, message(30), "3. I will behave", false).await.unwrap().is_none()
    );
    assert!(store::active_threads(&pool, GUILD, SLOT).await.unwrap().is_empty());

    let reports = store::claim_reports(&pool, SLOT, APP, Some(id)).await.unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].outcome, Outcome::Completed);
    assert_eq!((reports[0].done, reports[0].pasted), (2, 1));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_mistake_does_not_move_the_count(pool: PgPool) {
    let id = start(&pool, 5).await.unwrap();
    send(&pool, message(10), "1. I will behave", false).await.unwrap();

    for (text, verdict) in [
        ("3. I will behave", Verdict::WrongNumber),
        ("2. I wil behave", Verdict::WrongText),
    ] {
        let recorded = send(&pool, message(20), text, false).await.unwrap().unwrap();
        assert_eq!((recorded.verdict, recorded.done), (verdict, 1));
    }
    assert!(send(&pool, message(20), "ow", false).await.unwrap().is_none());

    let saved = store::get(&pool, id).await.unwrap().unwrap();
    assert_eq!(saved.done, 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pace_is_measured_from_the_last_counted_line(pool: PgPool) {
    start(&pool, 5).await.unwrap();
    let first = message(10);
    send(&pool, first, "1. I will behave", false).await.unwrap();

    let after = |ms: i64| first + (ms << 22);
    let hasty =
        send(&pool, after(500), "2. I will behave", false).await.unwrap().unwrap();
    assert_eq!(hasty.verdict, Verdict::TooFast);

    let steady =
        send(&pool, after(2000), "2. I will behave", false).await.unwrap().unwrap();
    assert_eq!((steady.verdict, steady.done), (Verdict::Counted, 2));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_message_delivered_twice_counts_once(pool: PgPool) {
    let id = start(&pool, 5).await.unwrap();
    let once = message(10);

    let (a, b) = tokio::join!(
        send(&pool, once, "1. I will behave", false),
        send(&pool, once, "1. I will behave", false),
    );

    assert_eq!([a.unwrap(), b.unwrap()].iter().flatten().count(), 1);
    assert_eq!(store::get(&pool, id).await.unwrap().unwrap().done, 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_the_member_in_their_own_thread_is_counted(pool: PgPool) {
    start(&pool, 5).await.unwrap();
    let text = "1. I will behave";
    let attempt = |thread_id, user_id| Attempt {
        thread_id,
        user_id,
        message_id: message(10),
        text,
        pasted: false,
    };

    let issuer = store::record(&pool, &attempt(THREAD, ISSUER)).await.unwrap();
    let elsewhere = store::record(&pool, &attempt(51, USER)).await.unwrap();

    assert!(issuer.is_none());
    assert!(elsewhere.is_none());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_missed_deadline_is_reported_until_it_gets_through(pool: PgPool) {
    serve(&pool).await.unwrap();
    let id = start(&pool, 5).await.unwrap();
    send(&pool, message(10), "1. I will behave", false).await.unwrap();
    assert_eq!(store::expire_due(&pool, SLOT, APP).await.unwrap().len(), 0);

    make_overdue(&pool, id).await.unwrap();
    assert_eq!(store::expire_due(&pool, SLOT, APP).await.unwrap(), [GUILD]);
    assert_eq!(store::expire_due(&pool, SLOT, APP).await.unwrap().len(), 0);

    let reports = store::claim_reports(&pool, SLOT, APP, None).await.unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].outcome, Outcome::Missed);
    assert_eq!((reports[0].done, reports[0].issuer_id), (1, ISSUER));

    let leased = store::claim_reports(&pool, SLOT, APP, None).await.unwrap();
    assert_eq!(leased.len(), 0);

    sqlx::query!("UPDATE punishments SET report_at = now() WHERE id = $1", id)
        .execute(&pool)
        .await
        .unwrap();
    let retried = store::claim_reports(&pool, SLOT, APP, None).await.unwrap();
    assert_eq!(retried.len(), 1);

    store::finish_report(&pool, id).await.unwrap();
    let owed = sqlx::query_scalar!(
        "SELECT count(*) FROM punishments WHERE report_at IS NOT NULL"
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owed, Some(0));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_sweep_leaves_other_bots_and_disabled_servers_alone(pool: PgPool) {
    serve(&pool).await.unwrap();
    let id = start(&pool, 5).await.unwrap();
    make_overdue(&pool, id).await.unwrap();

    assert_eq!(store::expire_due(&pool, SLOT, APP + 1).await.unwrap().len(), 0);
    assert_eq!(store::expire_due(&pool, Slot::Zayden, APP).await.unwrap().len(), 0);

    sqlx::query!(
        "INSERT INTO guild_slot_modules (guild_id, slot, module, enabled)
        VALUES ($1, 'maria', 'punishment', FALSE)",
        GUILD
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(store::expire_due(&pool, SLOT, APP).await.unwrap().len(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_issuer_hears_about_a_cancellation_only_if_asked_to(pool: PgPool) {
    serve(&pool).await.unwrap();

    for (report, expected) in [(false, 0), (true, 1)] {
        let id = start(&pool, 5).await.unwrap();
        assert!(store::cancel(&pool, id, report).await.unwrap());

        let reports =
            store::claim_reports(&pool, SLOT, APP, Some(id)).await.unwrap();
        assert_eq!(reports.len(), expected);
        assert!(reports.iter().all(|r| r.outcome == Outcome::Cancelled));
        store::discard(&pool, id).await.unwrap();
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn deleting_the_thread_ends_it_and_tells_the_issuer(pool: PgPool) {
    serve(&pool).await.unwrap();
    start(&pool, 5).await.unwrap();

    assert!(store::cancel_thread(&pool, THREAD).await.unwrap());
    assert!(!store::cancel_thread(&pool, THREAD).await.unwrap());

    let active = store::active_for(&pool, GUILD, SLOT, USER).await.unwrap();
    assert!(active.is_none());
    let reports = store::claim_reports(&pool, SLOT, APP, None).await.unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].outcome, Outcome::Cancelled);
    assert_eq!(reports[0].thread_id, None);
}
