use counting::automation::{Action, PRO_RULES, Trigger};
use counting::sequence::Sequence;
use counting::settings::{self, RulesPatch, TimeoutRole, UniqueRoleKind};
use counting::system::NumberSystem;
use counting::{CountingError, automation_store, filter, saves, store};
use sqlx::PgPool;
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::mod_log::{Choice, Editor, LOG_TASK, LogPayload, Source, choose};
use zayden_app::parents::ensure_guild;
use zayden_app::tasks::ScheduledTasks;

const APP: i64 = 1001;
const GUILD: i64 = 1;
const CHANNEL: i64 = 10;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

type TestResult = Result<(), Box<dyn std::error::Error>>;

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
    let head = "**By:** <@5> (`5`)\n**Settings:** Counting\n**Channel:** <#10>";
    ("Settings changed".to_owned(), format!("{head}\n\n{lines}"))
}

async fn counting_channel(pool: &PgPool) -> TestResult {
    setup(pool).await;
    settings::add_channel(pool, Slot::Zayden, GUILD, CHANNEL, true, BY).await?;
    queued(pool).await?;
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_channel_switched_on_or_off_is_logged_once(pool: PgPool) -> TestResult {
    setup(&pool).await;
    let add =
        || settings::add_channel(&pool, Slot::Zayden, GUILD, CHANNEL, true, BY);

    add().await?;
    assert_eq!(queued(&pool).await?, [entry("**Counting:** off → on")]);
    add().await?;
    assert_eq!(queued(&pool).await?, []);

    assert!(settings::remove_channel(&pool, GUILD, CHANNEL, BY).await?);
    assert_eq!(queued(&pool).await?, [entry("**Counting:** on → off")]);
    assert!(!settings::remove_channel(&pool, GUILD, CHANNEL, BY).await?);
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn changed_rules_are_logged_with_old_and_new_values(
    pool: PgPool,
) -> TestResult {
    counting_channel(&pool).await?;
    let patch = RulesPatch {
        cooldown_secs: Some(30),
        talking: Some(true),
        checkpoint_every: Some(100),
        ..RulesPatch::default()
    };

    settings::update_rules(&pool, GUILD, CHANNEL, patch, BY).await?;
    assert_eq!(queued(&pool).await?, [entry(
        "**Cooldown:** off → 30 seconds\n\
         **Checkpoint every:** off → 100\n\
         **Allow chatting after the number:** off → on"
    )]);
    settings::update_rules(&pool, GUILD, CHANNEL, patch, BY).await?;
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn goal_and_reward_roles_are_logged_by_name(pool: PgPool) -> TestResult {
    counting_channel(&pool).await?;

    settings::set_goal(&pool, GUILD, CHANNEL, Some(100), BY).await?;
    assert_eq!(queued(&pool).await?, [entry("**Goal:** none → 100")]);
    settings::set_goal(&pool, GUILD, CHANNEL, Some(100), BY).await?;
    assert_eq!(queued(&pool).await?, []);

    settings::set_fail_role(&pool, GUILD, CHANNEL, Some(6), 5, BY).await?;
    assert_eq!(queued(&pool).await?, [entry(
        "**Fail role:** none → <@&6>\n**Fail role time:** 0 min → 5 min"
    )]);

    let kind = UniqueRoleKind::LastCounter;
    settings::set_unique_role(&pool, GUILD, CHANNEL, kind, Some(7), BY).await?;
    assert_eq!(queued(&pool).await?, [entry("**Last counter role:** none → <@&7>")]);

    let timeout = TimeoutRole { role_id: 8, fails: 3, window_secs: 600, secs: 3600 };
    settings::set_timeout_role(&pool, GUILD, CHANNEL, Some(timeout), BY).await?;
    assert_eq!(queued(&pool).await?, [entry(
        "**Timeout role:** none → <@&8>\n\
         **Timeout:** none → after 3 ruins in 10 min, for 60 min"
    )]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn bypass_roles_are_logged_when_the_list_changes(pool: PgPool) -> TestResult {
    counting_channel(&pool).await?;

    settings::add_bypass_role(&pool, GUILD, CHANNEL, 500, BY).await?;
    assert_eq!(queued(&pool).await?, [entry("**Bypass roles:** none → <@&500>")]);
    settings::add_bypass_role(&pool, GUILD, CHANNEL, 500, BY).await?;
    assert_eq!(queued(&pool).await?, []);

    settings::remove_bypass_role(&pool, GUILD, CHANNEL, 500, BY).await?;
    assert_eq!(queued(&pool).await?, [entry("**Bypass roles:** <@&500> → none")]);
    settings::remove_bypass_role(&pool, GUILD, CHANNEL, 500, BY).await?;
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_webhook_switch_is_logged_without_its_token(pool: PgPool) -> TestResult {
    counting_channel(&pool).await?;
    let label = "**Repost counts through a webhook:**";

    let creds = Some((5, "s3cr3t"));
    settings::enable_webhook(&pool, GUILD, CHANNEL, creds, BY).await?;
    assert_eq!(queued(&pool).await?, [entry(&format!("{label} off → on"))]);
    settings::enable_webhook(&pool, GUILD, CHANNEL, None, BY).await?;
    assert_eq!(queued(&pool).await?, []);

    settings::disable_webhook(&pool, GUILD, CHANNEL, BY).await?;
    assert_eq!(queued(&pool).await?, [entry(&format!("{label} on → off"))]);
    settings::disable_webhook(&pool, GUILD, CHANNEL, BY).await?;
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn counts_are_logged_in_the_channel_number_system(pool: PgPool) -> TestResult {
    counting_channel(&pool).await?;
    let mode = |system, sequence| {
        store::set_mode(&pool, GUILD, CHANNEL, system, sequence, BY)
    };

    mode(Some(NumberSystem::Hex), None).await?;
    assert_eq!(queued(&pool).await?, [entry("**Number system:** Decimal → Hex")]);

    store::set_count(&pool, GUILD, CHANNEL, Some(11), BY).await?;
    assert_eq!(queued(&pool).await?, [entry("**Count:** 0 → b")]);
    store::set_count(&pool, GUILD, CHANNEL, Some(11), BY).await?;
    assert_eq!(queued(&pool).await?, []);

    mode(Some(NumberSystem::Decimal), Some(Sequence::Primes)).await?;
    assert_eq!(queued(&pool).await?, [entry(
        "**Number system:** Hex → Decimal\n\
         **Sequence:** Counting up from 1 → Primes\n\
         **Count:** b → 0"
    )]);
    mode(None, None).await?;
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn filters_are_logged_when_added_and_removed(pool: PgPool) -> TestResult {
    counting_channel(&pool).await?;

    let added = filter::add(&pool, GUILD, CHANNEL, "bad`word", BY).await?;
    assert_eq!(queued(&pool).await?, [entry("**Added:** filter `badword`")]);
    let again = filter::add(&pool, GUILD, CHANNEL, "bad`word", BY).await;
    assert!(matches!(again, Err(CountingError::FilterExists)), "{again:?}");
    assert_eq!(queued(&pool).await?, []);

    assert!(filter::remove(&pool, GUILD, CHANNEL, added.id, BY).await?);
    assert_eq!(queued(&pool).await?, [entry("**Removed:** filter `badword`")]);
    assert!(!filter::remove(&pool, GUILD, CHANNEL, added.id, BY).await?);
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn automations_are_logged_with_typed_text_in_code(pool: PgPool) -> TestResult {
    counting_channel(&pool).await?;
    let trigger = Trigger::Each(10);
    let action = Action::Message("`@everyone` **hi**".to_owned());
    let text = "automation: every 10 counts → send `@everyone **hi**`";

    let id = automation_store::add_rule(
        &pool, GUILD, CHANNEL, &trigger, &action, PRO_RULES, BY,
    )
    .await?;
    assert_eq!(queued(&pool).await?, [entry(&format!("**Added:** {text}"))]);

    assert!(automation_store::remove_rule(&pool, GUILD, CHANNEL, id, BY).await?);
    assert_eq!(queued(&pool).await?, [entry(&format!("**Removed:** {text}"))]);
    assert!(!automation_store::remove_rule(&pool, GUILD, CHANNEL, id, BY).await?);
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_unreadable_automation_is_named_by_its_id(pool: PgPool) -> TestResult {
    counting_channel(&pool).await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO counting_rules (channel_id, trigger_kind, n, action_kind, pattern)
        VALUES ($1, 'regex', 0, 'pin', '(') RETURNING id",
        CHANNEL
    )
    .fetch_one(&pool)
    .await?;

    assert!(automation_store::remove_rule(&pool, GUILD, CHANNEL, id, BY).await?);
    let line = format!("**Removed:** automation: rule `{id}`");
    assert_eq!(queued(&pool).await?, [entry(&line)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_live_board_is_logged_when_it_moves(pool: PgPool) -> TestResult {
    counting_channel(&pool).await?;
    let post = |target| {
        automation_store::upsert_liveboard(&pool, GUILD, CHANNEL, target, BY)
    };

    post(500).await?;
    assert_eq!(queued(&pool).await?, [entry("**Live board:** none → <#500>")]);
    post(500).await?;
    assert_eq!(queued(&pool).await?, []);
    post(600).await?;
    assert_eq!(queued(&pool).await?, [entry("**Live board:** <#500> → <#600>")]);

    automation_store::delete_liveboard(&pool, GUILD, CHANNEL, BY).await?;
    assert_eq!(queued(&pool).await?, [entry("**Live board:** <#600> → none")]);
    automation_store::delete_liveboard(&pool, GUILD, CHANNEL, BY).await?;
    assert_eq!(queued(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_save_cap_is_logged_for_the_bot_it_belongs_to(
    pool: PgPool,
) -> TestResult {
    setup(&pool).await;
    let told = |bot: &str, cap: i16| {
        let text = format!(
            "**By:** <@5> (`5`)\n**Settings:** Counting{bot}\n\n\
             **Most saves the server can hold:** 2 → {cap}"
        );
        ("Settings changed".to_owned(), text)
    };

    saves::set_cap(&pool, Slot::Zayden, GUILD, 4, BY).await?;
    assert_eq!(queued(&pool).await?, [told("", 4)]);
    saves::set_cap(&pool, Slot::Zayden, GUILD, 4, BY).await?;
    assert_eq!(queued(&pool).await?, []);

    saves::set_cap(&pool, Slot::Maria, GUILD, 3, BY).await?;
    assert_eq!(queued(&pool).await?, [told("\n**Bot:** Maria", 3)]);
    Ok(())
}
