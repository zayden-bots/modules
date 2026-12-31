use discover::settings;
use sqlx::PgPool;
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::mod_log::{Choice, Editor, LOG_TASK, LogPayload, Source, choose};
use zayden_app::parents::ensure_guild;
use zayden_app::tasks::ScheduledTasks;

const APP: i64 = 1001;
const GUILD: i64 = 10;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

#[expect(
    clippy::expect_used,
    reason = "a free helper sits outside the #[test] items clippy.toml exempts"
)]
async fn setup(pool: &PgPool) {
    ensure_guild(pool, GUILD).await.expect("the guild is stored");
    let app = NewApplication {
        application_id: APP,
        slot: Slot::Zayden,
        bot_user_id: APP,
        name: Slot::Zayden.name(),
        avatar: None,
    };
    ApplicationStore::register_default(pool, &app)
        .await
        .expect("the application registers");
    let mut conn = pool.acquire().await.expect("a connection");
    choose(&mut conn, GUILD, Source::Settings, Choice::Channel(70))
        .await
        .expect("the channel is stored");
}

/// The title and the text of every entry that waits.
async fn queued(pool: &PgPool) -> sqlx::Result<Vec<(String, String)>> {
    let tasks = ScheduledTasks::claim_due(pool, APP, &[LOG_TASK], 10).await?;
    Ok(tasks
        .iter()
        .filter_map(|task| task.payload::<LogPayload>().ok())
        .filter_map(|entry| {
            let embed = entry.message.pointer("/embeds/0")?;
            let part = |name| Some(embed.get(name)?.as_str()?.to_owned());
            Some((part("title")?, part("description")?))
        })
        .collect())
}

fn entry(lines: &str) -> (String, String) {
    let head = "**By:** <@5> (`5`)\n**Settings:** Discover";
    ("Settings changed".to_owned(), format!("{head}\n\n{lines}"))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_daily_chess_puzzle_is_logged_when_it_changes(pool: PgPool) {
    setup(&pool).await;
    let set = async |hour| {
        settings::set_chess(&pool, GUILD, 71, hour, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };
    let clear = async || {
        settings::clear_chess(&pool, GUILD, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };

    assert_eq!(set(Some(7)).await, [entry(
        "**Daily chess puzzle channel:** none → <#71>\n\
         **Daily chess puzzle hour:** 12:00 UTC → 07:00 UTC"
    )]);
    assert_eq!(set(None).await, []);
    assert_eq!(clear().await, [entry(
        "**Daily chess puzzle channel:** <#71> → none"
    )]);
    assert_eq!(clear().await, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn free_games_are_logged_when_they_change(pool: PgPool) {
    setup(&pool).await;
    let set = async || {
        settings::set_freegames(&pool, GUILD, 72, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };
    let clear = async || {
        settings::clear_freegames(&pool, GUILD, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };

    assert_eq!(set().await, [entry("**Free games channel:** none → <#72>")]);
    assert_eq!(set().await, []);
    assert_eq!(clear().await, [entry("**Free games channel:** <#72> → none")]);
    assert_eq!(clear().await, []);
}
