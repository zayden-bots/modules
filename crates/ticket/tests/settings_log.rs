use sqlx::PgPool;
use ticket::{
    FaqArticle,
    GuildId,
    HelperLinks,
    NewArticle,
    RoleId,
    SupportRoles,
    UserId,
};
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::mod_log::{Choice, Editor, LOG_TASK, LogPayload, Source, choose};
use zayden_app::parents::ensure_guild;
use zayden_app::tasks::ScheduledTasks;

const APP: i64 = 1001;
const GUILD: i64 = 10;
const SERVER: GuildId = GuildId::new(10);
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

fn entry(area: &str, line: &str) -> (String, String) {
    let text = format!("**By:** <@5> (`5`)\n**Settings:** {area}\n\n{line}");
    ("Settings changed".to_owned(), text)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_support_role_is_logged_once_each_way(pool: PgPool) {
    setup(&pool).await;
    let role = RoleId::new(1);

    for added in [true, false] {
        let result = SupportRoles::add(&pool, SERVER, role, BY).await;
        assert_eq!(result.unwrap(), added);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "Support",
        "**Added:** support role <@&1>"
    )]);

    for removed in [true, false] {
        let result = SupportRoles::remove(&pool, SERVER, role, BY).await;
        assert_eq!(result.unwrap(), removed);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "Support",
        "**Removed:** support role <@&1>"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_support_link_is_logged_when_it_is_new_changed_or_gone(pool: PgPool) {
    setup(&pool).await;
    let user = UserId::new(1);
    let set = async |link| {
        HelperLinks::set(&pool, SERVER, user, link, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };

    assert_eq!(set("https://one.test").await, [entry(
        "Support",
        "**Added:** support link of <@1> `https://one.test`"
    )]);
    assert_eq!(set("https://one.test").await, []);
    assert_eq!(set("https://two.test").await, [entry(
        "Support",
        "**Edited:** support link of <@1> `https://two.test`"
    )]);

    for removed in [true, false] {
        let result = HelperLinks::remove(&pool, SERVER, user, BY).await;
        assert_eq!(result.unwrap(), removed);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "Support",
        "**Removed:** support link of <@1> `https://two.test`"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_article_is_logged_by_its_title(pool: PgPool) {
    setup(&pool).await;
    let first = NewArticle {
        title: "Radarr",
        summary: "summary",
        content: "body",
        category: None,
        tags: &[],
    };
    let edit = async |id, article| {
        FaqArticle::update(&pool, GUILD, id, article, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };

    let id = FaqArticle::create(&pool, GUILD, first, BY).await.unwrap().id;
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "FAQ articles",
        "**Added:** `Radarr`"
    )]);

    assert_eq!(edit(id, first).await, []);
    let body = NewArticle { content: "new body", ..first };
    assert_eq!(edit(id, body).await, [entry(
        "FAQ articles",
        "**Edited:** `Radarr`"
    )]);
    let renamed = NewArticle { title: "Sonarr", ..body };
    assert_eq!(edit(id, renamed).await, [entry(
        "FAQ articles",
        "**Edited:** `Sonarr` (was `Radarr`)"
    )]);

    for removed in [true, false] {
        let result = FaqArticle::remove(&pool, GUILD, id, BY).await;
        assert_eq!(result.unwrap(), removed);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "FAQ articles",
        "**Removed:** `Sonarr`"
    )]);
}
