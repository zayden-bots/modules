mod common;

use std::sync::Arc;

use common::{Mock, Reply, api, spawn_mock};
use contracts::{
    BoardDef,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    ScopeKind,
    Subject,
    Unit,
};
use deadlock::DeadlockBoards;
use deadlock::board::{BOARDS, GROUP};
use deadlock::db::guild_members;
use jiff::civil::date;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const RANKS: &str = include_str!("fixtures/ranks.json");
const GUILD: GuildId = GuildId::new(7);

async fn member(
    pool: &PgPool,
    guild: i64,
    discord_id: i64,
    badge: Option<i32>,
    streak: i32,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO account_links (discord_id, provider, external_id)
        VALUES ($1, 'steam', $2)",
        discord_id,
        discord_id.to_string()
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO deadlock_players (account_id, discord_id, badge, streak)
        VALUES ($1, $1, $2, $3)",
        discord_id,
        badge,
        streak
    )
    .execute(pool)
    .await?;
    guild_members::set_squad(pool, guild, discord_id, true).await
}

async fn ranked_squad(pool: &PgPool) -> sqlx::Result<()> {
    for (discord_id, badge, streak) in [
        (6, Some(0), 0),
        (5, None, 12),
        (4, Some(41), 9),
        (3, Some(41), -2),
        (2, Some(62), 0),
        (1, Some(41), 9),
    ] {
        member(pool, 7, discord_id, badge, streak).await?;
    }
    member(pool, 8, 100, Some(116), 3).await
}

async fn boards(pool: &PgPool, fallback: Reply) -> Option<(DeadlockBoards, Mock)> {
    let mock = spawn_mock(fallback).await?;
    let api = api(pool, &mock.base).ok()?;
    Some((DeadlockBoards::new(Arc::new(api)), mock))
}

fn query(page: u32) -> Option<BoardQuery> {
    Some(BoardQuery {
        slot: Slot::Zayden,
        board: BOARDS.first()?,
        place: Place::Server(GUILD),
        period: BoardPeriod::All,
        start: None,
        page,
    })
}

fn entry(user: u64, value: i64, text: &str) -> Entry {
    Entry {
        subject: Subject::User(UserId::new(user)),
        value,
        extra: Vec::new(),
        text: Some(text.to_owned()),
        live: false,
    }
}

#[test]
fn the_board_follows_the_contract() {
    assert_eq!(
        (GROUP.name, GROUP.description, GROUP.option),
        ("deadlock", "Deadlock squad ranks.", "board")
    );
    let [board] = &BOARDS;
    assert_eq!(
        (board.key, board.choice, board.label, board.emoji, board.value_label),
        ("deadlock.squad", "squad", "Squad", "🔰", "Rank")
    );
    assert_eq!(
        (board.prefix, board.unit, board.note, board.ranks_users),
        ("", Unit::None, None, true)
    );
    assert_eq!(board.extra, [""; 0]);
    assert_eq!(board.scopes, [ScopeKind::Server]);
    assert_eq!(board.periods, [BoardPeriod::All]);
    assert_eq!(board.empty, "No squad members yet. Use /deadlock squad join.");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn orders_by_rank_then_streak_then_id(pool: PgPool) -> TestResult {
    ranked_squad(&pool).await?;
    let (boards, mock) = boards(&pool, Reply::ok("[]")).await.ok_or("no mock")?;
    mock.serve("/v1/assets/ranks", Reply::ok(RANKS));

    let page = boards.page(&pool, &query(1).ok_or("no board")?).await?;

    assert_eq!(page.entries, [
        entry(2, 62, "Ritualist 2"),
        entry(1, 41, "Sentinel 1 · W9"),
        entry(4, 41, "Sentinel 1 · W9"),
        entry(3, 41, "Sentinel 1 · L2"),
        entry(5, 0, "Unranked · W12"),
        entry(6, 0, "Unranked"),
    ]);
    assert!(!page.has_next);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn works_without_rank_names(pool: PgPool) -> TestResult {
    member(&pool, 7, 1, Some(53), 1).await?;
    let failing = Reply { status: 500, ..Reply::ok("{}") };
    let (boards, _mock) = boards(&pool, failing).await.ok_or("no mock")?;

    let page = boards.page(&pool, &query(1).ok_or("no board")?).await?;

    assert_eq!(page.entries, [entry(1, 53, "Tier 5 3 · W1")]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pages_the_whole_squad_and_agrees_with_rank_of(pool: PgPool) -> TestResult {
    for discord_id in (1..=25).rev() {
        member(&pool, 7, discord_id, Some(31), 0).await?;
    }
    let (boards, mock) = boards(&pool, Reply::ok(RANKS)).await.ok_or("no mock")?;

    let mut position = 0;
    for (number, size, has_next) in [(1, 10, true), (2, 10, true), (3, 5, false)] {
        let q = query(number).ok_or("no board")?;
        let page = boards.page(&pool, &q).await?;
        assert_eq!((page.entries.len(), page.has_next), (size, has_next));
        for found in page.entries {
            position += 1;
            assert_eq!(found, entry(position, 31, "Acolyte 1"));
            let rank = boards.rank_of(&pool, &q, UserId::new(position)).await?;
            assert_eq!(rank, Some(position));
        }
    }
    assert_eq!(position, 25);

    let first = query(1).ok_or("no board")?;
    assert_eq!(boards.rank_of(&pool, &first, UserId::new(99)).await?, None);
    let asked = mock.requests.lock().map_or(0, |requests| requests.len());
    let past = boards.page(&pool, &query(u32::MAX).ok_or("no board")?).await?;
    assert_eq!((past.entries, past.has_next), (Vec::new(), false));
    assert_eq!(mock.requests.lock().map_or(0, |requests| requests.len()), asked);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_empty_squad_is_an_empty_page(pool: PgPool) -> TestResult {
    let (boards, _mock) = boards(&pool, Reply::ok(RANKS)).await.ok_or("no mock")?;

    let page = boards.page(&pool, &query(1).ok_or("no board")?).await?;

    assert_eq!((page.entries, page.has_next), (Vec::new(), false));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn other_queries_are_not_supported(pool: PgPool) -> TestResult {
    static FOREIGN: BoardDef = BoardDef {
        key: "arcade.pie",
        choice: "squad",
        label: "Pie",
        emoji: "🥧",
        value_label: "Points",
        prefix: "",
        unit: Unit::None,
        extra: &[],
        scopes: &[ScopeKind::Server],
        periods: &[BoardPeriod::All],
        note: None,
        empty: "",
        ranks_users: true,
    };
    let (boards, _mock) = boards(&pool, Reply::ok(RANKS)).await.ok_or("no mock")?;
    let q = query(1).ok_or("no board")?;
    let channel = Place::Channel { guild: GUILD, channel: GenericChannelId::new(3) };

    for q in [
        BoardQuery { place: Place::Global, ..q },
        BoardQuery { place: channel, ..q },
        BoardQuery { period: BoardPeriod::Week, ..q },
        BoardQuery { period: BoardPeriod::Month, ..q },
        BoardQuery { start: Some(date(2026, 3, 2)), ..q },
        BoardQuery { board: &FOREIGN, ..q },
    ] {
        let page = boards.page(&pool, &q).await;
        let rank = boards.rank_of(&pool, &q, UserId::new(1)).await;

        assert!(
            matches!(page, Err(ContractError::UnsupportedQuery(k)) if k == q.board.key)
        );
        assert!(
            matches!(rank, Err(ContractError::UnsupportedQuery(k)) if k == q.board.key)
        );
    }
    Ok(())
}
