mod caps;

use contracts::{Activity, ActivityEvent};
use jiff::{SignedDuration, Timestamp};
use party::Trivia;
use party::trivia::store::{self, NewSession};
use party::trivia::{Grader, Question, Response};
use serenity::all::GenericChannelId;
use sqlx::PgPool;
use zayden_app::applications::Slot;

async fn register_app(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES (2, 'maria', 'default', 2, 'maria')"
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn queued(pool: &PgPool) -> sqlx::Result<Vec<ActivityEvent>> {
    let payloads = sqlx::query_scalar!(
        "SELECT payload FROM scheduled_tasks WHERE kind = 'activity'
        ORDER BY payload ->> 'user'"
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

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn each_member_who_scored_is_counted_and_queued_once(pool: PgPool) {
    register_app(&pool).await.unwrap();

    let new = NewSession {
        guild_id: 1,
        slot: Slot::Maria,
        application_id: 2,
        channel_id: 3,
        host_id: 4,
        reveal_secs: 30,
        source: "party",
    };
    let session = store::create_session(&pool, new).await.unwrap();
    let question = Question {
        prompt_id: None,
        source_key: None,
        body: "q".to_owned(),
        format: Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned()],
            answer: 0,
        },
    };
    let now = Timestamp::now();
    let deadline = now + SignedDuration::from_hours(1);
    let round = store::start_round(&pool, session, 1, &question, deadline)
        .await
        .unwrap()
        .unwrap();
    for user in [10, 11, 12] {
        store::answer(&pool, &round, user, &Response::Choice(0), now).await.unwrap();
    }
    let verdicts = [(10, true), (11, false), (12, true)];
    store::set_verdicts(&pool, round.id, Grader::Auto, &verdicts).await.unwrap();
    store::claim_reveal(&pool, round.id).await.unwrap();

    for expected in [vec![10, 12], Vec::new()] {
        let scored =
            store::score_round(&pool, &caps::caps(&pool), round.id).await.unwrap();
        assert_eq!(scored, expected);
    }

    let stats = sqlx::query!(
        "SELECT user_id, value FROM stat_values
        WHERE stat = 'party.trivia' AND period = 'all' ORDER BY user_id"
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let stats: Vec<_> = stats.iter().map(|row| (row.user_id, row.value)).collect();
    assert_eq!(stats, [(10, 1), (12, 1)]);

    let events = queued(&pool).await.unwrap();
    let users: Vec<_> = events.iter().map(|ev| ev.user.get()).collect();
    assert_eq!(users, [10, 12]);
    for ev in &events {
        assert_eq!(ev.guild.get(), 1);
        assert_eq!(ev.slot, Slot::Maria);
        assert_eq!(ev.key, format!("trivia:{}", round.id));
        assert_eq!(ev.kind, Activity::AnswerCorrect);
        assert_eq!(ev.channel.map(GenericChannelId::get), Some(3));
        assert!(ev.announce);
    }
}
