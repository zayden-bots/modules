#[path = "common/defs.rs"]
mod defs;

use contracts::{BoardPeriod, ScopeKind};
use defs::MEMBERS;
use leaderboard::podium::{self, Added, NewRule};
use leaderboard::posts::{self, NewLive, Payout};
use sqlx::PgPool;
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::mod_log::{Choice, Editor, LOG_TASK, LogPayload, Source, choose};
use zayden_app::parents::ensure_guild;
use zayden_app::tasks::ScheduledTasks;

const APP: i64 = 1001;
const GUILD: i64 = 10;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
const PAYOUT: Payout<'static> =
    Payout { key: "fake.draw", period: BoardPeriod::Week, name: "Lottery" };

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

fn entry(line: &str) -> (String, String) {
    let text = format!("**By:** <@5> (`5`)\n**Settings:** Leaderboards\n\n{line}");
    ("Settings changed".to_owned(), text)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_winner_reward_is_logged_when_it_is_added_and_removed(pool: PgPool) {
    setup(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;
    let rule = NewRule {
        board: &MEMBERS,
        channel_id: Some(3),
        period: BoardPeriod::Week,
        places: 3,
        role_id: Some(1),
        announce_channel_id: Some(2),
    };

    let saved = podium::add(&mut conn, GUILD, zayden, &rule, BY).await.unwrap();
    let Added::Saved(id) = saved else {
        panic!("{saved:?}");
    };
    let text = "top 3 of Points (weekly) in <#3> get <@&1>, announced in <#2>";
    assert_eq!(queued(&pool).await.unwrap(), [entry(&format!("**Added:** {text}"))]);
    let again = podium::add(&mut conn, GUILD, zayden, &rule, BY).await.unwrap();
    assert_eq!(again, Added::Exists);
    assert_eq!(queued(&pool).await.unwrap(), []);

    for removes in [true, false] {
        let removed = podium::remove(&mut conn, GUILD, zayden, id, &[&MEMBERS], BY)
            .await
            .unwrap();
        assert_eq!(removed, removes);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(&format!(
        "**Removed:** {text}"
    ))]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn parts_that_are_not_set_are_left_out_and_unknown_boards_go_by_key(
    pool: PgPool,
) {
    setup(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;
    let rule = NewRule {
        board: &MEMBERS,
        channel_id: None,
        period: BoardPeriod::Month,
        places: 1,
        role_id: None,
        announce_channel_id: Some(2),
    };
    let saved = podium::add(&mut conn, GUILD, zayden, &rule, BY).await.unwrap();
    let Added::Saved(id) = saved else {
        panic!("{saved:?}");
    };
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Added:** top 1 of Points (monthly), announced in <#2>"
    )]);

    assert!(podium::remove(&mut conn, GUILD, zayden, id, &[], BY).await.unwrap());

    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Removed:** top 1 of `fake.points` (monthly), announced in <#2>"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_live_board_is_logged_when_it_is_added_and_removed(pool: PgPool) {
    setup(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;
    let post = NewLive {
        board: &MEMBERS,
        scope: ScopeKind::Server,
        scope_channel_id: None,
        period: BoardPeriod::Week,
        channel_id: 2,
    };
    let names = [(MEMBERS.key, MEMBERS.label)];

    let saved = posts::add_live(&mut conn, GUILD, zayden, &post, BY).await.unwrap();
    let Added::Saved(id) = saved else {
        panic!("{saved:?}");
    };
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Added:** live board Points (weekly) in <#2>"
    )]);
    let again = posts::add_live(&mut conn, GUILD, zayden, &post, BY).await.unwrap();
    assert_eq!(again, Added::Exists);
    assert_eq!(queued(&pool).await.unwrap(), []);

    for removes in [true, false] {
        let removed =
            posts::remove(&mut conn, GUILD, zayden, id, &names, BY).await.unwrap();
        assert_eq!(removed, removes);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Removed:** live board Points (weekly) in <#2>"
    )]);

    let ranked =
        NewLive { scope: ScopeKind::Channel, scope_channel_id: Some(3), ..post };
    let _added =
        posts::add_live(&mut conn, GUILD, zayden, &ranked, BY).await.unwrap();
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Added:** live board Points (weekly) in <#2>, ranked in <#3>"
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_results_channel_is_logged_when_it_moves_and_when_it_goes(pool: PgPool) {
    setup(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let zayden = Slot::Zayden;

    for channel in [2, 3] {
        for _ in 0..2 {
            posts::set_results(&mut conn, GUILD, zayden, PAYOUT, channel, BY)
                .await
                .unwrap();
        }
        assert_eq!(queued(&pool).await.unwrap(), [entry(&format!(
            "**Edited:** results of Lottery go to <#{channel}>"
        ))]);
    }

    let id = posts::results(&pool, GUILD, zayden).await.unwrap()[0].id;
    let names = [(PAYOUT.key, PAYOUT.name)];
    for removes in [true, false] {
        let removed =
            posts::remove(&mut conn, GUILD, zayden, id, &names, BY).await.unwrap();
        assert_eq!(removed, removes);
    }
    assert_eq!(queued(&pool).await.unwrap(), [entry(
        "**Removed:** results of Lottery in <#3>"
    )]);
}
