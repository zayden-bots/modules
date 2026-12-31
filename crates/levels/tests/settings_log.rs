use levels::{XpSource, blocked, save_percentages};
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
    let head = "**By:** <@5> (`5`)\n**Settings:** Levels";
    ("Settings changed".to_owned(), format!("{head}\n\n{lines}"))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn xp_percentages_are_logged_with_old_and_new_values(pool: PgPool) {
    setup(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let rows = [(XpSource::Voice, 0), (XpSource::Trivia, 50)];

    save_percentages(&mut conn, GUILD, &rows, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Trivia answers:** 100% → 50%\n**Voice time:** 100% → 0%"
    )]);
    save_percentages(&mut conn, GUILD, &rows, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn channels_without_xp_are_logged_when_the_list_changes(pool: PgPool) {
    setup(&pool).await;
    let told =
        |what: &str| [entry(&format!("**{what}:** channel without XP <#20>"))];

    assert!(blocked::add(&pool, GUILD, 20, BY).await.unwrap());
    assert_eq!(queued(&pool).await.unwrap(), told("Added"));
    assert!(!blocked::add(&pool, GUILD, 20, BY).await.unwrap());
    assert_eq!(queued(&pool).await.unwrap(), []);

    assert!(blocked::remove(&pool, GUILD, 20, BY).await.unwrap());
    assert_eq!(queued(&pool).await.unwrap(), told("Removed"));
    assert!(!blocked::remove(&pool, GUILD, 20, BY).await.unwrap());
    assert_eq!(queued(&pool).await.unwrap(), []);
}
