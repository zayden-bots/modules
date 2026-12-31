use contracts::StatInfo;
use milestones::badges::{self, NewBadge};
use milestones::rules::{self, Added, Milestone, NewRule};
use sqlx::PgPool;
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::mod_log::{Choice, Editor, LOG_TASK, LogPayload, Source, choose};
use zayden_app::parents::ensure_guild;
use zayden_app::tasks::ScheduledTasks;

const APP: i64 = 1001;
const GUILD: i64 = 10;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
const LEVEL: StatInfo = StatInfo {
    key: "levels.level",
    label: "Level",
    prefix: "Level ",
    suffix: "",
    flag: false,
};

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
    let text = format!("**By:** <@5> (`5`)\n**Settings:** Milestones\n\n{lines}");
    ("Settings changed".to_owned(), text)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_rule_is_logged_when_it_is_added_and_removed(pool: PgPool) {
    setup(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;
    let rule = NewRule { stat: &LEVEL, threshold: 10, role_id: 1, sticky: true };

    let saved = rules::add(&mut conn, GUILD, zayden, &rule, BY).await.unwrap();
    let Added::Saved(id) = saved else {
        panic!("{saved:?}");
    };
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Added:** Level 10 gives <@&1>"
    )]);
    let again = rules::add(&mut conn, GUILD, zayden, &rule, BY).await.unwrap();
    assert_eq!(again, Added::Exists);
    assert_eq!(queued(&pool).await.unwrap(), []);

    for removes in [true, false] {
        let removed =
            rules::remove(&mut conn, GUILD, zayden, id, &[LEVEL], BY).await.unwrap();
        assert_eq!(removed, removes);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Removed:** Level 10 gives <@&1>"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn each_rule_of_a_milestone_is_named_when_they_go(pool: PgPool) {
    setup(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;
    let rule = NewRule { stat: &LEVEL, threshold: 10, role_id: 1, sticky: false };
    let _added = rules::add(&mut conn, GUILD, zayden, &rule, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Added:** Level 10 gives <@&1>, until a higher one is reached"
    )]);
    let second = NewRule { role_id: 2, sticky: true, ..rule };
    let _added = rules::add(&mut conn, GUILD, zayden, &second, BY).await.unwrap();
    queued(&pool).await.unwrap();

    let at = Milestone { stat: LEVEL.key, threshold: 10, role: None };
    let removed =
        rules::remove_at(&mut conn, GUILD, zayden, at, &[], BY).await.unwrap();

    assert_eq!(removed, 2);
    let entries = queued(&pool).await.unwrap();
    let [(_, text)] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    let mut lines: Vec<_> = text.lines().skip(3).collect();
    lines.sort_unstable();
    assert_eq!(lines, [
        "**Removed:** `levels.level` 10 gives <@&1>, until a higher one is reached",
        "**Removed:** `levels.level` 10 gives <@&2>",
    ]);
    let none =
        rules::remove_at(&mut conn, GUILD, zayden, at, &[], BY).await.unwrap();
    assert_eq!(none, 0);
    assert_eq!(queued(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_badge_is_logged_when_it_is_added_and_removed(pool: PgPool) {
    setup(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;
    let badge = NewBadge {
        guild: GUILD,
        slot: zayden,
        stat: &LEVEL,
        threshold: 10,
        name: "Regular",
        colour: 0,
    };

    let id = badges::add(&mut conn, &badge, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Added:** badge `Regular` for Level 10"
    )]);
    badges::add(&mut conn, &badge, BY).await.unwrap_err();
    assert_eq!(queued(&pool).await.unwrap(), []);

    for removes in [true, false] {
        let removed = badges::remove(&mut conn, GUILD, zayden, id, &[LEVEL], BY)
            .await
            .unwrap();
        assert_eq!(removed, removes);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Removed:** badge `Regular` for Level 10"
    )]);
}
