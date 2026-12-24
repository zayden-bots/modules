#[path = "common/apps.rs"]
mod apps;
#[path = "common/discord.rs"]
mod discord;
#[path = "common/faults.rs"]
mod faults;
#[path = "common/queue.rs"]
mod queue;

use apps::{ZAYDEN_APP, register_apps};
use contracts::BoardPeriod;
use contracts::privacy::LEADERBOARDS;
use discord::{Call, Discord, Route};
use jiff::civil::date;
use leaderboard::LeaderboardError;
use leaderboard::announce::{self, ANNOUNCE, Announcement, Line, period_name};
use leaderboard::names::Names;
use leaderboard::privacy::HIDDEN;
use queue::take_tasks;
use serde_json::{Value, json};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::privacy::set;

const GUILD: i64 = 10;
const CHANNEL: i64 = 600;
const KEY: &str = "leaderboard:announce:10:podium:1:2026-12-07";

fn announcement(by_name: bool) -> Announcement {
    let lines = [(100, 50), (101, 40), (102, 30), (103, 20)]
        .into_iter()
        .map(|(user, value)| Line { user, text: format!("{value} pts") })
        .collect();
    Announcement {
        guild: GUILD,
        channel: CHANNEL,
        title: "🏁 Points · Last week's winners".to_owned(),
        above: Some("In <#700>".to_owned()),
        lines,
        below: None,
        role: Some(500),
        footer: "Week of 7 December 2026".to_owned(),
        by_name,
        attempt: 0,
    }
}

async fn run(
    discord: &Discord,
    pool: &PgPool,
    post: Announcement,
) -> leaderboard::Result<()> {
    let names = Names::new();
    announce::run(pool, &discord.http, &names, Slot::Zayden, KEY, post).await
}

fn assert_message(body: &Value, names: [&str; 4]) {
    let [first, second, third, fourth] = names;
    let embed = |path: &str| {
        body.pointer(&format!("/embeds/0/{path}")).and_then(Value::as_str)
    };
    assert_eq!(embed("title"), Some("🏁 Points · Last week's winners"));
    assert_eq!(
        embed("description"),
        Some(format!(
            "In <#700>\n\n🥇 {first} — 50 pts\n🥈 {second} — 40 pts\n🥉 {third} — 30 pts\n#4 {fourth} — 20 pts\n\nThey have <@&500> until the next winners."
        )
        .as_str())
    );
    assert_eq!(embed("footer/text"), Some("Week of 7 December 2026"));
    let mentions = body.get("allowed_mentions").unwrap_or(&Value::Null);
    assert_eq!(mentions.get("parse"), Some(&json!([])), "{mentions}");
    for ids in ["users", "roles"] {
        let listed = mentions.get(ids).and_then(Value::as_array);
        assert!(listed.is_none_or(Vec::is_empty), "{mentions}");
    }
}

#[test]
fn a_period_is_named_by_its_first_day() {
    assert_eq!(
        period_name(BoardPeriod::Week, date(2026, 12, 7)),
        "Week of 7 December 2026"
    );
    assert_eq!(period_name(BoardPeriod::Month, date(2026, 11, 1)), "November 2026");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn winners_are_mentioned_without_a_ping(pool: PgPool) {
    let discord = Discord::start().await;

    run(&discord, &pool, announcement(false)).await.unwrap();

    let requests = discord.requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests[0].0, Call::Send { channel: CHANNEL.cast_unsigned() });
    assert_message(&requests[0].1, ["<@100>", "<@101>", "<@102>", "<@103>"]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn winners_from_other_servers_are_named(pool: PgPool) {
    let discord = Discord::start().await;

    run(&discord, &pool, announcement(true)).await.unwrap();

    let requests = discord.requests();
    let (message, lookups) = requests.split_last().unwrap();
    assert_eq!(message.0, Call::Send { channel: CHANNEL.cast_unsigned() });
    assert_eq!(lookups.len(), 4, "{requests:?}");
    for user in 100..=103 {
        assert!(lookups.iter().any(|(call, _)| *call == Call::User(user)));
    }
    assert_message(&message.1, ["Name 100", "Name 101", "Name 102", "Name 103"]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_server_error_is_retried_three_times(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let discord = Discord::start().await;
    discord.fail(Route::Send, 500);
    let mut post = announcement(false);

    for attempt in 1..=3 {
        let sent = run(&discord, &pool, post.clone()).await;

        assert!(matches!(sent, Err(LeaderboardError::Discord(_))), "{sent:?}");
        let later = sqlx::query_scalar!(
            r#"SELECT run_at > now() + interval '30 seconds' AS "later!"
               FROM scheduled_tasks"#
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(later);
        let mut tasks = take_tasks::<Announcement>(&pool, ANNOUNCE).await.unwrap();
        assert_eq!(tasks.len(), 1);
        let task = tasks.remove(0);
        assert_eq!(task.application, ZAYDEN_APP);
        assert_eq!(task.key, KEY);
        assert_eq!(task.payload, Announcement { attempt, ..announcement(false) });
        post = task.payload;
    }
    let sent = run(&discord, &pool, post.clone()).await;

    assert!(matches!(sent, Err(LeaderboardError::Discord(_))), "{sent:?}");
    let tasks = take_tasks::<Announcement>(&pool, ANNOUNCE).await.unwrap();
    assert!(tasks.is_empty(), "{tasks:?}");
    assert_eq!(discord.requests().len(), 4);

    discord.heal();
    run(&discord, &pool, post).await.unwrap();
    assert_eq!(discord.requests().len(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_forbidden_channel_is_not_retried(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let discord = Discord::start().await;
    discord.fail(Route::Send, 403);

    let sent = run(&discord, &pool, announcement(false)).await;

    assert!(matches!(sent, Err(LeaderboardError::Discord(_))), "{sent:?}");
    assert_eq!(discord.requests().len(), 1);
    let tasks = take_tasks::<Announcement>(&pool, ANNOUNCE).await.unwrap();
    assert!(tasks.is_empty(), "{tasks:?}");
}

fn description(body: &Value) -> &str {
    body.pointer("/embeds/0/description").and_then(Value::as_str).unwrap_or_default()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_hidden_winner_is_neither_named_nor_given_away_by_the_role(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    set(&mut conn, 100, &[(LEADERBOARDS.key, false)]).await.unwrap();
    drop(conn);

    for (by_name, second) in [(false, "<@101>"), (true, "Name 101")] {
        let discord = Discord::start().await;
        run(&discord, &pool, announcement(by_name)).await.unwrap();

        let requests = discord.requests();
        assert!(requests.iter().all(|(call, _)| *call != Call::User(100)));
        let (_, body) = requests.last().unwrap();
        let text = description(body);
        assert!(text.contains(&format!("🥇 {HIDDEN} — 50 pts\n🥈 {second} —")));
        assert!(!body.to_string().contains("100"), "{body}");
        assert!(!text.contains("<@&500>"), "{text}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_waiting_from_before_still_reads(pool: PgPool) {
    let discord = Discord::start().await;
    let mut old = serde_json::to_value(announcement(false)).unwrap();
    let fields = old.as_object_mut().unwrap();
    fields.remove("role");
    fields.insert("below".to_owned(), json!("They have <@&500>."));

    run(&discord, &pool, serde_json::from_value(old).unwrap()).await.unwrap();

    let requests = discord.requests();
    assert!(description(&requests[0].1).ends_with("\n\nThey have <@&500>."));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unreadable_choices_hide_every_winner(pool: PgPool) {
    let discord = Discord::start().await;
    pool.close().await;

    run(&discord, &pool, announcement(true)).await.unwrap();

    let requests = discord.requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(description(&requests[0].1).matches(HIDDEN).count(), 4);
}
