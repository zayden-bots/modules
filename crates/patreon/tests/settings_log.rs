use patreon::TokenPair;
use patreon::store::{PatreonAnnounceRow, PatreonConnection};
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
    let text = format!("**By:** <@5> (`5`)\n**Settings:** Patreon\n\n{lines}");
    ("Settings changed".to_owned(), text)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_announcement_change_is_logged_without_the_message(pool: PgPool) {
    setup(&pool).await;

    for _ in 0..2 {
        PatreonAnnounceRow::upsert(&pool, GUILD, 71, false, Some("words"), BY)
            .await
            .unwrap();
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Announcement channel:** none → <#71>\n**Message:** set"
    )]);

    PatreonAnnounceRow::upsert(&pool, GUILD, 71, true, None, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Public posts only:** off → on\n**Message:** removed"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn ping_roles_and_the_removal_are_logged_once(pool: PgPool) {
    setup(&pool).await;
    PatreonAnnounceRow::upsert(&pool, GUILD, 71, false, None, BY).await.unwrap();
    queued(&pool).await.unwrap();

    for added in [true, false] {
        let result =
            PatreonAnnounceRow::add_ping_role(&pool, GUILD, 1, 10, BY).await;
        assert_eq!(result.unwrap(), added);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Pinged roles:** none → <@&1>"
    )]);

    for removed in [true, false] {
        let result = PatreonAnnounceRow::remove_ping_role(&pool, GUILD, 1, BY).await;
        assert_eq!(result.unwrap(), removed);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Pinged roles:** <@&1> → none"
    )]);

    for deleted in [true, false] {
        let result = PatreonAnnounceRow::delete(&pool, GUILD, BY).await;
        assert_eq!(result.unwrap(), deleted);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Announcement channel:** <#71> → none"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_connected_account_is_logged_by_its_name_and_never_its_tokens(
    pool: PgPool,
) {
    setup(&pool).await;
    let tokens = TokenPair {
        access_token: "access-secret".to_owned(),
        refresh_token: "refresh-secret".to_owned(),
        expires_in: 3600.0,
    };
    let connect = async |campaign, name| {
        let hook = Some(("hook", "hook-secret"));
        PatreonConnection::connect(&pool, GUILD, campaign, name, &tokens, hook, BY)
            .await
            .unwrap();
        queued(&pool).await.unwrap()
    };

    assert_eq!(connect("1", Some("Creator")).await, [entry(
        "**Connected account:** none → `Creator`"
    )]);
    assert_eq!(connect("1", Some("Creator")).await, []);
    assert_eq!(connect("2", None).await, [entry(
        "**Connected account:** `Creator` → connected"
    )]);

    for removed in [Some("2"), None] {
        let gone = PatreonConnection::delete(&pool, GUILD, BY).await.unwrap();
        assert_eq!(gone.as_deref(), removed);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Connected account:** connected → none"
    )]);
}
