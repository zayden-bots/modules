use reaction_roles::ReactionRole;
use serenity::all::{GenericChannelId, GuildId, MessageId, RoleId};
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
    let head = "**By:** <@5> (`5`)\n**Settings:** Reaction roles";
    ("Settings changed".to_owned(), format!("{head}\n\n{lines}"))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_reaction_role_is_logged_when_it_is_added_or_removed(pool: PgPool) {
    setup(&pool).await;
    let guild = GuildId::new(GUILD.cast_unsigned());
    let (channel, message) = (GenericChannelId::new(20), MessageId::new(30));
    let add = async || {
        let role = RoleId::new(40);
        let emoji = "\u{2705}";
        ReactionRole::create(&pool, guild, channel, message, role, emoji, BY)
            .await
            .unwrap();
        queued(&pool).await.unwrap()
    };
    let remove = async || {
        let emoji = "\u{2705}";
        let removed =
            ReactionRole::delete(&pool, guild, channel, message, emoji, BY)
                .await
                .unwrap();
        (removed, queued(&pool).await.unwrap())
    };
    let line = "`\u{2705}` gives <@&40> on https://discord.com/channels/10/20/30";

    assert_eq!(add().await, [entry(&format!("**Added:** {line}"))]);
    assert_eq!(add().await, []);
    let told = vec![entry(&format!("**Removed:** {line}"))];
    assert_eq!(remove().await, (true, told));
    assert_eq!(remove().await, (false, vec![]));
}
