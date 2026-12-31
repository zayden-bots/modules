use arcade::settings;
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
    let head = "**By:** <@5> (`5`)\n**Settings:** Arcade";
    ("Settings changed".to_owned(), format!("{head}\n\n{lines}"))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pie_channels_are_logged_when_the_list_changes(pool: PgPool) {
    setup(&pool).await;
    let add = async |channel| {
        settings::add_pie_channel(&pool, GUILD, channel, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };
    let remove = async |channel| {
        settings::remove_pie_channel(&pool, GUILD, channel, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };

    // The first channel also brings the default chance into force.
    assert_eq!(add(71).await, [entry(
        "**Pie channels:** none → <#71>\n**Pie chance:** 0% → 5%"
    )]);
    assert_eq!(add(71).await, []);
    assert_eq!(add(72).await, [entry("**Pie channels:** <#71> → <#71>, <#72>")]);
    assert_eq!(remove(71).await, [entry("**Pie channels:** <#71>, <#72> → <#72>")]);
    assert_eq!(remove(71).await, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_pie_chance_is_logged_when_it_changes(pool: PgPool) {
    setup(&pool).await;

    settings::set_pie_rate(&pool, GUILD, 10, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [entry("**Pie chance:** 0% → 10%")]);

    settings::set_pie_rate(&pool, GUILD, 10, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), []);
}
