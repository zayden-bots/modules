mod caps;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use caps::app;
use contracts::activity::{deliver, enqueue};
use contracts::{
    Activity,
    ActivityCx,
    ActivityEvent,
    ActivitySink,
    ContractError,
    Game,
};
use jiff::Timestamp;
use serenity::all::{GenericChannelId, GuildId, Http, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::receipts;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder, as_i64};

const GUILD: GuildId = GuildId::new(1);
const USER: UserId = UserId::new(10);

/// Claims a receipt with what it pays, as a sink should.
struct Sink {
    name: &'static str,
    fails: bool,
    heard: AtomicUsize,
    paid: AtomicUsize,
}

impl Sink {
    fn new(name: &'static str, fails: bool) -> Arc<Self> {
        Arc::new(Self {
            name,
            fails,
            heard: AtomicUsize::new(0),
            paid: AtomicUsize::new(0),
        })
    }

    /// How often it was told, and how often it paid.
    fn counts(&self) -> (usize, usize) {
        (self.heard.load(Ordering::Relaxed), self.paid.load(Ordering::Relaxed))
    }
}

#[async_trait]
impl ActivitySink for Sink {
    fn wants(&self, _kind: Activity) -> bool {
        true
    }

    async fn on_activity(
        &self,
        cx: &ActivityCx<'_>,
        ev: &ActivityEvent,
    ) -> Result<(), ContractError> {
        self.heard.fetch_add(1, Ordering::Relaxed);
        if self.fails {
            return Err(ContractError::InvalidAmount(0));
        }
        let mut conn = cx.app.db.acquire().await?;
        let user = as_i64(ev.user.get());
        if receipts::claim(&mut conn, self.name, ev.slot, user, &ev.key).await? {
            self.paid.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

fn offering(app: &Arc<AppState>, sinks: &[&Arc<Sink>]) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    for &sink in sinks {
        builder.offer::<dyn ActivitySink>(sink.name, Arc::<Sink>::clone(sink));
    }
    builder.build(Arc::clone(app))
}

fn event(key: &str) -> ActivityEvent {
    ActivityEvent {
        guild: GUILD,
        slot: Slot::Zayden,
        user: USER,
        at: Timestamp::now(),
        key: key.to_owned(),
        channel: Some(GenericChannelId::new(3)),
        announce: true,
        kind: Activity::Counted,
    }
}

/// Events are only queued where a bot serves the server.
async fn register_apps(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES (7001, 'zayden', 'default', 7001, 'zayden'),
               (7002, 'maria', 'default', 7002, 'maria')"
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn queue(pool: &PgPool, events: &[ActivityEvent]) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    enqueue(&mut tx, events).await.map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
    tx.commit().await
}

/// The queued events, by key.
async fn queued(pool: &PgPool) -> sqlx::Result<Vec<ActivityEvent>> {
    let payloads = sqlx::query_scalar!(
        "SELECT payload FROM scheduled_tasks WHERE kind = 'activity'
        ORDER BY payload ->> 'key'"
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
async fn an_event_rolls_back_with_its_transaction(pool: PgPool) {
    register_apps(&pool).await.unwrap();

    let mut tx = pool.begin().await.unwrap();
    enqueue(&mut tx, &[event("count:1")]).await.unwrap();
    tx.rollback().await.unwrap();

    assert_eq!(queued(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_same_event_is_queued_once(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let first = event("count:1");

    queue(&pool, &[first.clone(), first.clone()]).await.unwrap();
    queue(&pool, &[event("count:1")]).await.unwrap();

    assert_eq!(queued(&pool).await.unwrap(), [first]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn every_kind_reads_back_as_it_was_queued(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let kinds = [
        Activity::AnswerCorrect,
        Activity::GameWon(Game::Arcade),
        Activity::GameWon(Game::Jellyfin),
        Activity::GameWon(Game::Chess),
        Activity::Counted,
        Activity::VoiceTime { minutes: u16::MAX },
        Activity::TicketSolved,
        Activity::SuggestionAccepted,
    ];
    let mut events: Vec<_> = kinds
        .into_iter()
        .zip(0..)
        .map(|(kind, n)| ActivityEvent { kind, ..event(&format!("key:{n}")) })
        .collect();
    events.push(ActivityEvent {
        guild: GuildId::new(2),
        slot: Slot::Maria,
        channel: None,
        announce: false,
        ..event("key:elsewhere")
    });

    queue(&pool, &events).await.unwrap();

    assert_eq!(queued(&pool).await.unwrap(), events);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn every_sink_hears_an_event_even_if_one_fails(pool: PgPool) {
    let app = app(&pool);
    let (broken, working) = (Sink::new("broken", true), Sink::new("working", false));
    let caps = offering(&app, &[&broken, &working]);
    let http = Http::without_token();
    let cx = ActivityCx { http: &http, app: &app, caps: &caps };
    let ev = event("count:1");

    for _ in 0..2 {
        let delivered = deliver(&cx, &ev).await;
        assert!(
            matches!(delivered, Err(ContractError::InvalidAmount(0))),
            "{delivered:?}"
        );
    }

    assert_eq!(broken.counts(), (2, 0));
    assert_eq!(working.counts(), (2, 1));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_disabled_module_hears_nothing(pool: PgPool) {
    let app = app(&pool);
    let (off, on) = (Sink::new("off", true), Sink::new("on", false));
    let caps = offering(&app, &[&off, &on]);
    app.modules.set(as_i64(GUILD.get()), Slot::Zayden, "off", false).await.unwrap();
    let http = Http::without_token();
    let cx = ActivityCx { http: &http, app: &app, caps: &caps };

    deliver(&cx, &event("count:1")).await.unwrap();

    assert_eq!(off.counts(), (0, 0));
    assert_eq!(on.counts(), (1, 1));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unreadable_switches_ask_for_another_try(pool: PgPool) {
    let app = app(&pool);
    let sink = Sink::new("on", false);
    let caps = offering(&app, &[&sink]);
    let http = Http::without_token();
    let cx = ActivityCx { http: &http, app: &app, caps: &caps };
    pool.close().await;

    let delivered = deliver(&cx, &event("count:1")).await;

    assert!(matches!(delivered, Err(ContractError::NoSwitches)), "{delivered:?}");
    assert_eq!(sink.counts(), (0, 0));
}
