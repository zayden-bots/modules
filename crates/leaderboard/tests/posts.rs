#[path = "common/apps.rs"]
mod apps;
#[path = "common/defs.rs"]
mod defs;
#[path = "common/discord.rs"]
mod discord;
#[path = "common/faults.rs"]
mod faults;
#[path = "common/provider.rs"]
mod provider;
#[path = "common/queue.rs"]
mod queue;

use apps::{ZAYDEN_APP, register_apps};
use contracts::privacy::LEADERBOARDS;
use contracts::{BoardDef, BoardPeriod, Place, ScopeKind};
use defs::{BASE, MEMBERS};
use discord::{Call, Discord, FIRST_MESSAGE, Route, lock};
use leaderboard::LeaderboardError;
use leaderboard::names::Names;
use leaderboard::podium::Added;
use leaderboard::posts::{
    self,
    LivePost,
    MessageRef,
    NewLive,
    Payout,
    Publisher,
    ResultsPost,
};
use leaderboard::tasks::{GUILD as GUILD_TASK, GuildPayload, TAKE_DOWN};
use provider::{Fake, entry};
use queue::take_tasks;
use serde_json::{Value, json};
use serenity::all::{GenericChannelId, GuildId};
use sqlx::PgPool;
use tokio::sync::oneshot;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;
use zayden_app::privacy::set;
use zayden_core::EmojiCache;

const GUILD: i64 = 10;
const CHANNEL: i64 = 600;
const RANKED: i64 = 700;
const POSTED: u64 = CHANNEL.cast_unsigned();
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

static NARROW: BoardDef = BoardDef {
    key: "fake.narrow",
    scopes: &[ScopeKind::Server],
    periods: &[BoardPeriod::Week],
    ..BASE
};

const fn server_post(period: BoardPeriod) -> NewLive {
    NewLive {
        board: &MEMBERS,
        scope: ScopeKind::Server,
        scope_channel_id: None,
        period,
        channel_id: CHANNEL,
    }
}

const fn channel_post() -> NewLive {
    NewLive {
        scope: ScopeKind::Channel,
        scope_channel_id: Some(RANKED),
        ..server_post(BoardPeriod::All)
    }
}

async fn add(pool: &PgPool, slot: Slot, post: &NewLive) -> sqlx::Result<Added> {
    let mut conn = pool.acquire().await?;
    posts::add_live(&mut conn, GUILD, slot, post, BY).await
}

async fn drop_post(
    pool: &PgPool,
    guild: i64,
    slot: Slot,
    id: i64,
) -> sqlx::Result<bool> {
    let mut conn = pool.acquire().await?;
    posts::remove(&mut conn, guild, slot, id, &[], BY).await
}

async fn set_results(pool: &PgPool, channel: i64) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    let payout =
        Payout { key: "fake.weekly", period: BoardPeriod::Week, name: "Draw" };
    posts::set_results(&mut conn, GUILD, Slot::Zayden, payout, channel, BY).await
}

async fn saved(pool: &PgPool) -> sqlx::Result<Vec<LivePost>> {
    posts::live(pool, GUILD, Slot::Zayden).await
}

/// The only live post.
async fn only(pool: &PgPool) -> sqlx::Result<LivePost> {
    let mut posts = saved(pool).await?;
    match (posts.pop(), posts.is_empty()) {
        (Some(post), true) => Ok(post),
        _ => Err(sqlx::Error::Protocol("expected one live post".to_owned())),
    }
}

async fn queued(pool: &PgPool) -> sqlx::Result<i64> {
    sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM scheduled_tasks"#)
        .fetch_one(pool)
        .await
}

async fn clear_queue(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM scheduled_tasks").execute(pool).await?;
    Ok(())
}

/// Refreshes `post` as the guild task does, with no names cached.
async fn refresh(
    discord: &Discord,
    pool: &PgPool,
    board: &Fake,
    post: &LivePost,
) -> leaderboard::Result<()> {
    let (names, emojis) = (Names::new(), EmojiCache::default());
    let publisher = Publisher {
        http: &discord.http,
        pool,
        names: &names,
        emojis: &emojis,
        slot: Slot::Zayden,
    };
    publisher.refresh(post, board, &MEMBERS).await
}

fn calls(requests: &[(Call, Value)]) -> Vec<Call> {
    requests.iter().map(|(call, _)| *call).collect()
}

fn description(body: &Value) -> &str {
    body.pointer("/embeds/0/description").and_then(Value::as_str).unwrap_or_default()
}

/// A board with one entry, shown by a saved post.
async fn published(discord: &Discord, pool: &PgPool) -> leaderboard::Result<Fake> {
    let board = Fake::default();
    board.set(BoardPeriod::All, None, vec![entry(100, 5)]);
    let added = add(pool, Slot::Zayden, &server_post(BoardPeriod::All)).await?;
    assert!(matches!(added, Added::Saved(_)), "{added:?}");
    refresh(discord, pool, &board, &only(pool).await?).await?;
    Ok(board)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_live_saves_and_queues_a_run(pool: PgPool) {
    register_apps(&pool).await.unwrap();

    let added = add(&pool, Slot::Zayden, &channel_post()).await.unwrap();

    let Added::Saved(id) = added else {
        panic!("not saved: {added:?}");
    };
    let guild = GuildId::new(GUILD.cast_unsigned());
    assert_eq!(saved(&pool).await.unwrap(), [LivePost {
        id,
        board: "fake.points".to_owned(),
        place: Place::Channel {
            guild,
            channel: GenericChannelId::new(RANKED.cast_unsigned()),
        },
        period: BoardPeriod::All,
        channel_id: CHANNEL,
        message_id: None,
        content_hash: None,
    }]);
    let tasks = take_tasks::<GuildPayload>(&pool, GUILD_TASK).await.unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].application, ZAYDEN_APP);
    assert_eq!(tasks[0].payload, GuildPayload { guild: GUILD });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_live_refuses_a_repeat_and_a_fourth_board(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let first = server_post(BoardPeriod::All);
    let added = add(&pool, Slot::Zayden, &first).await.unwrap();
    assert!(matches!(added, Added::Saved(_)), "{added:?}");
    clear_queue(&pool).await.unwrap();

    let elsewhere = NewLive { channel_id: CHANNEL + 1, ..first };
    let again = add(&pool, Slot::Zayden, &elsewhere).await.unwrap();
    assert_eq!(again, Added::Exists);
    assert_eq!(queued(&pool).await.unwrap(), 0);

    for post in [server_post(BoardPeriod::Week), channel_post()] {
        let added = add(&pool, Slot::Zayden, &post).await.unwrap();
        assert!(matches!(added, Added::Saved(_)), "{added:?}");
    }
    clear_queue(&pool).await.unwrap();

    let fourth = server_post(BoardPeriod::Month);
    assert_eq!(add(&pool, Slot::Zayden, &fourth).await.unwrap(), Added::Full);
    assert_eq!(add(&pool, Slot::Zayden, &first).await.unwrap(), Added::Exists);
    assert_eq!(saved(&pool).await.unwrap().len(), 3);
    assert_eq!(queued(&pool).await.unwrap(), 0);
    let other_slot = add(&pool, Slot::Maria, &fourth).await.unwrap();
    assert!(matches!(other_slot, Added::Saved(_)), "{other_slot:?}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn add_live_refuses_what_a_board_does_not_offer(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let all = server_post(BoardPeriod::All);
    let narrow = NewLive { board: &NARROW, ..server_post(BoardPeriod::Week) };

    for (case, post) in [
        ("a scope it lacks", NewLive { scope: ScopeKind::Global, ..all }),
        ("a period it lacks", NewLive { period: BoardPeriod::Month, ..narrow }),
        ("a channel on a server-only board", NewLive {
            scope: ScopeKind::Channel,
            scope_channel_id: Some(RANKED),
            ..narrow
        }),
        ("a channel scope without a channel", NewLive {
            scope: ScopeKind::Channel,
            ..all
        }),
        ("a server scope with a channel", NewLive {
            scope_channel_id: Some(RANKED),
            ..all
        }),
    ] {
        let added = add(&pool, Slot::Zayden, &post).await.unwrap();
        assert_eq!(added, Added::Invalid, "{case}");
    }

    assert_eq!(saved(&pool).await.unwrap(), []);
    assert_eq!(queued(&pool).await.unwrap(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn set_results_moves_the_channel_outside_the_live_limit(pool: PgPool) {
    register_apps(&pool).await.unwrap();

    set_results(&pool, 11).await.unwrap();
    set_results(&pool, 22).await.unwrap();

    let results = posts::results(&pool, GUILD, Slot::Zayden).await.unwrap();
    let [ResultsPost { payout, channel_id, .. }] = results.as_slice() else {
        panic!("one results post: {results:?}");
    };
    assert_eq!((payout.as_str(), *channel_id), ("fake.weekly", 22));
    assert_eq!(saved(&pool).await.unwrap(), []);

    for post in [
        server_post(BoardPeriod::All),
        server_post(BoardPeriod::Week),
        server_post(BoardPeriod::Month),
    ] {
        let added = add(&pool, Slot::Zayden, &post).await.unwrap();
        assert!(matches!(added, Added::Saved(_)), "{added:?}");
    }
    let fourth = add(&pool, Slot::Zayden, &channel_post()).await.unwrap();
    assert_eq!(fourth, Added::Full);
    set_results(&pool, 33).await.unwrap();
    let results = posts::results(&pool, GUILD, Slot::Zayden).await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].channel_id, 33);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn remove_takes_down_only_a_sent_message(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let Added::Saved(sent) =
        add(&pool, Slot::Zayden, &server_post(BoardPeriod::All)).await.unwrap()
    else {
        panic!("not saved");
    };
    let Added::Saved(unsent) =
        add(&pool, Slot::Zayden, &server_post(BoardPeriod::Week)).await.unwrap()
    else {
        panic!("not saved");
    };
    sqlx::query!("UPDATE board_posts SET message_id = 888 WHERE id = $1", sent)
        .execute(&pool)
        .await
        .unwrap();
    clear_queue(&pool).await.unwrap();

    for (guild, slot) in [(GUILD + 1, Slot::Zayden), (GUILD, Slot::Maria)] {
        assert!(!drop_post(&pool, guild, slot, sent).await.unwrap());
    }
    assert!(drop_post(&pool, GUILD, Slot::Zayden, unsent).await.unwrap());
    assert_eq!(queued(&pool).await.unwrap(), 0);
    assert_eq!(only(&pool).await.unwrap().id, sent);

    assert!(drop_post(&pool, GUILD, Slot::Zayden, sent).await.unwrap());

    assert_eq!(saved(&pool).await.unwrap(), []);
    assert_eq!(queued(&pool).await.unwrap(), 1);
    let tasks = take_tasks::<MessageRef>(&pool, TAKE_DOWN).await.unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].application, ZAYDEN_APP);
    assert_eq!(tasks[0].key, "leaderboard:take_down:888");
    assert_eq!(tasks[0].payload, MessageRef {
        guild: GUILD,
        channel: CHANNEL,
        message: 888,
    });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn refresh_posts_once_and_edits_on_a_change(pool: PgPool) {
    let discord = Discord::start().await;
    let board = Fake::default();
    board.set(BoardPeriod::All, None, vec![entry(100, 5), entry(101, 4)]);
    let added =
        add(&pool, Slot::Zayden, &server_post(BoardPeriod::All)).await.unwrap();
    assert!(matches!(added, Added::Saved(_)), "{added:?}");

    refresh(&discord, &pool, &board, &only(&pool).await.unwrap()).await.unwrap();

    let requests = discord.requests();
    assert_eq!(calls(&requests), [Call::Send { channel: POSTED }]);
    let body = &requests[0].1;
    assert_eq!(body["embeds"][0]["title"], "🏁 Points · This server");
    assert_eq!(description(body), "🥇 <@100> — 5 pts\n🥈 <@101> — 4 pts");
    assert_eq!(body["allowed_mentions"]["parse"], json!([]));
    let first = only(&pool).await.unwrap();
    assert_eq!(first.message_id, Some(FIRST_MESSAGE.cast_signed()));
    assert!(first.content_hash.is_some());

    refresh(&discord, &pool, &board, &first).await.unwrap();

    assert_eq!(discord.requests(), []);
    assert_eq!(only(&pool).await.unwrap(), first);

    board.set(BoardPeriod::All, None, vec![entry(101, 9), entry(100, 5)]);
    refresh(&discord, &pool, &board, &first).await.unwrap();

    let requests = discord.requests();
    assert_eq!(calls(&requests), [Call::Edit {
        channel: POSTED,
        message: FIRST_MESSAGE,
    }]);
    let body = &requests[0].1;
    assert_eq!(description(body), "🥇 <@101> — 9 pts\n🥈 <@100> — 5 pts");
    assert_eq!(body["allowed_mentions"]["parse"], json!([]));
    let second = only(&pool).await.unwrap();
    assert_eq!(second.message_id, first.message_id);
    assert_ne!(second.content_hash, first.content_hash);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_live_board_follows_a_members_choice(pool: PgPool) {
    let discord = Discord::start().await;
    let board = published(&discord, &pool).await.unwrap();
    let post = only(&pool).await.unwrap();
    assert_eq!(description(&discord.requests()[0].1), "🥇 <@100> — 5 pts");

    for (shown, text) in
        [(false, "🥇 Hidden member — 5 pts"), (true, "🥇 <@100> — 5 pts")]
    {
        let mut conn = pool.acquire().await.unwrap();
        set(&mut conn, 100, &[(LEADERBOARDS.key, shown)]).await.unwrap();
        drop(conn);

        let current = only(&pool).await.unwrap();
        refresh(&discord, &pool, &board, &current).await.unwrap();

        let requests = discord.requests();
        assert_eq!(calls(&requests), [Call::Edit {
            channel: POSTED,
            message: FIRST_MESSAGE,
        }]);
        assert_eq!(description(&requests[0].1), text);
    }
    assert_eq!(only(&pool).await.unwrap(), post);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_deleted_message_is_posted_again(pool: PgPool) {
    let discord = Discord::start().await;
    let board = published(&discord, &pool).await.unwrap();
    let first = only(&pool).await.unwrap();
    discord.requests();
    discord.fail(Route::Edit, 404);
    board.set(BoardPeriod::All, None, vec![entry(100, 6)]);

    refresh(&discord, &pool, &board, &first).await.unwrap();

    assert_eq!(calls(&discord.requests()), [
        Call::Edit { channel: POSTED, message: FIRST_MESSAGE },
        Call::Send { channel: POSTED },
    ]);
    let second = only(&pool).await.unwrap();
    assert_eq!(second.message_id, Some((FIRST_MESSAGE + 1).cast_signed()));
    assert_ne!(second.content_hash, first.content_hash);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_forbidden_edit_leaves_the_post_as_it_was(pool: PgPool) {
    let discord = Discord::start().await;
    let board = published(&discord, &pool).await.unwrap();
    let first = only(&pool).await.unwrap();
    discord.requests();
    discord.fail(Route::Edit, 403);
    board.set(BoardPeriod::All, None, vec![entry(100, 6)]);

    let refused = refresh(&discord, &pool, &board, &first).await;

    assert!(matches!(refused, Err(LeaderboardError::Discord(_))), "{refused:?}");
    assert_eq!(calls(&discord.requests()), [Call::Edit {
        channel: POSTED,
        message: FIRST_MESSAGE,
    }]);
    assert_eq!(only(&pool).await.unwrap(), first);

    discord.heal();
    refresh(&discord, &pool, &board, &first).await.unwrap();

    assert_eq!(calls(&discord.requests()), [Call::Edit {
        channel: POSTED,
        message: FIRST_MESSAGE,
    }]);
    assert_ne!(only(&pool).await.unwrap().content_hash, first.content_hash);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_live_board_shows_twenty_entries(pool: PgPool) {
    let discord = Discord::start().await;
    let board = Fake::default();
    let entries = (1..=25).map(|n| entry(n, 100 - n.cast_signed())).collect();
    board.set(BoardPeriod::All, None, entries);
    let added =
        add(&pool, Slot::Zayden, &server_post(BoardPeriod::All)).await.unwrap();
    assert!(matches!(added, Added::Saved(_)), "{added:?}");

    refresh(&discord, &pool, &board, &only(&pool).await.unwrap()).await.unwrap();

    let requests = discord.requests();
    assert_eq!(calls(&requests), [Call::Send { channel: POSTED }]);
    let lines: Vec<_> = description(&requests[0].1).lines().collect();
    assert_eq!(lines.len(), 20);
    assert_eq!(lines[0], "🥇 <@1> — 99 pts");
    assert_eq!(lines[19], "#20 <@20> — 80 pts");
    assert_eq!(*board.asked.lock().unwrap(), [(None, 1), (None, 2)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_post_removed_while_being_sent_is_taken_down(pool: PgPool) {
    register_apps(&pool).await.unwrap();
    let discord = Discord::start().await;
    let board = Fake::default();
    board.set(BoardPeriod::All, None, vec![entry(100, 5)]);
    let added =
        add(&pool, Slot::Zayden, &server_post(BoardPeriod::All)).await.unwrap();
    assert!(matches!(added, Added::Saved(_)), "{added:?}");
    clear_queue(&pool).await.unwrap();
    let post = only(&pool).await.unwrap();
    let (arrived, on_arrival) = oneshot::channel();
    let (proceed, on_proceed) = oneshot::channel();
    lock(&discord.state).hold_send = Some((arrived, on_proceed));

    let (sent, ()) = tokio::join!(refresh(&discord, &pool, &board, &post), async {
        on_arrival.await.unwrap();
        assert!(drop_post(&pool, GUILD, Slot::Zayden, post.id).await.unwrap());
        proceed.send(()).unwrap();
    });

    sent.unwrap();
    assert_eq!(calls(&discord.requests()), [
        Call::Send { channel: POSTED },
        Call::Delete { channel: POSTED, message: FIRST_MESSAGE },
    ]);
    assert_eq!(saved(&pool).await.unwrap(), []);
    assert_eq!(queued(&pool).await.unwrap(), 0);
}
