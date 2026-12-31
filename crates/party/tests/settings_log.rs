mod common;

use common::{globals, new_prompt};
use party::trivia::config;
use party::{PartyError, PromptKind, Rating, TriviaSettings, deck, settings};
use sqlx::PgPool;
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::mod_log::{Choice, Editor, LOG_TASK, LogPayload, Source, choose};
use zayden_app::parents::ensure_guild;
use zayden_app::tasks::ScheduledTasks;

const APP: i64 = 1001;
const GUILD: i64 = 10;
const SLOT: Slot = Slot::Zayden;
const KIND: PromptKind = PromptKind::Truth;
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

fn entry(area: &str, lines: &str) -> (String, String) {
    let text = format!("**By:** <@5> (`5`)\n**Settings:** {area}\n\n{lines}");
    ("Settings changed".to_owned(), text)
}

fn party_games(lines: &str) -> (String, String) {
    entry("Party games", lines)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_game_type_switched_off_or_on_is_logged_once(pool: PgPool) {
    setup(&pool).await;
    let off = [PromptKind::Joke, PromptKind::Dare];

    settings::set_disabled_kinds(&pool, GUILD, SLOT, &off, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [party_games(
        "**Dare:** on → off\n**Jokes:** on → off"
    )]);

    settings::set_disabled_kinds(&pool, GUILD, SLOT, &off, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), []);

    settings::set_disabled_kinds(&pool, GUILD, SLOT, &[PromptKind::Joke], BY)
        .await
        .unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [party_games("**Dare:** off → on")]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_question_of_the_day_is_logged_when_it_changes(pool: PgPool) {
    setup(&pool).await;
    let set = async |channel, hour| {
        settings::set_qotd(&pool, GUILD, SLOT, channel, hour, BY).await.unwrap();
        queued(&pool).await.unwrap()
    };

    assert_eq!(set(Some(71), Some(7)).await, [party_games(
        "**Question of the day channel:** none → <#71>\n\
         **Question of the day time:** none → 07:00 UTC"
    )]);
    assert_eq!(set(Some(71), Some(7)).await, []);
    assert_eq!(set(None, Some(7)).await, [party_games(
        "**Question of the day channel:** <#71> → none"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn trivia_settings_are_logged_when_they_change(pool: PgPool) {
    setup(&pool).await;
    let changed = TriviaSettings {
        reveal_secs: 3600,
        review_channel_id: Some(71),
        review_correct: true,
    };

    config::save(&pool, GUILD, SLOT, &changed, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "Trivia",
        "**Default reveal time:** 30s → 1h\n\
         **Staff review channel:** none → <#71>\n\
         **Post auto-correct answers:** off → on"
    )]);

    config::save(&pool, GUILD, SLOT, &changed, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_custom_prompt_is_logged_by_kind_and_number_only(pool: PgPool) {
    setup(&pool).await;

    let added =
        deck::add(&pool, GUILD, Rating::Teen, KIND, new_prompt("old"), SLOT, BY)
            .await
            .unwrap();
    let named = format!("Truth prompt `#{}`", added.id);
    assert_eq!(queued(&pool).await.unwrap(), [party_games(&format!(
        "**Added:** {named}"
    ))]);

    let update = async |body| {
        let new = new_prompt(body);
        deck::update(&pool, GUILD, Rating::Teen, added.id, new, SLOT, BY)
            .await
            .unwrap();
        queued(&pool).await.unwrap()
    };
    assert_eq!(update("old").await, []);
    assert_eq!(update("new").await, [party_games(&format!("**Edited:** {named}"))]);

    let switch = async |id, active| {
        deck::set_active(&pool, GUILD, Rating::Teen, id, active, SLOT, BY).await
    };
    for (active, label) in [(false, "Switched off"), (true, "Switched on")] {
        switch(added.id, active).await.unwrap();
        assert_eq!(queued(&pool).await.unwrap(), [party_games(&format!(
            "**{label}:** {named}"
        ))]);
        switch(added.id, active).await.unwrap();
        assert_eq!(queued(&pool).await.unwrap(), []);
    }

    let missing = switch(added.id + 1, false).await;
    assert!(matches!(missing, Err(PartyError::NotFound)));
    assert_eq!(queued(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_replacement_is_logged_when_it_changes_something(pool: PgPool) {
    setup(&pool).await;
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    let global = ids[0];
    let replace = async |body| {
        let new = new_prompt(body);
        let prompt =
            deck::replace(&pool, GUILD, Rating::Teen, global, new, SLOT, BY)
                .await
                .unwrap();
        (prompt.id, queued(&pool).await.unwrap())
    };
    let told = |id| {
        party_games(&format!(
            "**Edited:** Truth prompt `#{id}`, which replaces `#{global}`"
        ))
    };

    let (id, entries) = replace("first").await;
    assert_eq!(entries, [told(id)]);
    assert_eq!(replace("first").await, (id, vec![]));
    assert_eq!(replace("second").await, (id, vec![told(id)]));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn hiding_a_global_prompt_is_logged_once_each_way(pool: PgPool) {
    setup(&pool).await;
    let ids = globals(&pool, &[(Rating::Teen, KIND, "global")]).await.unwrap();
    let global = ids[0];

    for (hidden, label) in [(true, "Hidden"), (false, "Shown again")] {
        let set = async || {
            deck::set_hidden(&pool, GUILD, Rating::Teen, global, hidden, SLOT, BY)
                .await
                .unwrap();
            queued(&pool).await.unwrap()
        };
        assert_eq!(set().await, [party_games(&format!(
            "**{label}:** Truth prompt `#{global}`"
        ))]);
        assert_eq!(set().await, []);
    }
}
