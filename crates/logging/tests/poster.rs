mod world;

use logging::queue::{Actor, Batch, Item};
use serenity::all::{ApplicationId, GuildId, Timestamp, UserId};
use sqlx::PgPool;
use world::{GUILD, MARIA, OTHER_BOT, World};
use zayden_app::applications::Slot;
use zayden_app::mod_log::{Choice, Editor, Source, choose};
use zayden_core::mod_log::Entry;

const HOME: GuildId = GuildId::new(1);
const STAFF: u64 = 7;

fn batch(items: &[(Source, u64, &'static str)]) -> Batch {
    let items = items
        .iter()
        .map(|&(source, by, title)| Item {
            source,
            by: Some(Actor::unknown(UserId::new(by))),
            entry: Entry::new(title),
        })
        .collect();
    Batch { items, ..Batch::default() }
}

async fn pick(pool: &PgPool, picks: &[(Source, Choice)]) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    for &(source, choice) in picks {
        choose(&mut conn, GUILD, source, choice).await?;
    }
    Ok(())
}

fn titles(titles: &[&str]) -> Vec<String> {
    titles.iter().map(|title| (*title).to_owned()).collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn entries_go_to_the_channel_of_their_source(pool: PgPool) {
    let world = World::new(&pool).await;
    let entries = [
        (Source::Server, STAFF, "a"),
        (Source::Members, STAFF, "b"),
        (Source::Server, STAFF, "c"),
    ];

    world.poster.post(HOME, &mut batch(&entries)).await.unwrap();
    assert_eq!(world.posted(), [], "no channel was picked");

    pick(&pool, &[(Source::All, Choice::Channel(70))]).await.unwrap();
    world.poster.post(HOME, &mut batch(&entries)).await.unwrap();
    assert_eq!(world.posted(), [(70, titles(&["a", "b", "c"]))]);

    pick(&pool, &[(Source::Members, Choice::Channel(71))]).await.unwrap();
    world.poster.post(HOME, &mut batch(&entries)).await.unwrap();
    let apart = [(70, titles(&["a", "c"])), (71, titles(&["b"]))];
    assert_eq!(world.posted(), apart);

    pick(&pool, &[(Source::Server, Choice::Off)]).await.unwrap();
    world.poster.post(HOME, &mut batch(&entries)).await.unwrap();
    assert_eq!(world.posted(), [(71, titles(&["b"]))]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn our_bots_are_left_out_and_others_only_if_the_server_wants(pool: PgPool) {
    let world = World::new(&pool).await;
    pick(&pool, &[(Source::All, Choice::Channel(70))]).await.unwrap();
    let entries = [
        (Source::Members, MARIA, "maria"),
        (Source::Members, OTHER_BOT, "bot"),
        (Source::Members, STAFF, "staff"),
    ];

    world.poster.post(HOME, &mut batch(&entries)).await.unwrap();
    assert_eq!(world.posted(), [(70, titles(&["bot", "staff"]))]);
    assert_eq!(world.discord().lookups.len(), 0);

    let by = Editor { user: 7, slot: Slot::Zayden };
    let settings = &world.poster.app.settings.logging;
    settings.update(GUILD, by, |row| row.skip_bots = true).await.unwrap();
    for _ in 0..2 {
        let mut batch = batch(&entries);
        let bot = Some(Actor::unknown(UserId::new(OTHER_BOT)));
        batch.missed.insert((Source::Members, bot), 5);
        world.poster.post(HOME, &mut batch).await.unwrap();
        assert_eq!(world.posted(), [(70, titles(&["staff"]))]);
    }
    assert_eq!(world.discord().lookups.len(), 2, "each user is looked up once");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn nobody_is_looked_up_when_the_event_said_if_its_a_bot(pool: PgPool) {
    let world = World::new(&pool).await;
    pick(&pool, &[(Source::Joins, Choice::Channel(70))]).await.unwrap();
    let by = Editor { user: 7, slot: Slot::Zayden };
    let settings = &world.poster.app.settings.logging;
    settings.update(GUILD, by, |row| row.skip_bots = true).await.unwrap();
    let mut batch = batch(&[
        (Source::Joins, STAFF, "person"),
        (Source::Joins, OTHER_BOT, "bot"),
    ]);
    for (item, bot) in batch.items.iter_mut().zip([false, true]) {
        item.by = item.by.map(|by| Actor { bot: Some(bot), ..by });
    }

    world.poster.post(HOME, &mut batch).await.unwrap();

    assert_eq!(world.posted(), [(70, titles(&["person"]))]);
    assert_eq!(world.discord().lookups.len(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn entries_are_posted_in_the_order_they_happened(pool: PgPool) {
    let world = World::new(&pool).await;
    pick(&pool, &[(Source::Voice, Choice::Channel(70))]).await.unwrap();
    let mut batch =
        batch(&[(Source::Voice, STAFF, "left"), (Source::Voice, STAFF, "joined")]);
    for (item, at) in batch.items.iter_mut().zip([200, 100]) {
        let at = Timestamp::from_unix_timestamp(at).unwrap();
        item.entry = item.entry.clone().at(at);
    }

    world.poster.post(HOME, &mut batch).await.unwrap();

    assert_eq!(world.posted(), [(70, titles(&["joined", "left"]))]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_what_the_audit_log_has_points_there(pool: PgPool) {
    let world = World::new(&pool).await;
    pick(&pool, &[(Source::Joins, Choice::Channel(70))]).await.unwrap();
    let mut batch = Batch::default();
    let by = Some(Actor::unknown(UserId::new(50)));
    batch.missed.insert((Source::Joins, by), 1);

    world.poster.post(HOME, &mut batch).await.unwrap();

    let text = world.last_text();
    assert_eq!(text.as_deref(), Some("**Joins:** 1 more\n\n<@50> (`50`): 1"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn what_didnt_fit_becomes_one_line(pool: PgPool) {
    let world = World::new(&pool).await;
    pick(&pool, &[(Source::All, Choice::Channel(70))]).await.unwrap();
    let mut batch = batch(&[(Source::Members, STAFF, "kick"); 12]);
    for (by, count) in [(STAFF, 30), (OTHER_BOT, 12)] {
        let by = Some(Actor::unknown(UserId::new(by)));
        batch.missed.insert((Source::Members, by), count);
    }

    world.poster.post(HOME, &mut batch).await.unwrap();

    assert_eq!(
        world.last_text().as_deref(),
        Some(
            "**Members:** 42 more\n\n\
             -# Server Settings > Audit Log has all of them.\n\
             <@7> (`7`): 30\n<@400> (`400`): 12"
        )
    );
    let last = titles(&["kick", "kick", "Too much at once"]);
    assert_eq!(world.posted(), [(70, titles(&["kick"; 10])), (70, last)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_channel_that_refuses_is_left_alone_for_a_while(pool: PgPool) {
    let world = World::new(&pool).await;
    pick(&pool, &[
        (Source::Server, Choice::Channel(70)),
        (Source::Members, Choice::Channel(71)),
    ])
    .await
    .unwrap();
    world.discord().refuses.insert(70, 403);
    let entries = [(Source::Server, STAFF, "a"), (Source::Members, STAFF, "b")];

    world.poster.post(HOME, &mut batch(&entries)).await.unwrap();
    let both = [(70, titles(&["a"])), (71, titles(&["b"]))];
    assert_eq!(world.posted(), both, "the other channel still gets its entry");

    world.poster.post(HOME, &mut batch(&entries)).await.unwrap();
    assert_eq!(world.posted(), [(71, titles(&["b"]))]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_message_discord_wont_take_doesnt_stop_the_channel(pool: PgPool) {
    let world = World::new(&pool).await;
    pick(&pool, &[(Source::All, Choice::Channel(70))]).await.unwrap();
    world.discord().refuses.insert(70, 400);
    let entries = [(Source::Server, STAFF, "a")];

    for _ in 0..2 {
        world.poster.post(HOME, &mut batch(&entries)).await.unwrap();
        assert_eq!(world.posted(), [(70, titles(&["a"]))]);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_the_bot_that_serves_the_server_posts(pool: PgPool) {
    let mut world = World::new(&pool).await;
    pick(&pool, &[(Source::All, Choice::Channel(70))]).await.unwrap();
    world.poster.me.application_id = ApplicationId::new(302);

    let entries = [(Source::Server, STAFF, "a")];
    world.poster.post(HOME, &mut batch(&entries)).await.unwrap();

    assert_eq!(world.posted(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_batch_waits_longer_after_each_database_error(pool: PgPool) {
    let world = World::new(&pool).await;
    pick(&pool, &[(Source::All, Choice::Channel(70))]).await.unwrap();
    let poster = &world.poster;
    let queue = &poster.memory.queue;
    let entry = || batch(&[(Source::Server, STAFF, "a")]).items.remove(0);

    queue.push(HOME, entry());
    assert_eq!(poster.step(HOME, 3).await, Some(0));
    assert_eq!(world.posted(), [(70, titles(&["a"]))]);

    queue.push(HOME, entry());
    pool.close().await;
    assert_eq!(poster.step(HOME, 0).await, Some(1));
    assert_eq!(poster.step(HOME, 6).await, Some(6));
    assert_eq!(world.posted(), []);

    assert_eq!(queue.take(HOME), Some(batch(&[(Source::Server, STAFF, "a")])));
    assert_eq!(poster.step(HOME, 0).await, None);
}
