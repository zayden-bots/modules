#[path = "common/apps.rs"]
mod apps;
#[path = "common/defs.rs"]
mod defs;
#[path = "common/provider.rs"]
mod provider;
#[path = "common/queue.rs"]
mod queue;

use apps::{ZAYDEN_APP, register_apps};
use contracts::eligibility::RewardRules;
use contracts::{BoardDef, BoardPeriod, ScopeKind};
use defs::{BASE, MEMBERS};
use jiff::Timestamp;
use jiff::civil::{Date, date};
use jiff_sqlx::ToSqlx;
use leaderboard::announce::{self, ANNOUNCE, Announcement, Line};
use leaderboard::podium::{
    Added,
    NewRule,
    Podium,
    Rule,
    Winner,
    add,
    last_winners,
    list,
    paid_feature,
    remove,
};
use leaderboard::tasks::{GUILD as GUILD_TASK, GuildPayload};
use provider::{Fake, entry};
use queue::take_tasks;
use serenity::all::GuildId;
use sqlx::PgPool;
use tokio::sync::Barrier;
use zayden_app::applications::Slot;
use zayden_app::entitlement::Feature;
use zayden_app::mod_log::Editor;
use zayden_app::restrictions::{Action, NewRestriction, restrict};
use zayden_core::EmojiCache;

const GUILD: i64 = 10;
const ROLE: i64 = 500;
const CHANNEL: i64 = 600;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

/// 2026-12-16 12:00 UTC.
const WEDNESDAY: Timestamp = Timestamp::constant(1_797_422_400, 0);
const NEXT_WEDNESDAY: Timestamp = Timestamp::constant(1_797_422_400 + 7 * 86_400, 0);
const LAST_WEEK: Date = date(2026, 12, 7);
const THIS_WEEK: Date = date(2026, 12, 14);

static CHANNELS: BoardDef =
    BoardDef { key: "fake.channels", ranks_users: false, ..BASE };
static COUNTING: BoardDef = BoardDef { key: "counting.fake", ..BASE };
static NARROW: BoardDef = BoardDef {
    key: "fake.narrow",
    scopes: &[ScopeKind::Server],
    periods: &[BoardPeriod::Week],
    ..BASE
};

const fn week_rule() -> NewRule {
    NewRule {
        board: &MEMBERS,
        channel_id: None,
        period: BoardPeriod::Week,
        places: 3,
        role_id: Some(ROLE),
        announce_channel_id: Some(CHANNEL),
    }
}

const fn standing_rule() -> NewRule {
    NewRule {
        period: BoardPeriod::All,
        places: 1,
        announce_channel_id: None,
        ..week_rule()
    }
}

/// A snowflake made a day before `now`.
fn young(now: Timestamp, n: u64) -> u64 {
    let created = now.as_millisecond() - 86_400_000;
    ((created - 1_420_070_400_000).cast_unsigned() << 22) + n
}

async fn try_add(pool: &PgPool, slot: Slot, rule: &NewRule) -> sqlx::Result<Added> {
    let mut conn = pool.acquire().await?;
    add(&mut conn, GUILD, slot, rule, BY).await
}

async fn save(pool: &PgPool, rule: &NewRule) -> sqlx::Result<Rule> {
    let added = try_add(pool, Slot::Zayden, rule).await?;
    let saved = list(pool, GUILD, Slot::Zayden)
        .await?
        .into_iter()
        .find(|saved| added == Added::Saved(saved.id));
    saved.ok_or_else(|| sqlx::Error::Protocol(format!("rule not saved: {added:?}")))
}

async fn drop_rule(
    pool: &PgPool,
    guild: i64,
    slot: Slot,
    id: i64,
) -> sqlx::Result<bool> {
    let mut conn = pool.acquire().await?;
    remove(&mut conn, guild, slot, id, &[&MEMBERS], BY).await
}

async fn apply(
    pool: &PgPool,
    rule: &Rule,
    board: &Fake,
    now: Timestamp,
) -> leaderboard::Result<()> {
    let emojis = EmojiCache::default();
    let guild = GuildId::new(GUILD.cast_unsigned());
    let rewards = RewardRules::load(pool, GUILD).await?;
    Podium { pool, guild, slot: Slot::Zayden, emojis: &emojis, rewards, now }
        .apply(rule, board, &MEMBERS)
        .await
}

fn claim_key(rule: &Rule) -> String {
    format!("podium:{}", rule.id)
}

/// `(period_start, place, user, value)` of every stored winner of the rule.
async fn results(
    pool: &PgPool,
    rule: &Rule,
) -> sqlx::Result<Vec<(Date, i16, i64, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT period_start AS "start!: jiff_sqlx::Date", place, user_id, value
           FROM podium_results WHERE rule = $1 ORDER BY period_start, place"#,
        claim_key(rule)
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.start.to_jiff(), row.place, row.user_id, row.value))
        .collect())
}

/// `(role, user)` of every grant the rule holds.
async fn grants(pool: &PgPool, rule: &Rule) -> sqlx::Result<Vec<(i64, i64)>> {
    let rows = sqlx::query!(
        "SELECT role_id, user_id FROM role_grants
         WHERE guild_id = $1 AND slot = 'zayden' AND source = 'podium' AND rule = $2
         ORDER BY role_id, user_id",
        GUILD,
        rule.id.to_string()
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.role_id, row.user_id)).collect())
}

async fn claims(pool: &PgPool, rule: &Rule) -> sqlx::Result<Vec<Date>> {
    let rows = sqlx::query_scalar!(
        r#"SELECT period_start AS "start!: jiff_sqlx::Date"
           FROM period_claims WHERE rule = $1 ORDER BY period_start"#,
        claim_key(rule)
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(jiff_sqlx::Date::to_jiff).collect())
}

#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax"
)]
async fn claimed(pool: &PgPool, rule: &Rule, start: Date) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO period_claims (rule, period_start) VALUES ($1, $2)",
        claim_key(rule),
        start.to_sqlx() as jiff_sqlx::Date
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn queued(pool: &PgPool) -> sqlx::Result<i64> {
    sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM scheduled_tasks"#)
        .fetch_one(pool)
        .await
}

async fn clear_queue(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM scheduled_tasks").execute(pool).await?;
    Ok(())
}

async fn announcements(pool: &PgPool) -> sqlx::Result<Vec<Announcement>> {
    let tasks = take_tasks::<Announcement>(pool, ANNOUNCE).await?;
    Ok(tasks.into_iter().map(|task| task.payload).collect())
}

fn announced_users(post: &Announcement) -> Vec<i64> {
    post.lines.iter().map(|line| line.user).collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_saves_the_rule_and_queues_a_run(pool: PgPool) {
    register_apps(&pool).await.unwrap();

    let added = try_add(&pool, Slot::Zayden, &week_rule()).await.unwrap();

    let Added::Saved(id) = added else {
        panic!("not saved: {added:?}");
    };
    assert_eq!(list(&pool, GUILD, Slot::Zayden).await.unwrap(), [Rule {
        id,
        board: "fake.points".to_owned(),
        channel_id: None,
        period: BoardPeriod::Week,
        places: 3,
        role_id: Some(ROLE),
        announce_channel_id: Some(CHANNEL),
    }]);
    let tasks = take_tasks::<GuildPayload>(&pool, GUILD_TASK).await.unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].application, ZAYDEN_APP);
    assert_eq!(tasks[0].key, "leaderboard:guild:10");
    assert_eq!(tasks[0].payload, GuildPayload { guild: GUILD });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_refuses_a_second_equal_rule_and_a_twenty_sixth(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let first = save(&pool, &week_rule()).await.unwrap();
    clear_queue(&pool).await.unwrap();

    let equal = NewRule { places: 1, announce_channel_id: None, ..week_rule() };
    let again = try_add(&pool, Slot::Zayden, &equal).await.unwrap();
    assert_eq!(again, Added::Exists);
    assert_eq!(queued(&pool).await.unwrap(), 0);

    for n in 1..25 {
        let rule = NewRule { role_id: Some(ROLE + n), ..week_rule() };
        let added = try_add(&pool, Slot::Zayden, &rule).await.unwrap();
        assert!(matches!(added, Added::Saved(_)), "rule {}: {added:?}", n + 1);
    }
    clear_queue(&pool).await.unwrap();

    let over = NewRule { role_id: Some(ROLE + 25), ..week_rule() };
    let full = try_add(&pool, Slot::Zayden, &over).await.unwrap();
    assert_eq!(full, Added::Full);
    assert_eq!(queued(&pool).await.unwrap(), 0);
    let rules = list(&pool, GUILD, Slot::Zayden).await.unwrap();
    assert_eq!(rules.len(), 25);
    assert!(rules.contains(&first));

    let again = try_add(&pool, Slot::Zayden, &week_rule()).await.unwrap();
    assert_eq!(again, Added::Exists);
    let other_slot = try_add(&pool, Slot::Maria, &over).await.unwrap();
    assert!(matches!(other_slot, Added::Saved(_)), "{other_slot:?}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_refuses_what_a_board_does_not_offer(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let narrow = NewRule { board: &NARROW, ..week_rule() };
    let standing = standing_rule();

    for (case, rule) in [
        ("a board without members", NewRule { board: &CHANNELS, ..week_rule() }),
        ("a period it lacks", NewRule { period: BoardPeriod::Month, ..narrow }),
        ("a scope it lacks", NewRule { channel_id: Some(1), ..narrow }),
        ("no places", NewRule { places: 0, ..week_rule() }),
        ("26 places", NewRule { places: 26, ..week_rule() }),
        ("no reward", NewRule {
            role_id: None,
            announce_channel_id: None,
            ..week_rule()
        }),
        ("an announced all-time rule", NewRule {
            announce_channel_id: Some(CHANNEL),
            ..standing
        }),
        ("an all-time rule without a role", NewRule {
            role_id: None,
            announce_channel_id: Some(CHANNEL),
            ..standing
        }),
    ] {
        let added = try_add(&pool, Slot::Zayden, &rule).await.unwrap();
        assert_eq!(added, Added::Invalid, "{case}");
    }
    assert_eq!(list(&pool, GUILD, Slot::Zayden).await.unwrap(), []);
    assert_eq!(queued(&pool).await.unwrap(), 0);

    for rule in [
        narrow,
        NewRule { places: 1, ..week_rule() },
        NewRule { places: 25, role_id: None, ..week_rule() },
        standing,
    ] {
        let added = try_add(&pool, Slot::Zayden, &rule).await.unwrap();
        assert!(matches!(added, Added::Saved(_)), "{rule:?}: {added:?}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn remove_ends_grants_and_claims_but_keeps_results(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &week_rule()).await.unwrap();
    let other = save(&pool, &NewRule { role_id: Some(ROLE + 1), ..week_rule() })
        .await
        .unwrap();
    let board = Fake::default();
    board.set(BoardPeriod::Week, Some(LAST_WEEK), vec![entry(100, 5)]);
    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();
    apply(&pool, &other, &board, WEDNESDAY).await.unwrap();

    for (guild, slot) in [(GUILD + 1, Slot::Zayden), (GUILD, Slot::Maria)] {
        assert!(!drop_rule(&pool, guild, slot, rule.id).await.unwrap());
    }
    assert_eq!(grants(&pool, &rule).await.unwrap(), [(ROLE, 100)]);
    assert_eq!(claims(&pool, &rule).await.unwrap(), [LAST_WEEK]);

    assert!(drop_rule(&pool, GUILD, Slot::Zayden, rule.id).await.unwrap());

    assert_eq!(grants(&pool, &rule).await.unwrap(), []);
    assert_eq!(claims(&pool, &rule).await.unwrap(), Vec::<Date>::new());
    assert_eq!(results(&pool, &rule).await.unwrap(), [(LAST_WEEK, 1, 100, 5)]);
    assert_eq!(
        list(&pool, GUILD, Slot::Zayden).await.unwrap(),
        std::slice::from_ref(&other)
    );
    assert_eq!(grants(&pool, &other).await.unwrap(), [(ROLE + 1, 100)]);
    assert_eq!(claims(&pool, &other).await.unwrap(), [LAST_WEEK]);
    let waiting = sqlx::query_scalar!(
        "SELECT key FROM scheduled_tasks WHERE kind = $1",
        ANNOUNCE
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(waiting, [format!(
        "leaderboard:announce:{GUILD}:podium:{}:{LAST_WEEK}",
        other.id
    )]);
    assert!(!drop_rule(&pool, GUILD, Slot::Zayden, rule.id).await.unwrap());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_week_rule_settles_only_last_week(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &week_rule()).await.unwrap();
    clear_queue(&pool).await.unwrap();
    let board = Fake::default();
    board.set(BoardPeriod::Week, Some(date(2026, 11, 30)), vec![entry(900, 99)]);
    board.set(BoardPeriod::Week, None, vec![entry(901, 99)]);
    board.set(BoardPeriod::Week, Some(LAST_WEEK), vec![
        entry(100, 50),
        entry(101, 40),
        entry(102, 30),
        entry(103, 20),
    ]);

    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();

    let won =
        [(LAST_WEEK, 1, 100, 50), (LAST_WEEK, 2, 101, 40), (LAST_WEEK, 3, 102, 30)];
    assert_eq!(results(&pool, &rule).await.unwrap(), won);
    let stored = sqlx::query!(
        "SELECT DISTINCT guild_id, slot, board, period FROM podium_results"
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored.guild_id, Some(GUILD));
    assert_eq!(
        (stored.slot.as_str(), stored.board.as_str(), stored.period.as_str()),
        ("zayden", "fake.points", "week")
    );
    let holders = [(ROLE, 100), (ROLE, 101), (ROLE, 102)];
    assert_eq!(grants(&pool, &rule).await.unwrap(), holders);
    assert_eq!(claims(&pool, &rule).await.unwrap(), [LAST_WEEK]);

    let tasks = take_tasks::<Announcement>(&pool, ANNOUNCE).await.unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].application, ZAYDEN_APP);
    assert_eq!(tasks[0].key, announce::key(GUILD, &claim_key(&rule), LAST_WEEK));
    let post = &tasks[0].payload;
    assert_eq!((post.guild, post.channel), (GUILD, CHANNEL));
    let line = |user, text: &str| Line { user, text: text.to_owned() };
    assert_eq!(post.lines, [
        line(100, "50 pts"),
        line(101, "40 pts"),
        line(102, "30 pts"),
    ]);
    assert!(!post.by_name);
    assert_eq!(post.role, Some(ROLE));
    assert_eq!(post.footer, "Week of 7 December 2026");

    clear_queue(&pool).await.unwrap();
    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();

    assert_eq!(queued(&pool).await.unwrap(), 0);
    assert_eq!(results(&pool, &rule).await.unwrap(), won);
    assert_eq!(grants(&pool, &rule).await.unwrap(), holders);
    assert_eq!(claims(&pool, &rule).await.unwrap(), [LAST_WEEK]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_next_weeks_winner_replaces_the_old_one(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &NewRule { places: 1, ..week_rule() }).await.unwrap();
    let board = Fake::default();
    board.set(BoardPeriod::Week, Some(LAST_WEEK), vec![entry(100, 5)]);
    board.set(BoardPeriod::Week, Some(THIS_WEEK), vec![entry(101, 7)]);
    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();
    assert_eq!(grants(&pool, &rule).await.unwrap(), [(ROLE, 100)]);
    clear_queue(&pool).await.unwrap();

    apply(&pool, &rule, &board, NEXT_WEDNESDAY).await.unwrap();

    assert_eq!(grants(&pool, &rule).await.unwrap(), [(ROLE, 101)]);
    assert_eq!(results(&pool, &rule).await.unwrap(), [
        (LAST_WEEK, 1, 100, 5),
        (THIS_WEEK, 1, 101, 7),
    ]);
    let posts = announcements(&pool).await.unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(announced_users(&posts[0]), [101]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn missed_weeks_settle_in_order_and_only_the_latest_rewards(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &week_rule()).await.unwrap();
    let (first, second) = (date(2026, 11, 23), date(2026, 11, 30));
    claimed(&pool, &rule, date(2026, 11, 16)).await.unwrap();
    let board = Fake::default();
    board.set(BoardPeriod::Week, Some(first), vec![entry(100, 5)]);
    board.set(BoardPeriod::Week, Some(second), vec![entry(101, 6)]);
    board.set(BoardPeriod::Week, Some(LAST_WEEK), vec![entry(102, 7)]);

    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();

    let starts: Vec<_> =
        board.asked.lock().unwrap().iter().map(|(start, _)| *start).collect();
    assert_eq!(starts, [Some(first), Some(second), Some(LAST_WEEK)]);
    assert_eq!(claims(&pool, &rule).await.unwrap(), [
        date(2026, 11, 16),
        first,
        second,
        LAST_WEEK,
    ]);
    assert_eq!(results(&pool, &rule).await.unwrap(), [
        (first, 1, 100, 5),
        (second, 1, 101, 6),
        (LAST_WEEK, 1, 102, 7),
    ]);
    assert_eq!(grants(&pool, &rule).await.unwrap(), [(ROLE, 102)]);
    let posts = announcements(&pool).await.unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].footer, "Week of 7 December 2026");
    assert_eq!(announced_users(&posts[0]), [102]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn young_accounts_and_zero_scores_are_skipped(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &NewRule { places: 2, ..week_rule() }).await.unwrap();
    let board = Fake::default();
    board.set(BoardPeriod::Week, Some(LAST_WEEK), vec![
        entry(young(WEDNESDAY, 1), 90),
        entry(100, 0),
        entry(101, 30),
        entry(102, 20),
        entry(103, 10),
    ]);

    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();

    assert_eq!(results(&pool, &rule).await.unwrap(), [
        (LAST_WEEK, 1, 101, 30),
        (LAST_WEEK, 2, 102, 20),
    ]);
    assert_eq!(grants(&pool, &rule).await.unwrap(), [(ROLE, 101), (ROLE, 102)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_server_sets_its_own_account_age(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &standing_rule()).await.unwrap();
    let fresh = young(WEDNESDAY, 1);
    let board = Fake::default();
    board.set(BoardPeriod::All, None, vec![entry(fresh, 9), entry(100, 8)]);

    for (days, winner) in [(7, 100), (0, fresh.cast_signed()), (30, 100)] {
        let rules = RewardRules { min_account_days: days, min_member_days: 0 };
        rules.save(&mut pool.acquire().await.unwrap(), GUILD, BY).await.unwrap();

        apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();

        assert_eq!(
            grants(&pool, &rule).await.unwrap(),
            [(ROLE, winner)],
            "{days} days"
        );
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn winners_are_found_beyond_a_page_of_young_accounts(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &NewRule { places: 2, ..week_rule() }).await.unwrap();
    let board = Fake::default();
    let mut entries: Vec<_> =
        (1..=13).map(|n| entry(young(WEDNESDAY, n), 100)).collect();
    entries.extend([entry(100, 5), entry(101, 4), entry(102, 3)]);
    board.set(BoardPeriod::Week, Some(LAST_WEEK), entries);

    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();

    assert_eq!(*board.asked.lock().unwrap(), [
        (Some(LAST_WEEK), 1),
        (Some(LAST_WEEK), 2),
    ]);
    assert_eq!(results(&pool, &rule).await.unwrap(), [
        (LAST_WEEK, 1, 100, 5),
        (LAST_WEEK, 2, 101, 4),
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_week_nobody_played_ends_the_reward(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &week_rule()).await.unwrap();
    let board = Fake::default();
    board.set(BoardPeriod::Week, Some(LAST_WEEK), vec![entry(100, 5)]);
    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();
    assert_eq!(grants(&pool, &rule).await.unwrap(), [(ROLE, 100)]);
    clear_queue(&pool).await.unwrap();

    apply(&pool, &rule, &board, NEXT_WEDNESDAY).await.unwrap();

    assert_eq!(claims(&pool, &rule).await.unwrap(), [LAST_WEEK, THIS_WEEK]);
    assert_eq!(results(&pool, &rule).await.unwrap(), [(LAST_WEEK, 1, 100, 5)]);
    assert_eq!(grants(&pool, &rule).await.unwrap(), []);
    assert_eq!(announcements(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_all_time_rule_follows_the_board(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &standing_rule()).await.unwrap();
    let board = Fake::default();
    board.set(BoardPeriod::All, None, vec![entry(100, 9), entry(101, 8)]);
    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();
    assert_eq!(grants(&pool, &rule).await.unwrap(), [(ROLE, 100)]);

    board.set(BoardPeriod::All, None, vec![entry(101, 12), entry(100, 9)]);
    apply(&pool, &rule, &board, WEDNESDAY).await.unwrap();

    assert_eq!(grants(&pool, &rule).await.unwrap(), [(ROLE, 101)]);
    assert_eq!(claims(&pool, &rule).await.unwrap(), Vec::<Date>::new());
    assert_eq!(results(&pool, &rule).await.unwrap(), []);
    assert_eq!(announcements(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn concurrent_runs_settle_a_week_once(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let rule = save(&pool, &week_rule()).await.unwrap();
    // Both runs have read the board before either can claim the week.
    let board = Fake { barrier: Some(Barrier::new(2)), ..Fake::default() };
    board
        .set(BoardPeriod::Week, Some(LAST_WEEK), vec![entry(100, 5), entry(101, 4)]);

    let (first, second) = tokio::join!(
        apply(&pool, &rule, &board, WEDNESDAY),
        apply(&pool, &rule, &board, WEDNESDAY),
    );

    first.unwrap();
    second.unwrap();
    assert_eq!(board.asked.lock().unwrap().len(), 2);
    assert_eq!(results(&pool, &rule).await.unwrap(), [
        (LAST_WEEK, 1, 100, 5),
        (LAST_WEEK, 2, 101, 4),
    ]);
    assert_eq!(claims(&pool, &rule).await.unwrap(), [LAST_WEEK]);
    assert_eq!(grants(&pool, &rule).await.unwrap(), [(ROLE, 100), (ROLE, 101)]);
    assert_eq!(announcements(&pool).await.unwrap().len(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_removed_rule_leaves_no_grant_and_no_claim(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    save(&pool, &week_rule()).await.unwrap();
    save(&pool, &standing_rule()).await.unwrap();
    let listed = list(&pool, GUILD, Slot::Zayden).await.unwrap();
    assert_eq!(listed.len(), 2);
    for rule in &listed {
        assert!(drop_rule(&pool, GUILD, Slot::Zayden, rule.id).await.unwrap());
    }
    clear_queue(&pool).await.unwrap();
    let board = Fake::default();
    board.set(BoardPeriod::Week, Some(LAST_WEEK), vec![entry(100, 5)]);
    board.set(BoardPeriod::All, None, vec![entry(100, 5)]);

    for rule in &listed {
        apply(&pool, rule, &board, WEDNESDAY).await.unwrap();

        assert_eq!(grants(&pool, rule).await.unwrap(), []);
        assert_eq!(claims(&pool, rule).await.unwrap(), Vec::<Date>::new());
        assert_eq!(results(&pool, rule).await.unwrap(), []);
    }
    assert_eq!(queued(&pool).await.unwrap(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn last_winners_are_those_of_the_last_week_that_had_any(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let quiet = save(&pool, &week_rule()).await.unwrap();
    let busy = save(&pool, &NewRule { role_id: Some(ROLE + 1), ..week_rule() })
        .await
        .unwrap();
    save(&pool, &NewRule { role_id: Some(ROLE + 2), ..week_rule() }).await.unwrap();
    let once = Fake::default();
    once.set(BoardPeriod::Week, Some(LAST_WEEK), vec![entry(100, 5), entry(101, 4)]);
    let twice = Fake::default();
    twice.set(BoardPeriod::Week, Some(LAST_WEEK), vec![entry(100, 5)]);
    twice.set(BoardPeriod::Week, Some(THIS_WEEK), vec![entry(102, 8)]);
    for now in [WEDNESDAY, NEXT_WEDNESDAY] {
        apply(&pool, &quiet, &once, now).await.unwrap();
        apply(&pool, &busy, &twice, now).await.unwrap();
    }

    let winners = last_winners(&pool, GUILD, Slot::Zayden).await.unwrap();

    let winner = |rule: &Rule, start, place, user_id, value| Winner {
        rule: rule.id,
        start,
        place,
        user_id,
        value,
    };
    assert_eq!(winners, [
        winner(&quiet, LAST_WEEK, 1, 100, 5),
        winner(&quiet, LAST_WEEK, 2, 101, 4),
        winner(&busy, THIS_WEEK, 1, 102, 8),
    ]);
    for (guild, slot) in [(GUILD + 1, Slot::Zayden), (GUILD, Slot::Maria)] {
        assert_eq!(last_winners(&pool, guild, slot).await.unwrap(), []);
    }
}

#[test]
fn only_counting_boards_need_the_paid_feature() {
    assert_eq!(paid_feature(&COUNTING), Some(Feature::Counting));
    for key in ["fake.points", "fake.counting.users", "counting", "countings.users"]
    {
        assert_eq!(paid_feature(&BoardDef { key, ..BASE }), None, "{key}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_restricted_member_wins_nothing(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let week = save(&pool, &week_rule()).await.unwrap();
    let standing = save(&pool, &standing_rule()).await.unwrap();
    let board = Fake::default();
    let entries = vec![entry(100, 9), entry(101, 5), entry(102, 4)];
    board.set(BoardPeriod::Week, Some(LAST_WEEK), entries.clone());
    board.set(BoardPeriod::All, None, entries);
    apply(&pool, &standing, &board, WEDNESDAY).await.unwrap();
    assert_eq!(grants(&pool, &standing).await.unwrap(), [(ROLE, 100)]);

    let mut conn = pool.acquire().await.unwrap();
    for (guild, user) in [(GUILD, 100), (GUILD + 1, 101)] {
        restrict(&mut conn, &NewRestriction {
            guild,
            user,
            action: Action::Leaderboard,
            by: 9,
            reason: None,
            until: None,
        })
        .await
        .unwrap();
    }
    clear_queue(&pool).await.unwrap();
    apply(&pool, &week, &board, WEDNESDAY).await.unwrap();
    apply(&pool, &standing, &board, WEDNESDAY).await.unwrap();

    assert_eq!(results(&pool, &week).await.unwrap(), [
        (LAST_WEEK, 1, 101, 5),
        (LAST_WEEK, 2, 102, 4)
    ]);
    let posts = announcements(&pool).await.unwrap();
    assert_eq!(announced_users(&posts[0]), [101, 102]);
    assert_eq!(
        grants(&pool, &standing).await.unwrap(),
        [(ROLE, 101)],
        "the role moves on"
    );
}
