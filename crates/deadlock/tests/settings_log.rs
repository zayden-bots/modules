use deadlock::db::announce::PatchAnnounceRow;
use deadlock::db::{squad_channel, summary_channel};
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
    let text = format!("**By:** <@5> (`5`)\n**Settings:** Deadlock\n\n{lines}");
    ("Settings changed".to_owned(), text)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn patch_note_changes_are_logged_without_the_message(pool: PgPool) {
    setup(&pool).await;

    for _ in 0..2 {
        PatchAnnounceRow::upsert(&pool, GUILD, 71, Some("words"), false, BY)
            .await
            .unwrap();
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Announcement channel:** none → <#71>\n**Message:** set"
    )]);

    PatchAnnounceRow::upsert(&pool, GUILD, 71, None, true, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Message:** removed\n**Also announce Steam news:** off → on"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn ping_roles_and_the_removal_are_logged_once(pool: PgPool) {
    setup(&pool).await;
    PatchAnnounceRow::upsert(&pool, GUILD, 71, None, false, BY).await.unwrap();
    queued(&pool).await.unwrap();

    for added in [true, false] {
        let result = PatchAnnounceRow::add_ping_role(&pool, GUILD, 1, 10, BY).await;
        assert_eq!(result.unwrap(), added);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Pinged roles:** none → <@&1>"
    )]);

    for removed in [true, false] {
        let result = PatchAnnounceRow::remove_ping_role(&pool, GUILD, 1, BY).await;
        assert_eq!(result.unwrap(), removed);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Pinged roles:** <@&1> → none"
    )]);

    for deleted in [true, false] {
        let result = PatchAnnounceRow::delete(&pool, GUILD, BY).await;
        assert_eq!(result.unwrap(), deleted);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Announcement channel:** <#71> → none"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_summary_and_squad_channels_are_logged(pool: PgPool) {
    setup(&pool).await;

    for _ in 0..2 {
        summary_channel::upsert(&pool, GUILD, 71, BY).await.unwrap();
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Summary channel:** none → <#71>"
    )]);
    for deleted in [true, false] {
        let result = summary_channel::delete(&pool, GUILD, BY).await;
        assert_eq!(result.unwrap(), deleted);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Summary channel:** <#71> → none"
    )]);

    for _ in 0..2 {
        squad_channel::upsert(&pool, GUILD, 72, BY).await.unwrap();
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Squad channel:** none → <#72>"
    )]);
    for deleted in [true, false] {
        let result = squad_channel::delete(&pool, GUILD, BY).await;
        assert_eq!(result.unwrap(), deleted);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Squad channel:** <#72> → none"
    )]);
}
