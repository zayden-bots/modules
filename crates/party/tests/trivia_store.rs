mod caps;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use contracts::{ContractError, StatChange, StatListener};
use jiff::{SignedDuration, Timestamp};
use party::tasks::{self, TRIVIA_SCORE};
use party::trivia::store::{NewSession, ReviewPost};
use party::trivia::{Grader, Question, Response, Round, Verdict, score, store};
use party::{PartyError, RoundError, Trivia};
use serenity::all::GuildId;
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_core::CapabilityBuilder;

const fn new_session(guild_id: i64, slot: Slot) -> NewSession<'static> {
    NewSession {
        guild_id,
        slot,
        application_id: 2,
        channel_id: 3,
        host_id: 4,
        reveal_secs: 30,
        source: "party",
    }
}

fn question() -> Question {
    Question {
        prompt_id: None,
        source_key: None,
        body: "q".to_owned(),
        format: Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned()],
            answer: 0,
        },
    }
}

async fn open_round(pool: &PgPool) -> party::Result<(i64, Round)> {
    let session = store::create_session(pool, new_session(1, Slot::Zayden)).await?;
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let round = store::start_round(pool, session, 1, &question(), deadline)
        .await?
        .ok_or(PartyError::NotFound)?;
    Ok((session, round))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn awaiting_review_skips_recent_and_posted_answers(pool: PgPool) {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES (2, 'zayden', 'default', 2, 'z')"
    )
    .execute(&pool)
    .await
    .unwrap();
    let session =
        store::create_session(&pool, new_session(1, Slot::Zayden)).await.unwrap();
    let open = Question {
        prompt_id: None,
        source_key: None,
        body: "q".to_owned(),
        format: Trivia::Open { accepted: vec!["x".to_owned()] },
    };
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let round = store::start_round(&pool, session, 1, &open, deadline)
        .await
        .unwrap()
        .unwrap();
    let now = Timestamp::now();
    store::answer(&pool, &round, 10, &Response::Text("y".to_owned()), now)
        .await
        .unwrap();
    store::answer(&pool, &round, 11, &Response::Text("z".to_owned()), now)
        .await
        .unwrap();

    assert_eq!(store::awaiting_review(&pool, round.id).await.unwrap(), vec![]);
    assert_eq!(
        store::rounds_awaiting_review(&pool, Slot::Zayden, 2).await.unwrap().len(),
        0
    );

    sqlx::query!(
        "UPDATE party_trivia_answers SET answered_at = now() - interval '5 minutes' WHERE round_id = $1",
        round.id
    )
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(store::awaiting_review(&pool, round.id).await.unwrap(), vec![
        (10, "y".to_owned()),
        (11, "z".to_owned())
    ]);
    let rounds =
        store::rounds_awaiting_review(&pool, Slot::Zayden, 2).await.unwrap();
    assert_eq!(rounds.len(), 1);
    assert_eq!(rounds[0].id, round.id);

    store::set_review_post(&pool, round.id, &[10], 77, 88).await.unwrap();
    assert_eq!(store::awaiting_review(&pool, round.id).await.unwrap(), vec![(
        11,
        "z".to_owned()
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn answering_twice_is_rejected(pool: PgPool) {
    let (_, round) = open_round(&pool).await.unwrap();
    let now = Timestamp::now();
    store::answer(&pool, &round, 7, &Response::Choice(0), now).await.unwrap();

    let again = store::answer(&pool, &round, 7, &Response::Choice(1), now).await;
    assert!(matches!(again, Err(PartyError::Round(RoundError::AlreadyAnswered))));
    assert_eq!(store::answer_count(&pool, round.id).await.unwrap(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn answering_after_reveal_is_rejected(pool: PgPool) {
    let (_, round) = open_round(&pool).await.unwrap();
    assert!(store::claim_reveal(&pool, round.id).await.unwrap());

    let late =
        store::answer(&pool, &round, 7, &Response::Choice(0), Timestamp::now())
            .await;
    assert!(matches!(late, Err(PartyError::Round(RoundError::Ended))));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn claim_reveal_succeeds_once(pool: PgPool) {
    let (_, round) = open_round(&pool).await.unwrap();
    assert!(store::claim_reveal(&pool, round.id).await.unwrap());
    assert!(!store::claim_reveal(&pool, round.id).await.unwrap());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn duplicate_round_number_returns_none(pool: PgPool) {
    let (session, _) = open_round(&pool).await.unwrap();
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let again =
        store::start_round(&pool, session, 1, &question(), deadline).await.unwrap();
    assert!(again.is_none());
    assert!(store::round_by_no(&pool, session, 1).await.unwrap().is_some());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_verdicts_only_touches_pending_rows(pool: PgPool) {
    let (_, round) = open_round(&pool).await.unwrap();
    let now = Timestamp::now();
    for user in [1, 2, 3] {
        store::answer(&pool, &round, user, &Response::Choice(0), now).await.unwrap();
    }

    let first =
        store::set_verdicts(&pool, round.id, Grader::Auto, &[(1, true), (2, false)])
            .await
            .unwrap();
    assert_eq!(first, (2, vec![1]));

    let second = store::set_verdicts(&pool, round.id, Grader::Staff, &[
        (1, false),
        (3, true),
    ])
    .await
    .unwrap();
    assert_eq!(second, (1, vec![3]));

    let answers = store::answers(&pool, round.id).await.unwrap();
    let verdict =
        |user| answers.iter().find(|answer| answer.user_id == user).unwrap().verdict;
    assert_eq!(verdict(1), Verdict::Correct);
    assert_eq!(verdict(2), Verdict::Incorrect);
    assert_eq!(verdict(3), Verdict::Correct);

    let none = store::set_verdicts(&pool, round.id, Grader::Auto, &[]).await;
    assert_eq!(none.unwrap(), (0, Vec::<i64>::new()));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn one_off_rounds_count_everywhere(pool: PgPool) {
    let (session, round) = open_round(&pool).await.unwrap();
    store::answer(&pool, &round, 5, &Response::Choice(0), Timestamp::now())
        .await
        .unwrap();
    store::set_verdicts(&pool, round.id, Grader::Auto, &[(5, true)]).await.unwrap();
    store::claim_reveal(&pool, round.id).await.unwrap();

    assert_eq!(store::session_scores(&pool, session, 10).await.unwrap(), vec![(
        5, 1
    )]);
    let caps = caps::caps(&pool);
    assert_eq!(store::score_round(&pool, &caps, round.id).await.unwrap(), [5]);
    assert_eq!(total(&pool, 5).await.unwrap(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn host_cannot_answer_a_one_off_round(pool: PgPool) {
    let (_, round) = open_round(&pool).await.unwrap();
    let rejected =
        store::answer(&pool, &round, 4, &Response::Choice(0), Timestamp::now())
            .await;
    assert!(matches!(
        rejected,
        Err(PartyError::Round(RoundError::HostCannotAnswer))
    ));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn session_scores_count_revealed_rounds_only(pool: PgPool) {
    let (session, first) = open_round(&pool).await.unwrap();
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let second = store::start_round(&pool, session, 2, &question(), deadline)
        .await
        .unwrap()
        .unwrap();
    let now = Timestamp::now();

    for round in [&first, &second] {
        store::answer(&pool, round, 5, &Response::Choice(0), now).await.unwrap();
        store::set_verdicts(&pool, round.id, Grader::Auto, &[(5, true)])
            .await
            .unwrap();
    }
    let before = store::session_scores(&pool, session, 10).await.unwrap();
    assert_eq!(before, Vec::new());

    store::claim_reveal(&pool, first.id).await.unwrap();
    assert_eq!(store::session_scores(&pool, session, 10).await.unwrap(), vec![(
        5, 1
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn has_answered_tracks_the_answer(pool: PgPool) {
    let (_, round) = open_round(&pool).await.unwrap();
    assert!(!store::has_answered(&pool, round.id, 10).await.unwrap());
    store::answer(&pool, &round, 10, &Response::Choice(0), Timestamp::now())
        .await
        .unwrap();
    assert!(store::has_answered(&pool, round.id, 10).await.unwrap());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn review_posts_round_trip(pool: PgPool) {
    let session =
        store::create_session(&pool, new_session(1, Slot::Zayden)).await.unwrap();
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let question = Question {
        prompt_id: None,
        source_key: None,
        body: "q".to_owned(),
        format: Trivia::Open { accepted: vec!["x".to_owned()] },
    };
    let round = store::start_round(&pool, session, 1, &question, deadline)
        .await
        .unwrap()
        .unwrap();
    store::answer(
        &pool,
        &round,
        10,
        &Response::Text("y".to_owned()),
        Timestamp::now(),
    )
    .await
    .unwrap();

    assert_eq!(store::unposted(&pool, round.id).await.unwrap(), vec![10]);
    store::set_review_post(&pool, round.id, &[10], 77, 88).await.unwrap();
    assert_eq!(store::unposted(&pool, round.id).await.unwrap(), Vec::<i64>::new());
    assert_eq!(store::review_posts(&pool, round.id, &[10]).await.unwrap(), vec![
        ReviewPost {
            user_id: 10,
            channel_id: 77,
            message_id: 88,
            text: "y".to_owned()
        }
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn open_round_without_accepted_answers_round_trips(pool: PgPool) {
    let session =
        store::create_session(&pool, new_session(1, Slot::Zayden)).await.unwrap();
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let question = Question {
        prompt_id: None,
        source_key: None,
        body: "q".to_owned(),
        format: Trivia::Open { accepted: Vec::new() },
    };
    let round = store::start_round(&pool, session, 1, &question, deadline)
        .await
        .unwrap()
        .unwrap();
    let stored = store::round(&pool, round.id).await.unwrap().unwrap();
    assert_eq!(stored.question.format, Trivia::Open { accepted: Vec::new() });
}

/// Every user answers `round`, and is graded as given.
async fn graded(
    pool: &PgPool,
    round: &Round,
    verdicts: &[(i64, bool)],
) -> party::Result<()> {
    for &(user, _) in verdicts {
        store::answer(pool, round, user, &Response::Choice(0), Timestamp::now())
            .await?;
    }
    store::set_verdicts(pool, round.id, Grader::Auto, verdicts).await?;
    Ok(())
}

/// The member's all-time trivia stat in guild 1.
async fn total(pool: &PgPool, user: i64) -> sqlx::Result<i64> {
    let mut conn = pool.acquire().await?;
    zayden_app::stats::total(&mut conn, Slot::Zayden, 1, "party.trivia", user).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_round_is_scored_only_once_revealed(pool: PgPool) {
    let caps = caps::caps(&pool);
    let (_, round) = open_round(&pool).await.unwrap();
    graded(&pool, &round, &[(10, true), (11, true), (12, false)]).await.unwrap();

    let scored = store::score_round(&pool, &caps, round.id).await.unwrap();
    assert_eq!(scored, Vec::<i64>::new());
    assert_eq!(total(&pool, 10).await.unwrap(), 0);

    store::claim_reveal(&pool, round.id).await.unwrap();
    let scored = store::score_round(&pool, &caps, round.id).await.unwrap();
    assert_eq!(scored, [10, 11]);
    let again = store::score_round(&pool, &caps, round.id).await.unwrap();
    assert_eq!(again, Vec::<i64>::new());

    for (user, points) in [(10, 1), (11, 1), (12, 0)] {
        assert_eq!(total(&pool, user).await.unwrap(), points, "{user}");
    }
}

/// Keeps the scoring transaction open, so a concurrent call overlaps it.
#[derive(Default)]
struct Slow {
    calls: AtomicUsize,
}

#[async_trait]
impl StatListener for Slow {
    async fn watches(&self, _slot: Slot, _guild: GuildId, _stat: &str) -> bool {
        true
    }

    async fn on_stat(
        &self,
        conn: &mut PgConnection,
        _ev: &StatChange,
    ) -> Result<(), ContractError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        sqlx::query_scalar!(r#"SELECT pg_sleep(0.2)::text AS "slept""#)
            .fetch_one(conn)
            .await?;
        Ok(())
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn concurrent_calls_score_a_round_once(pool: PgPool) {
    let slow = Arc::new(Slow::default());
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn StatListener>("slow", Arc::<Slow>::clone(&slow));
    let caps = builder.build(caps::app(&pool));
    let (_, round) = open_round(&pool).await.unwrap();
    graded(&pool, &round, &[(10, true), (11, true)]).await.unwrap();
    store::claim_reveal(&pool, round.id).await.unwrap();

    let (first, second) = tokio::join!(
        store::score_round(&pool, &caps, round.id),
        store::score_round(&pool, &caps, round.id)
    );
    let mut counted = [first.unwrap(), second.unwrap()];
    counted.sort_unstable();

    assert_eq!(counted, [vec![], vec![10, 11]]);
    assert_eq!(slow.calls.load(Ordering::SeqCst), 2);
    for user in [10, 11] {
        assert_eq!(total(&pool, user).await.unwrap(), 1, "{user}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_late_staff_mark_is_counted_by_the_next_call(pool: PgPool) {
    let caps = caps::caps(&pool);
    let (_, round) = open_round(&pool).await.unwrap();
    graded(&pool, &round, &[(10, true)]).await.unwrap();
    store::answer(&pool, &round, 11, &Response::Choice(0), Timestamp::now())
        .await
        .unwrap();
    store::claim_reveal(&pool, round.id).await.unwrap();
    assert_eq!(store::score_round(&pool, &caps, round.id).await.unwrap(), [10]);

    store::set_verdicts(&pool, round.id, Grader::Staff, &[(11, true)])
        .await
        .unwrap();
    assert_eq!(total(&pool, 11).await.unwrap(), 0);

    assert_eq!(store::score_round(&pool, &caps, round.id).await.unwrap(), [11]);
    for user in [10, 11] {
        assert_eq!(total(&pool, user).await.unwrap(), 1, "{user}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn incorrect_and_pending_answers_never_count(pool: PgPool) {
    let caps = caps::caps(&pool);
    let (_, round) = open_round(&pool).await.unwrap();
    graded(&pool, &round, &[(10, false)]).await.unwrap();
    store::answer(&pool, &round, 11, &Response::Choice(0), Timestamp::now())
        .await
        .unwrap();
    store::claim_reveal(&pool, round.id).await.unwrap();

    let scored = store::score_round(&pool, &caps, round.id).await.unwrap();
    assert_eq!(scored, Vec::<i64>::new());
    let rows = sqlx::query_scalar!(r#"SELECT count(*) AS "rows!" FROM stat_values"#)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

/// Guild 1 is served by the default app 2, guild 5 by the custom app 200.
async fn two_applications(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES (2, 'zayden', 'default', 2, 'z'), (3, 'maria', 'default', 3, 'm')"
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO applications
            (application_id, slot, kind, bot_user_id, name, public_key,
            token_ct, token_nonce, key_id, registered_by)
        VALUES (200, 'zayden', 'custom', 200, 'custom', 'pk', '\\x01', '\\x02', 1, 1)"
    )
    .execute(pool)
    .await?;
    sqlx::query!("INSERT INTO guilds (id) VALUES (5)").execute(pool).await?;
    sqlx::query!(
        "INSERT INTO application_guilds (guild_id, slot, application_id, attached_by)
        VALUES (5, 'zayden', 200, 1)"
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO guild_presence (guild_id, application_id) VALUES (5, 200)"
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO entitlements (provider, external_id, scope_type, scope_id, tier)
        VALUES ('test', 'e1', 'guild', 5, 'ultra')"
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// A round in which user 10 is graded as `correct`.
async fn round_in(
    pool: &PgPool,
    guild: i64,
    slot: Slot,
    correct: bool,
    revealed: bool,
) -> party::Result<i64> {
    let session = store::create_session(pool, new_session(guild, slot)).await?;
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let round = store::start_round(pool, session, 1, &question(), deadline)
        .await?
        .ok_or(PartyError::NotFound)?;
    graded(pool, &round, &[(10, correct)]).await?;
    if revealed {
        store::claim_reveal(pool, round.id).await?;
    }
    Ok(round.id)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_sweep_finds_served_revealed_unscored_rounds(pool: PgPool) {
    two_applications(&pool).await.unwrap();
    let zayden = Slot::Zayden;
    let waiting = round_in(&pool, 1, zayden, true, true).await.unwrap();
    round_in(&pool, 1, zayden, true, false).await.unwrap();
    round_in(&pool, 1, zayden, false, true).await.unwrap();
    let scored = round_in(&pool, 1, zayden, true, true).await.unwrap();
    store::score_round(&pool, &caps::caps(&pool), scored).await.unwrap();
    let custom = round_in(&pool, 5, zayden, true, true).await.unwrap();
    let maria = round_in(&pool, 1, Slot::Maria, true, true).await.unwrap();

    for (slot, application, rounds) in
        [(zayden, 2, [waiting]), (zayden, 200, [custom]), (Slot::Maria, 3, [maria])]
    {
        let found = score::unscored_rounds(&pool, slot, application).await.unwrap();
        assert_eq!(found, rounds, "{application}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_round_is_queued_for_scoring_once(pool: PgPool) {
    tasks::ensure_trivia_scores(&pool, 2, &[7, 8]).await.unwrap();
    tasks::ensure_trivia_scores(&pool, 2, &[8]).await.unwrap();

    let queued =
        sqlx::query!("SELECT kind, key, payload FROM scheduled_tasks ORDER BY key")
            .fetch_all(&pool)
            .await
            .unwrap();
    let queued: Vec<_> = queued
        .into_iter()
        .map(|task| (task.kind, task.key, task.payload["round_id"].as_i64()))
        .collect();
    let expected = [7, 8].map(|round| {
        (TRIVIA_SCORE.to_owned(), format!("{TRIVIA_SCORE}:{round}"), Some(round))
    });
    assert_eq!(queued, expected);
}
