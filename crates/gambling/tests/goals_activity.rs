mod common;
#[path = "common/goals.rs"]
mod goals;
#[path = "common/wallet.rs"]
mod wallet;

use std::sync::Arc;

use common::{app, caps};
use contracts::{
    Activity,
    ActivityCx,
    ActivityEvent,
    ActivitySink,
    ContractError,
    Game,
};
use gambling::GamblingModule;
use goals::{balance, goal, stored};
use jiff::Timestamp;
use serenity::all::{GenericChannelId, GuildId, Http, UserId};
use sqlx::PgPool;
use wallet::{USER, raw, wallet};
use zayden_app::applications::Slot;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, Module};

const GUILD: GuildId = GuildId::new(1_001);
const APP: i64 = 7_001;
const CHANNEL: u64 = 3_001;
const NOTHING: [&str; 0] = [];
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

struct World {
    app: Arc<AppState>,
    caps: Capabilities,
    http: Http,
}

impl World {
    fn new(pool: &PgPool) -> Self {
        let app = app(pool);
        let caps = caps(&app, |builder| GamblingModule.provide(builder));
        Self { app, caps, http: Http::without_token() }
    }

    async fn send(&self, ev: &ActivityEvent) -> Result<(), ContractError> {
        let cx = ActivityCx { http: &self.http, app: &self.app, caps: &self.caps };
        let sinks = self.caps.offered::<dyn ActivitySink>();
        assert_eq!(sinks.len(), 1);
        for (_, sink) in sinks {
            if sink.wants(ev.kind) {
                sink.on_activity(&cx, ev).await?;
            }
        }
        Ok(())
    }
}

fn event(kind: Activity, key: &str) -> ActivityEvent {
    ActivityEvent {
        guild: GUILD,
        slot: Slot::Zayden,
        user: USER,
        at: Timestamp::now(),
        key: key.to_owned(),
        channel: Some(GenericChannelId::new(CHANNEL)),
        announce: true,
        kind,
    }
}

async fn receipts(pool: &PgPool) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar!(
        "SELECT key FROM activity_receipts WHERE consumer = 'goals' ORDER BY key"
    )
    .fetch_all(pool)
    .await
}

/// Titles and channels of the queued messages.
async fn queued(pool: &PgPool) -> sqlx::Result<Vec<(String, String)>> {
    let rows = sqlx::query!(
        r#"SELECT payload #>> '{message,embeds,0,description}' AS "text!",
                  payload ->> 'channel_id' AS "channel!"
        FROM scheduled_tasks
        WHERE kind = 'platform.post' AND application_id = $1
        ORDER BY id"#,
        APP
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.text, row.channel)).collect())
}

async fn register_app(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES ($1, 'zayden', 'default', $1, 'zayden')",
        APP
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn each_activity_moves_the_goals_it_fits(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    for (id, target) in
        [("win_10", 10), ("trivia", 5), ("count", 40), ("win3row", 3), ("allin", 9)]
    {
        goal(&pool, id, 0, target).await.unwrap();
    }
    let world = World::new(&pool);

    for (kind, key) in [
        (Activity::AnswerCorrect, "trivia:1"),
        (Activity::GameWon(Game::Arcade), "arcade:1"),
        (Activity::Counted, "count:1"),
        (Activity::Counted, "count:2"),
        (Activity::TicketSolved, "ticket:1"),
    ] {
        world.send(&event(kind, key)).await.unwrap();
    }

    let expected =
        [("win_10", 2), ("trivia", 1), ("count", 2), ("win3row", 0), ("allin", 0)]
            .map(|(id, progress)| (id.to_owned(), progress));
    assert_eq!(stored(&pool).await.unwrap(), expected);
    assert_eq!(receipts(&pool).await.unwrap(), [
        "arcade:1", "count:1", "count:2", "trivia:1"
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_retried_activity_pays_and_posts_once(pool: PgPool) {
    register_app(&pool).await.unwrap();
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "trivia", 2, 3).await.unwrap();
    goal(&pool, "win_10", 0, 7).await.unwrap();
    let world = World::new(&pool);
    let answer = event(Activity::AnswerCorrect, "trivia:812");

    world.send(&answer).await.unwrap();
    world.send(&answer).await.unwrap();

    assert_eq!(balance(&pool).await.unwrap(), (6_000, 0));
    assert_eq!(stored(&pool).await.unwrap(), [
        ("trivia".to_owned(), 3),
        ("win_10".to_owned(), 1)
    ]);
    assert_eq!(queued(&pool).await.unwrap(), [(
        "**Daily goal completed:** Answer 3 trivia questions\n**Reward:** 5,000 coins"
            .to_owned(),
        CHANNEL.to_string()
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_same_activity_twice_at_once_pays_once(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "count", 38, 40).await.unwrap();
    let world = World::new(&pool);
    let count = event(Activity::Counted, "count:5");

    let (one, two) = tokio::join!(world.send(&count), world.send(&count));
    one.unwrap();
    two.unwrap();

    assert_eq!(stored(&pool).await.unwrap(), [("count".to_owned(), 39)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_quiet_activity_pays_without_a_message(pool: PgPool) {
    register_app(&pool).await.unwrap();
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "count", 39, 40).await.unwrap();

    let mut count = event(Activity::Counted, "count:5");
    count.announce = false;
    World::new(&pool).send(&count).await.unwrap();

    assert_eq!(balance(&pool).await.unwrap(), (6_000, 1));
    assert_eq!(queued(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_activity_no_goal_wants_leaves_no_receipt(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    goal(&pool, "work", 1, 3).await.unwrap();

    World::new(&pool).send(&event(Activity::Counted, "count:5")).await.unwrap();

    assert_eq!(receipts(&pool).await.unwrap(), NOTHING);
    assert_eq!(stored(&pool).await.unwrap(), [("work".to_owned(), 1)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_set_drawn_for_an_activity_stays(pool: PgPool) {
    wallet(&pool, USER, 1_000).await.unwrap();
    let world = World::new(&pool);

    world.send(&event(Activity::Counted, "count:1")).await.unwrap();
    let ids = |rows: Vec<(String, i64)>| -> Vec<String> {
        rows.into_iter().map(|(id, _)| id).collect()
    };
    let first = ids(stored(&pool).await.unwrap());
    assert_eq!(first.len(), 3);

    for n in 2..6 {
        world.send(&event(Activity::Counted, &format!("count:{n}"))).await.unwrap();
    }
    assert_eq!(ids(stored(&pool).await.unwrap()), first);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn new_accounts_and_members_without_a_wallet_are_skipped(pool: PgPool) {
    let world = World::new(&pool);
    let answer = event(Activity::AnswerCorrect, "trivia:1");
    world.send(&answer).await.unwrap();

    let young = UserId::new(
        (Timestamp::now().as_millisecond() - DISCORD_EPOCH_MS).cast_unsigned() << 22,
    );
    wallet(&pool, young, 1_000).await.unwrap();
    world.send(&ActivityEvent { user: young, ..answer }).await.unwrap();

    let rows = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM gambling_goals WHERE user_id IN ($1, $2)"#,
        raw(USER),
        raw(young)
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rows, 0);
    assert_eq!(receipts(&pool).await.unwrap(), NOTHING);
}
