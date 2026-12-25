mod common;
#[path = "common/seed.rs"]
mod seed;

use common::app;
use contracts::{
    BoardDef,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    ScopeKind,
    StatRef,
    StatSource,
    Subject,
    Unit,
};
use jiff::Timestamp;
use levels::{LevelsBoards, LevelsModule, LevelsStats, voice};
use seed::{seed_carryover, seed_guild_row};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::presence::VoiceMinutes;
use zayden_core::{CapabilityBuilder, Module};

const HOME: GuildId = GuildId::new(1_001);
const AWAY: GuildId = GuildId::new(1_002);
const USERS: u64 = 23;

fn board() -> Option<&'static BoardDef> {
    LevelsBoards.boards().first()
}

fn voice_board() -> Option<&'static BoardDef> {
    LevelsBoards.boards().get(1)
}

const fn query(board: &'static BoardDef, place: Place, page: u32) -> BoardQuery {
    BoardQuery {
        slot: Slot::Zayden,
        board,
        place,
        period: BoardPeriod::All,
        start: None,
        page,
    }
}

fn entry(user: u64, level: i64, total_xp: i64, messages: i64) -> Entry {
    Entry {
        subject: Subject::User(UserId::new(user)),
        value: level,
        extra: vec![total_xp, messages],
        text: None,
        live: false,
    }
}

async fn entries(
    pool: &PgPool,
    mut q: BoardQuery,
) -> Result<Vec<Entry>, ContractError> {
    let mut entries = Vec::new();
    loop {
        let page = LevelsBoards.page(pool, &q).await?;
        entries.extend(page.entries);
        if !page.has_next {
            return Ok(entries);
        }
        q.page += 1;
    }
}

fn users(entries: &[Entry]) -> Vec<UserId> {
    entries
        .iter()
        .filter_map(|entry| {
            if let Subject::User(user) = entry.subject { Some(user) } else { None }
        })
        .collect()
}

/// Levels, XP and totals repeat, so many users tie on both boards.
async fn seed(pool: &PgPool) -> sqlx::Result<()> {
    let zayden = Slot::Zayden;
    for user in 1..=USERS {
        let id = UserId::new(user);
        let level = i32::from(user % 3 == 0);
        let xp = i32::from(user % 2 == 0);
        let total = if user % 4 == 0 { 200 } else { 100 };
        seed_guild_row(pool, zayden, HOME, id, xp, level, total).await?;
        if user % 5 == 0 {
            seed_guild_row(pool, zayden, AWAY, id, xp, level, total).await?;
        }
    }
    let elsewhere = UserId::new(100);
    seed_guild_row(pool, zayden, AWAY, elsewhere, 5, 9, 9_000).await?;
    let maria = UserId::new(101);
    seed_guild_row(pool, Slot::Maria, HOME, maria, 5, 9, 9_000).await?;
    seed_guild_row(pool, zayden, HOME, UserId::new(200), 0, 0, 0).await?;
    seed_carryover(pool, zayden, UserId::new(201), 0).await
}

#[test]
fn board_follows_the_contract() {
    let group = LevelsBoards.group();
    assert_eq!(
        (group.name, group.description, group.option),
        ("levels", "Who's chatting the most.", "board")
    );

    let keys: Vec<_> = LevelsBoards.boards().iter().map(|board| board.key).collect();
    assert_eq!(keys, ["levels.xp", "levels.voice"]);
    let xp = board().unwrap();
    assert_eq!((xp.key, xp.choice, xp.label), ("levels.xp", "xp", "Levels"));
    assert_eq!((xp.emoji, xp.value_label, xp.prefix), ("📈", "Level", "Level "));
    assert_eq!(xp.unit, Unit::None);
    assert_eq!(xp.extra, ["Total XP", "Messages"]);
    assert_eq!(xp.scopes, [ScopeKind::Server, ScopeKind::Global]);
    assert_eq!(xp.periods, [BoardPeriod::All]);
    assert_eq!(xp.note, None);
    assert_eq!(xp.empty, "Nobody has earned XP yet.");
    assert!(xp.ranks_users);

    let voice = voice_board().unwrap();
    assert_eq!((voice.label, voice.value_label), ("Voice time", "Minutes"));
    assert_eq!(voice.scopes, [ScopeKind::Server, ScopeKind::Global]);
    assert_eq!(voice.periods, [
        BoardPeriod::All,
        BoardPeriod::Week,
        BoardPeriod::Month
    ]);
    assert_eq!(voice.extra, <[&str; 0]>::default());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_module_offers_its_boards(pool: PgPool) {
    let mut builder = CapabilityBuilder::new();
    LevelsModule::new().provide(&mut builder);
    let caps = builder.build(app(&pool));

    let offered: Vec<_> = caps
        .offered::<dyn BoardProvider>()
        .into_iter()
        .map(|(module, provider)| (module, provider.group().name))
        .collect();
    assert_eq!(offered, [("levels", "levels")]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_page_looks_ahead_one_row(pool: PgPool) {
    let xp = board().unwrap();
    for user in 1..=10 {
        seed_guild_row(&pool, Slot::Zayden, HOME, UserId::new(user), 0, 1, 100)
            .await
            .unwrap();
    }

    for place in [Place::Server(HOME), Place::Global] {
        let page = LevelsBoards.page(&pool, &query(xp, place, 1)).await.unwrap();
        assert_eq!((page.entries.len(), page.has_next), (10, false), "{place:?}");
    }

    seed_guild_row(&pool, Slot::Zayden, HOME, UserId::new(11), 0, 1, 100)
        .await
        .unwrap();

    for place in [Place::Server(HOME), Place::Global] {
        let first = LevelsBoards.page(&pool, &query(xp, place, 1)).await.unwrap();
        assert_eq!((first.entries.len(), first.has_next), (10, true), "{place:?}");
        let second = LevelsBoards.page(&pool, &query(xp, place, 2)).await.unwrap();
        assert_eq!(users(&second.entries), [UserId::new(11)], "{place:?}");
        assert!(!second.has_next);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn each_scope_has_its_own_order_and_totals(pool: PgPool) {
    let zayden = Slot::Zayden;
    let (a, b, c) = (UserId::new(11), UserId::new(12), UserId::new(13));
    seed_guild_row(&pool, zayden, HOME, a, 10, 2, 300).await.unwrap();
    seed_guild_row(&pool, zayden, HOME, b, 50, 1, 150).await.unwrap();
    seed_guild_row(&pool, zayden, HOME, c, 60, 1, 160).await.unwrap();
    seed_guild_row(&pool, zayden, AWAY, b, 0, 4, 700).await.unwrap();
    seed_carryover(&pool, zayden, c, 140).await.unwrap();
    let xp = board().unwrap();

    let server = entries(&pool, query(xp, Place::Server(HOME), 1)).await.unwrap();
    assert_eq!(server, [
        entry(11, 2, 300, 1),
        entry(13, 1, 160, 1),
        entry(12, 1, 150, 1)
    ]);

    // Totals 850, 300 and 300; the tie ends on the user id.
    let global = entries(&pool, query(xp, Place::Global, 1)).await.unwrap();
    assert_eq!(global, [
        entry(12, 4, 850, 2),
        entry(11, 2, 300, 1),
        entry(13, 2, 300, 1)
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn guilds_and_slots_are_isolated(pool: PgPool) {
    seed(&pool).await.unwrap();
    let xp = board().unwrap();

    let server =
        users(&entries(&pool, query(xp, Place::Server(HOME), 1)).await.unwrap());
    assert_eq!(server.len(), 23);
    for absent in [100, 101, 200, 201] {
        assert!(!server.contains(&UserId::new(absent)), "{absent}");
    }

    let global = users(&entries(&pool, query(xp, Place::Global, 1)).await.unwrap());
    assert_eq!(global.len(), 24);
    assert!(global.contains(&UserId::new(100)));
    for absent in [101, 200, 201] {
        assert!(!global.contains(&UserId::new(absent)), "{absent}");
    }

    let maria = BoardQuery { slot: Slot::Maria, ..query(xp, Place::Global, 1) };
    assert_eq!(users(&entries(&pool, maria).await.unwrap()), [UserId::new(101)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rank_equals_the_position_on_the_page(pool: PgPool) {
    seed(&pool).await.unwrap();
    let xp = board().unwrap();

    for (place, ranked) in
        [(Place::Server(HOME), 23), (Place::Server(AWAY), 5), (Place::Global, 24)]
    {
        let q = query(xp, place, 1);
        let found = users(&entries(&pool, q).await.unwrap());
        assert_eq!(found.len(), ranked, "{place:?}");
        for (user, position) in found.into_iter().zip(1..) {
            let rank = LevelsBoards.rank_of(&pool, &q, user).await.unwrap();
            assert_eq!(rank, Some(position), "{place:?} {user}");
        }
        for absent in [101, 200, 201, 999] {
            let rank =
                LevelsBoards.rank_of(&pool, &q, UserId::new(absent)).await.unwrap();
            assert_eq!(rank, None, "{place:?} {absent}");
        }
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn channels_and_periods_are_not_supported(pool: PgPool) {
    let xp = board().unwrap();
    let channel = Place::Channel { guild: HOME, channel: GenericChannelId::new(3) };
    let weekly = BoardQuery {
        period: BoardPeriod::Week,
        ..query(xp, Place::Server(HOME), 1)
    };

    for q in [query(xp, channel, 1), weekly] {
        assert!(matches!(
            LevelsBoards.page(&pool, &q).await,
            Err(ContractError::UnsupportedQuery("levels.xp"))
        ));
        assert!(matches!(
            LevelsBoards.rank_of(&pool, &q, UserId::new(1)).await,
            Err(ContractError::UnsupportedQuery("levels.xp"))
        ));
    }
}

const fn level_of(slot: Slot, guild: GuildId) -> StatRef<'static> {
    StatRef { slot, guild, stat: "levels.level" }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_module_offers_its_stats(pool: PgPool) {
    let mut builder = CapabilityBuilder::new();
    LevelsModule::new().provide(&mut builder);
    let caps = builder.build(app(&pool));

    let sources = caps.offered::<dyn StatSource>();
    let (module, source) = sources.first().unwrap();
    assert_eq!(*module, "levels");
    let described: Vec<_> =
        source.stats().iter().map(|stat| (stat.key, stat.describe(5))).collect();
    assert_eq!(described, [
        ("levels.level", "Level 5".to_owned()),
        ("levels.voice", "5 voice minutes".to_owned())
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_level_is_read_per_guild_and_slot(pool: PgPool) {
    let user = UserId::new(11);
    for (slot, guild, level) in
        [(Slot::Zayden, HOME, 2), (Slot::Zayden, AWAY, 4), (Slot::Maria, HOME, 7)]
    {
        seed_guild_row(&pool, slot, guild, user, 0, level, 100).await.unwrap();
    }
    let mut conn = pool.acquire().await.unwrap();

    for (of, level) in [
        (level_of(Slot::Zayden, HOME), 2),
        (level_of(Slot::Zayden, AWAY), 4),
        (level_of(Slot::Maria, HOME), 7),
        (level_of(Slot::Maria, AWAY), 0),
        (StatRef { stat: "levels.xp", ..level_of(Slot::Zayden, HOME) }, 0),
    ] {
        let value = LevelsStats.value(&mut conn, of, user).await.unwrap();
        assert_eq!(value, level, "{of:?}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn members_at_a_level_are_paged_by_id(pool: PgPool) {
    for (user, level) in [(5, 3), (2, 3), (9, 8), (7, 2), (4, 4)] {
        let user = UserId::new(user);
        seed_guild_row(&pool, Slot::Zayden, HOME, user, 0, level, 100)
            .await
            .unwrap();
    }
    for (slot, guild) in [(Slot::Zayden, AWAY), (Slot::Maria, HOME)] {
        seed_guild_row(&pool, slot, guild, UserId::new(3), 0, 9, 100).await.unwrap();
    }
    let mut conn = pool.acquire().await.unwrap();
    let of = level_of(Slot::Zayden, HOME);
    let members = |rows: &[(u64, i64)]| -> Vec<(UserId, i64)> {
        rows.iter().map(|&(user, level)| (UserId::new(user), level)).collect()
    };

    let first = LevelsStats.at_least(&mut conn, of, 3, 0, 2).await.unwrap();
    assert_eq!(first, members(&[(2, 3), (4, 4)]));
    let second = LevelsStats.at_least(&mut conn, of, 3, 4, 2).await.unwrap();
    assert_eq!(second, members(&[(5, 3), (9, 8)]));
    let done = LevelsStats.at_least(&mut conn, of, 3, 9, 2).await.unwrap();
    assert_eq!(done, []);

    let maria = level_of(Slot::Maria, HOME);
    let found = LevelsStats.at_least(&mut conn, maria, 3, 0, 10).await.unwrap();
    assert_eq!(found, members(&[(3, 9)]));
    let unknown = StatRef { stat: "levels.xp", ..of };
    let found = LevelsStats.at_least(&mut conn, unknown, 0, 0, 10).await.unwrap();
    assert_eq!(found, []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn voice_time_is_ranked_and_read_from_the_ledger(pool: PgPool) {
    let caps = CapabilityBuilder::new().build(app(&pool));
    let zayden = Slot::Zayden;
    for (guild, minutes) in [(HOME, [(1, 5), (2, 30)]), (AWAY, [(1, 40), (3, 1)])] {
        let minutes = minutes.map(|(user, minutes)| VoiceMinutes {
            guild: guild.get().cast_signed(),
            user,
            minutes,
        });
        let now = Timestamp::now();
        voice::record(&pool, &caps, zayden, guild, &minutes, now).await.unwrap();
    }
    let board = voice_board().unwrap();
    let entry = |user: u64, value: i64| Entry {
        subject: Subject::User(UserId::new(user)),
        value,
        extra: Vec::new(),
        text: None,
        live: false,
    };

    for period in [BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month] {
        let home = BoardQuery { period, ..query(board, Place::Server(HOME), 1) };
        assert_eq!(entries(&pool, home).await.unwrap(), [entry(2, 30), entry(1, 5)]);
        let global = BoardQuery { period, ..query(board, Place::Global, 1) };
        assert_eq!(entries(&pool, global).await.unwrap(), [
            entry(1, 45),
            entry(2, 30),
            entry(3, 1)
        ]);
        let rank = LevelsBoards.rank_of(&pool, &home, UserId::new(1)).await.unwrap();
        assert_eq!(rank, Some(2));
    }

    let mut conn = pool.acquire().await.unwrap();
    let of = StatRef { stat: "levels.voice", ..level_of(zayden, HOME) };
    let value = LevelsStats.value(&mut conn, of, UserId::new(2)).await.unwrap();
    assert_eq!(value, 30);
    let found = LevelsStats.at_least(&mut conn, of, 10, 0, 10).await.unwrap();
    assert_eq!(found, [(UserId::new(2), 30)]);
}
