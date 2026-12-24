mod caps;

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use contracts::{Activity, ActivityCx, ActivityEvent, ActivitySink, ContractError};
use jiff::{SignedDuration, Timestamp};
use party::Trivia;
use party::trivia::store::{self, NewSession};
use party::trivia::{Grader, Question, Response, score};
use serenity::all::{GenericChannelId, Http};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::CapabilityBuilder;

#[derive(Default)]
struct Sink(Mutex<Vec<ActivityEvent>>);

#[async_trait]
impl ActivitySink for Sink {
    fn wants(&self, kind: Activity) -> bool {
        kind == Activity::AnswerCorrect
    }

    async fn on_activity(
        &self,
        _cx: &ActivityCx<'_>,
        ev: &ActivityEvent,
    ) -> Result<(), ContractError> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(ev.clone());
        Ok(())
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn each_member_who_scored_is_told_of_once(pool: PgPool) {
    let sink = Arc::new(Sink::default());
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn ActivitySink>("sink", Arc::<Sink>::clone(&sink));
    let app = caps::app(&pool);
    let caps = builder.build(Arc::clone(&app));
    let http = Http::without_token();
    let cx = ActivityCx { http: &http, app: &app, caps: &caps };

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

    for _ in 0..2 {
        let scored =
            store::score_round(&pool, &caps::caps(&pool), round.id).await.unwrap();
        score::emit_correct(&cx, &round, &scored).await;
    }

    let events = sink.0.lock().unwrap();
    let users: Vec<_> = events.iter().map(|ev| ev.user.get()).collect();
    assert_eq!(users, [10, 12]);
    for ev in events.iter() {
        assert_eq!(ev.guild.get(), 1);
        assert_eq!(ev.slot, Slot::Maria);
        assert_eq!(ev.key, format!("trivia:{}", round.id));
        assert_eq!(ev.channel.map(GenericChannelId::get), Some(3));
        assert!(ev.announce);
    }
}
