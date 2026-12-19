use jiff::{SignedDuration, Timestamp};
use party::trivia::store::ReviewPost;
use party::trivia::{
    Grader,
    Question,
    Response,
    Round,
    Verdict,
    leaderboard,
    store,
};
use party::{PartyError, RoundError, Trivia};
use sqlx::PgPool;
use zayden_app::applications::Slot;

fn question() -> Question {
    Question {
        prompt_id: None,
        body: "q".to_owned(),
        format: Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned()],
            answer: 0,
        },
    }
}

async fn open_round(pool: &PgPool) -> party::Result<(i64, Round)> {
    let session = store::create_session(pool, 1, Slot::Zayden, 2, 3, 4, 30).await?;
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
        store::create_session(&pool, 1, Slot::Zayden, 2, 3, 4, 30).await.unwrap();
    let open = Question {
        prompt_id: None,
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
    let page =
        leaderboard::page(&pool, 1, Slot::Zayden, None, None, 0).await.unwrap();
    assert_eq!(
        page.entries.iter().map(|e| (e.user_id, e.points)).collect::<Vec<_>>(),
        vec![(5, 1)]
    );
    assert_eq!(leaderboard::points(&pool, 1, Slot::Zayden, 5).await.unwrap(), 1);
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
        store::create_session(&pool, 1, Slot::Zayden, 2, 3, 4, 30).await.unwrap();
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let question = Question {
        prompt_id: None,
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
        store::create_session(&pool, 1, Slot::Zayden, 2, 3, 4, 30).await.unwrap();
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let question = Question {
        prompt_id: None,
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
