use marathon::announce::MarathonAnnounceRow;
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
    let head = "**By:** <@5> (`5`)\n**Settings:** Marathon";
    ("Settings changed".to_owned(), format!("{head}\n\n{lines}"))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_announcement_channel_is_logged_when_it_changes(pool: PgPool) {
    setup(&pool).await;
    let set = async || {
        MarathonAnnounceRow::upsert(&pool, GUILD, 71, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };
    let delete = async || {
        MarathonAnnounceRow::delete(&pool, GUILD, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };

    assert_eq!(set().await, [entry("**Announcement channel:** none → <#71>")]);
    assert_eq!(set().await, []);
    assert_eq!(delete().await, [entry("**Announcement channel:** <#71> → none")]);
    assert_eq!(delete().await, []);
}
