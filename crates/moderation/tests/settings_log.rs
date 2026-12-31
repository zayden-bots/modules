use moderation::rules::{self, Reordered};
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
    let head = "**By:** <@5> (`5`)\n**Settings:** Server rules";
    ("Settings changed".to_owned(), format!("{head}\n\n{lines}"))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rules_embed_is_logged_without_its_description(pool: PgPool) {
    setup(&pool).await;
    let configure = async || {
        let (title, text) = (Some("Ground rules"), Some("Read `these` first"));
        rules::configure(&pool, GUILD, 71, title, text, Some(0x0000_ff00), BY)
            .await
            .unwrap();
        queued(&pool).await.unwrap()
    };

    assert_eq!(configure().await, [entry(
        "**Channel:** none → <#71>\n\
         **Title:** `Server Rules` → `Ground rules`\n\
         **Description:** set\n\
         **Colour:** #FF0000 → #00FF00"
    )]);
    assert_eq!(configure().await, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_rule_is_logged_when_it_is_added_edited_or_removed(pool: PgPool) {
    setup(&pool).await;

    assert_eq!(rules::add(&pool, GUILD, "Be kind", "Please.", BY).await.unwrap(), 1);
    assert_eq!(queued(&pool).await.unwrap(), [entry("**Added:** rule 1 `Be kind`")]);

    let edit = async |position| {
        let (title, body) = (Some("Be nice"), Some("Always."));
        let found =
            rules::edit(&pool, GUILD, position, title, body, BY).await.unwrap();
        (found, queued(&pool).await.unwrap())
    };
    let edited = entry(
        "**Edited:** rule 1 `Be nice`\n\
         **Title:** `Be kind` → `Be nice`\n\
         **Text:** changed",
    );
    assert_eq!(edit(1).await, (true, vec![edited]));
    assert_eq!(edit(1).await, (true, vec![]));
    assert_eq!(edit(2).await, (false, vec![]));

    let remove = async || {
        let found = rules::remove(&pool, GUILD, 1, BY).await.unwrap();
        (found, queued(&pool).await.unwrap())
    };
    let removed = entry("**Removed:** rule 1 `Be nice`");
    assert_eq!(remove().await, (true, vec![removed]));
    assert_eq!(remove().await, (false, vec![]));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_moved_rule_is_logged_with_where_it_went(pool: PgPool) {
    setup(&pool).await;
    for title in ["First", "Second", "Third"] {
        rules::add(&pool, GUILD, title, "text", BY).await.unwrap();
    }
    queued(&pool).await.unwrap();
    let reorder = async |from, to| {
        let outcome = rules::reorder(&pool, GUILD, from, to, BY).await.unwrap();
        (outcome, queued(&pool).await.unwrap())
    };

    let moved = entry("**Moved:** rule `Third` from 3 to 1");
    assert_eq!(reorder(3, 1).await, (Reordered::Moved { to: 1 }, vec![moved]));
    assert_eq!(reorder(1, 1).await, (Reordered::AlreadyThere, vec![]));
    assert_eq!(reorder(9, 1).await, (Reordered::NoSuchRule, vec![]));
}
