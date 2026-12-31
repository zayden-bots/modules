use sqlx::PgPool;
use youtube::model::OwnChannel;
use youtube::store::{YoutubeAnnounceRow, YoutubeConnection};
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
    let text = format!("**By:** <@5> (`5`)\n**Settings:** YouTube\n\n{lines}");
    ("Settings changed".to_owned(), text)
}

fn channel(id: &str, title: &str) -> OwnChannel {
    OwnChannel {
        id: id.to_owned(),
        title: title.to_owned(),
        uploads_playlist_id: format!("UU{id}"),
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_announcement_change_is_logged_without_the_message(pool: PgPool) {
    setup(&pool).await;

    for _ in 0..2 {
        YoutubeAnnounceRow::upsert(&pool, GUILD, 71, Some("secret words"), BY)
            .await
            .unwrap();
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Announcement channel:** none → <#71>\n**Message:** set"
    )]);

    YoutubeAnnounceRow::upsert(&pool, GUILD, 72, Some("other words"), BY)
        .await
        .unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Announcement channel:** <#71> → <#72>\n**Message:** changed"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn ping_roles_and_the_removal_are_logged_once(pool: PgPool) {
    setup(&pool).await;
    YoutubeAnnounceRow::upsert(&pool, GUILD, 71, None, BY).await.unwrap();
    queued(&pool).await.unwrap();

    for added in [true, false] {
        let result =
            YoutubeAnnounceRow::add_ping_role(&pool, GUILD, 1, 10, BY).await;
        assert_eq!(result.unwrap(), added);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Pinged roles:** none → <@&1>"
    )]);

    for removed in [true, false] {
        let result = YoutubeAnnounceRow::remove_ping_role(&pool, GUILD, 1, BY).await;
        assert_eq!(result.unwrap(), removed);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Pinged roles:** <@&1> → none"
    )]);

    for deleted in [true, false] {
        let result = YoutubeAnnounceRow::delete(&pool, GUILD, BY).await;
        assert_eq!(result.unwrap(), deleted);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Announcement channel:** <#71> → none"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_connected_channel_is_logged_by_its_title(pool: PgPool) {
    setup(&pool).await;
    let connect = async |id, title| {
        let channel = channel(id, title);
        YoutubeConnection::connect(&pool, GUILD, &channel, "secret", BY)
            .await
            .unwrap();
        queued(&pool).await.unwrap()
    };

    assert_eq!(connect("a", "First").await, [entry(
        "**Connected channel:** none → `First`"
    )]);
    assert_eq!(connect("a", "Renamed").await, []);
    assert_eq!(connect("b", "Second").await, [entry(
        "**Connected channel:** `Renamed` → `Second`"
    )]);
    assert_eq!(connect("c", "Second").await, [entry(
        "**Connected channel:** changed"
    )]);

    for removed in [Some("c"), None] {
        let gone = YoutubeConnection::delete(&pool, GUILD, BY).await.unwrap();
        assert_eq!(gone.as_deref(), removed);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Connected channel:** `Second` → none"
    )]);
}
