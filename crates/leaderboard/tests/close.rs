#[path = "common/apps.rs"]
mod apps;
#[path = "common/queue.rs"]
mod queue;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use apps::{ZAYDEN_APP, register_apps};
use async_trait::async_trait;
use contracts::{
    BoardPeriod,
    ClosedPeriod,
    ContractError,
    PeriodClose,
    ResultLine,
    Results,
};
use jiff::Timestamp;
use jiff::civil::{Date, date};
use jiff_sqlx::ToSqlx;
use leaderboard::announce::{ANNOUNCE, Announcement, Line};
use leaderboard::posts::Payout as ResultsName;
use leaderboard::{close, posts};
use queue::{Queued, take_tasks};
use secrecy::SecretString;
use serenity::all::UserId;
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::config::BotConfig;
use zayden_app::mod_log::Editor;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder, as_i64};

/// 2026-12-16 12:00 UTC, a Wednesday.
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
const WEDNESDAY: Timestamp = Timestamp::constant(1_797_422_400, 0);
const LAST_WEEK: Date = date(2026, 12, 7);
const BOT: UserId = UserId::new(9_000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Pay,
    Fail,
    Nothing,
}

/// Records what it paid in `gambling_transfers`, adding up, so a second payment of
/// one week shows.
struct Payout {
    key: &'static str,
    payee: i64,
    act: Mutex<Act>,
    calls: Mutex<Vec<ClosedPeriod>>,
    /// Keeps the claiming transaction open for this long.
    slow: Duration,
}

impl Payout {
    fn new(key: &'static str, payee: i64, act: Act) -> Arc<Self> {
        Arc::new(Self {
            key,
            payee,
            act: Mutex::new(act),
            calls: Mutex::new(Vec::new()),
            slow: Duration::ZERO,
        })
    }

    fn set(&self, act: Act) {
        *self.act.lock().unwrap_or_else(PoisonError::into_inner) = act;
    }

    fn calls(&self) -> Vec<ClosedPeriod> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

fn line(user: u64, value: i64) -> ResultLine {
    ResultLine { user: UserId::new(user), value, text: format!("{value} coins") }
}

#[async_trait]
impl PeriodClose for Payout {
    fn key(&self) -> &'static str {
        self.key
    }

    fn period(&self) -> BoardPeriod {
        BoardPeriod::Week
    }

    #[expect(
        trivial_casts,
        reason = "not a cast: `as T` is sqlx's bind-param type-override syntax"
    )]
    async fn close(
        &self,
        conn: &mut PgConnection,
        period: &ClosedPeriod,
    ) -> Result<Option<Results>, ContractError> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner).push(*period);
        sqlx::query!(
            "INSERT INTO gambling_transfers AS t (slot, user_id, day, received)
             VALUES ($1, $2, $3, 100)
             ON CONFLICT (slot, user_id, day)
             DO UPDATE SET received = t.received + EXCLUDED.received",
            period.slot.as_str(),
            self.payee,
            period.start.to_sqlx() as jiff_sqlx::Date
        )
        .execute(conn)
        .await?;
        tokio::time::sleep(self.slow).await;
        let act = *self.act.lock().unwrap_or_else(PoisonError::into_inner);
        match act {
            Act::Fail => Err(ContractError::InvalidAmount(0)),
            Act::Nothing => Ok(None),
            Act::Pay => Ok(Some(Results {
                title: "Weekly draw".to_owned(),
                lines: vec![line(101, 500), line(100, 200)],
                note: Some("The next draw is on Friday.".to_owned()),
            })),
        }
    }
}

fn config() -> BotConfig {
    BotConfig {
        discord_token: SecretString::from("test-bot-token"),
        bungie_api_key: None,
        ai_provider_key: None,
        google_api_key: None,
        discord_client_secret: None,
        spotify: None,
        ai_api_endpoint: String::new(),
        ai_model: String::new(),
        ai_model_structured: String::new(),
        ai_model_pro: String::new(),
        bot_owner: 0,
        zayden_guild: 0,
        llamad2_guild: 0,
        zayden_id: 0,
        maria_id: None,
        auto_leave: false,
        error_log_webhook: None,
        normal_log_webhook: None,
        cf_proxy_url: None,
        deadlock_api_key: None,
        youtube_cookies: None,
        palworld_paldex_url: None,
        palworld_palcalc_url: None,
        palworld_save_dir: None,
        palworld_uploads_dir: PathBuf::new(),
        pelican: None,
        jellyfin: None,
        hosting: None,
        redirect_uri: String::new(),
        dashboard_url: String::new(),
        bind_addr: String::new(),
        invite_url: None,
        upgrade_url: None,
        kofi_verification_token: None,
        patreon: None,
        youtube: None,
        discord_sku_pro: None,
        discord_sku_ultra: None,
        radio_stations: Arc::from(Vec::new()),
    }
}

fn app(pool: &PgPool) -> Arc<AppState> {
    Arc::new(AppState::new(pool.clone(), &config()))
}

fn offered(app: &Arc<AppState>, payouts: &[&Arc<Payout>]) -> Capabilities {
    let mut caps = CapabilityBuilder::new();
    for &payout in payouts {
        caps.offer::<dyn PeriodClose>("gambling", Arc::<Payout>::clone(payout));
    }
    caps.build(Arc::clone(app))
}

async fn run(pool: &PgPool, caps: &Capabilities) {
    close::run(pool, caps, Slot::Zayden, BOT, WEDNESDAY).await;
}

async fn listen(
    pool: &PgPool,
    guild: i64,
    slot: Slot,
    payout: &str,
    channel: i64,
) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    let payout =
        ResultsName { key: payout, period: BoardPeriod::Week, name: "Draw" };
    posts::set_results(&mut conn, guild, slot, payout, channel, BY).await
}

/// `(payee, day, received)` of every row the payouts wrote.
async fn paid(pool: &PgPool) -> sqlx::Result<Vec<(i64, Date, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT user_id, day AS "day!: jiff_sqlx::Date", received
           FROM gambling_transfers ORDER BY user_id, day"#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.user_id, row.day.to_jiff(), row.received))
        .collect())
}

/// `(rule, period_start)` of the fake payouts' claims.
async fn claims(pool: &PgPool) -> sqlx::Result<Vec<(String, Date)>> {
    let rows = sqlx::query!(
        r#"SELECT rule, period_start AS "start!: jiff_sqlx::Date"
           FROM period_claims WHERE rule LIKE 'fake.%'
           ORDER BY rule, period_start"#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.rule, row.start.to_jiff())).collect())
}

fn claim(rule: &str, start: Date) -> (String, Date) {
    (rule.to_owned(), start)
}

/// `(rule, period_start, place, user_id, value)` of every stored winner.
async fn results(pool: &PgPool) -> sqlx::Result<Vec<(String, Date, i16, i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT rule, period_start AS "start!: jiff_sqlx::Date", place, user_id, value
           FROM podium_results ORDER BY rule, period_start, place"#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (row.rule, row.start.to_jiff(), row.place, row.user_id, row.value)
        })
        .collect())
}

fn stored(rule: &str, start: Date) -> [(String, Date, i16, i64, i64); 2] {
    [(rule.to_owned(), start, 1, 101, 500), (rule.to_owned(), start, 2, 100, 200)]
}

async fn announcements(pool: &PgPool) -> sqlx::Result<Vec<Queued<Announcement>>> {
    take_tasks(pool, ANNOUNCE).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_payout_is_paid_once(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    listen(&pool, 1, Slot::Zayden, "fake.weekly", 11).await.unwrap();
    let payout = Payout::new("fake.weekly", 1, Act::Pay);
    let caps = offered(&app(&pool), &[&payout]);

    run(&pool, &caps).await;

    assert_eq!(payout.calls(), [ClosedPeriod {
        slot: Slot::Zayden,
        period: BoardPeriod::Week,
        start: LAST_WEEK,
        latest: true,
        bot: BOT,
    }]);
    assert_eq!(paid(&pool).await.unwrap(), [(1, LAST_WEEK, 100)]);
    assert_eq!(announcements(&pool).await.unwrap().len(), 1);

    run(&pool, &caps).await;
    tokio::join!(run(&pool, &caps), run(&pool, &caps));

    assert_eq!(payout.calls().len(), 1);
    assert_eq!(paid(&pool).await.unwrap(), [(1, LAST_WEEK, 100)]);
    assert_eq!(claims(&pool).await.unwrap(), [claim(
        "fake.weekly:zayden",
        LAST_WEEK
    )]);
    assert_eq!(
        results(&pool).await.unwrap(),
        stored("fake.weekly:zayden", LAST_WEEK)
    );
    assert!(announcements(&pool).await.unwrap().is_empty());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn runs_at_once_pay_once(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    listen(&pool, 1, Slot::Zayden, "fake.weekly", 11).await.unwrap();
    let mut payout = Payout::new("fake.weekly", 1, Act::Pay);
    Arc::get_mut(&mut payout).unwrap().slow = Duration::from_millis(300);
    let caps = offered(&app(&pool), &[&payout]);

    tokio::join!(run(&pool, &caps), run(&pool, &caps));

    assert_eq!(payout.calls().len(), 1);
    assert_eq!(paid(&pool).await.unwrap(), [(1, LAST_WEEK, 100)]);
    assert_eq!(
        results(&pool).await.unwrap(),
        stored("fake.weekly:zayden", LAST_WEEK)
    );
    assert_eq!(announcements(&pool).await.unwrap().len(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failed_payout_is_tried_again_and_holds_up_no_other(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    listen(&pool, 1, Slot::Zayden, "fake.weekly", 11).await.unwrap();
    listen(&pool, 1, Slot::Zayden, "fake.other", 12).await.unwrap();
    let broken = Payout::new("fake.weekly", 1, Act::Fail);
    let working = Payout::new("fake.other", 2, Act::Pay);
    let caps = offered(&app(&pool), &[&broken, &working]);

    run(&pool, &caps).await;

    assert_eq!(broken.calls().len(), 1);
    assert_eq!(paid(&pool).await.unwrap(), [(2, LAST_WEEK, 100)]);
    assert_eq!(claims(&pool).await.unwrap(), [claim(
        "fake.other:zayden",
        LAST_WEEK
    )]);
    assert_eq!(
        results(&pool).await.unwrap(),
        stored("fake.other:zayden", LAST_WEEK)
    );
    let posts = announcements(&pool).await.unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].payload.channel, 12);

    broken.set(Act::Pay);
    run(&pool, &caps).await;

    assert_eq!(broken.calls().len(), 2);
    assert_eq!(working.calls().len(), 1);
    assert_eq!(paid(&pool).await.unwrap(), [
        (1, LAST_WEEK, 100),
        (2, LAST_WEEK, 100),
    ]);
    assert_eq!(claims(&pool).await.unwrap(), [
        claim("fake.other:zayden", LAST_WEEK),
        claim("fake.weekly:zayden", LAST_WEEK),
    ]);
    let posts = announcements(&pool).await.unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].payload.channel, 11);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_payout_without_winners_is_only_claimed(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    listen(&pool, 1, Slot::Zayden, "fake.weekly", 11).await.unwrap();
    let payout = Payout::new("fake.weekly", 1, Act::Nothing);
    let caps = offered(&app(&pool), &[&payout]);

    run(&pool, &caps).await;
    run(&pool, &caps).await;

    assert_eq!(payout.calls().len(), 1);
    assert_eq!(claims(&pool).await.unwrap(), [claim(
        "fake.weekly:zayden",
        LAST_WEEK
    )]);
    assert_eq!(results(&pool).await.unwrap(), []);
    assert!(announcements(&pool).await.unwrap().is_empty());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn winners_are_stored_for_no_guild_in_order(pool: PgPool) {
    let payout = Payout::new("fake.weekly", 1, Act::Pay);
    let caps = offered(&app(&pool), &[&payout]);

    run(&pool, &caps).await;

    assert_eq!(
        results(&pool).await.unwrap(),
        stored("fake.weekly:zayden", LAST_WEEK)
    );
    let contest = sqlx::query!(
        "SELECT DISTINCT guild_id, slot, board, period FROM podium_results"
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(contest.guild_id, None);
    assert_eq!(
        (contest.slot.as_str(), contest.board.as_str(), contest.period.as_str()),
        ("zayden", "fake.weekly", "week")
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn each_listening_guild_of_the_slot_hears_once(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    for (guild, slot, payout, channel) in [
        (1, Slot::Zayden, "fake.weekly", 11),
        (2, Slot::Zayden, "fake.weekly", 22),
        (3, Slot::Zayden, "fake.weekly", 33),
        (4, Slot::Maria, "fake.weekly", 44),
        (5, Slot::Zayden, "fake.other", 55),
    ] {
        listen(&pool, guild, slot, payout, channel).await.unwrap();
    }
    let app = app(&pool);
    app.modules.set(3, Slot::Zayden, "gambling", false).await.unwrap();
    let payout = Payout::new("fake.weekly", 1, Act::Pay);
    let caps = offered(&app, &[&payout]);

    run(&pool, &caps).await;

    let posts = announcements(&pool).await.unwrap();
    let keys: Vec<_> = posts.iter().map(|post| post.key.as_str()).collect();
    assert_eq!(keys, [
        "leaderboard:announce:1:fake.weekly:2026-12-07",
        "leaderboard:announce:2:fake.weekly:2026-12-07",
    ]);
    let line =
        |user, value| Line { user: as_i64(user), text: format!("{value} coins") };
    for (post, (guild, channel)) in posts.iter().zip([(1, 11), (2, 22)]) {
        assert_eq!(post.application, ZAYDEN_APP);
        assert_eq!(post.payload, Announcement {
            guild,
            channel,
            title: "Weekly draw".to_owned(),
            above: None,
            lines: vec![line(101, 500), line(100, 200)],
            below: Some("The next draw is on Friday.".to_owned()),
            role: None,
            footer: "Week of 7 December 2026".to_owned(),
            by_name: true,
            attempt: 0,
        });
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn catching_up_pays_every_week_and_announces_the_latest(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    listen(&pool, 1, Slot::Zayden, "fake.weekly", 11).await.unwrap();
    sqlx::query!(
        "INSERT INTO period_claims (rule, period_start)
         VALUES ('fake.weekly:zayden', '2026-11-23')"
    )
    .execute(&pool)
    .await
    .unwrap();
    let payout = Payout::new("fake.weekly", 1, Act::Pay);
    let caps = offered(&app(&pool), &[&payout]);
    let earlier = date(2026, 11, 30);

    run(&pool, &caps).await;

    let weeks: Vec<_> =
        payout.calls().iter().map(|call| (call.start, call.latest)).collect();
    assert_eq!(weeks, [(earlier, false), (LAST_WEEK, true)]);
    assert_eq!(
        paid(&pool).await.unwrap(),
        [(1, earlier, 100), (1, LAST_WEEK, 100),]
    );
    let mut winners = stored("fake.weekly:zayden", earlier).to_vec();
    winners.extend(stored("fake.weekly:zayden", LAST_WEEK));
    assert_eq!(results(&pool).await.unwrap(), winners);
    let posts = announcements(&pool).await.unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].payload.footer, "Week of 7 December 2026");
}
