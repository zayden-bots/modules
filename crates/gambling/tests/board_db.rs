use contracts::board::MAX_PAGE;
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
use gambling::shop::{EGGPLANT, LOTTO_TICKET};
use gambling::{GamblingBoards, HIGHERLOWER, StatsManager, members};
use jiff::Timestamp;
use jiff::civil::date;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::stats::{Bump, bump_at};

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const EMPTY: GuildId = GuildId::new(3);
const USERS: i64 = 60;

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

/// Small moduli give every board ties and users at zero.
fn seeded(choice: &str, user: i64) -> i64 {
    match choice {
        "coins" => user % 7 * 100,
        "gems" => user % 5,
        "eggplants" => user % 4,
        "lottotickets" => user % 6,
        "higherlower" => user % 9,
        _ => 0,
    }
}

fn belongs(place: Place, user: i64) -> bool {
    match place {
        Place::Server(HOME) => user % 2 == 0,
        Place::Server(AWAY) => user % 5 == 1,
        Place::Global => true,
        Place::Server(_) | Place::Channel { .. } => false,
    }
}

async fn insert_wallets(
    pool: &PgPool,
    slot: Slot,
    users: &[i64],
    value: fn(&str, i64) -> i64,
) -> sqlx::Result<()> {
    let column = |choice| users.iter().map(|user| value(choice, *user)).collect();
    let coins: Vec<i64> = column("coins");
    let gems: Vec<i64> = column("gems");
    let eggplants: Vec<i64> = column("eggplants");
    let tickets: Vec<i64> = column("lottotickets");
    let best: Vec<i64> = column("higherlower");

    sqlx::query!(
        "INSERT INTO users (id, username) SELECT id, 'tester' FROM UNNEST($1::bigint[]) id
        ON CONFLICT DO NOTHING",
        users
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins, gems)
        SELECT $1, * FROM UNNEST($2::bigint[], $3::bigint[], $4::bigint[])",
        slot.as_str(),
        users,
        &coins,
        &gems
    )
    .execute(pool)
    .await?;
    for (item, quantities) in [(EGGPLANT.id, eggplants), (LOTTO_TICKET.id, tickets)]
    {
        sqlx::query!(
            "INSERT INTO gambling_inventory (slot, item_id, user_id, quantity)
            SELECT $1, $2, * FROM UNNEST($3::bigint[], $4::bigint[])",
            slot.as_str(),
            item,
            users,
            &quantities
        )
        .execute(pool)
        .await?;
    }
    sqlx::query!(
        "INSERT INTO stat_values (stat, slot, guild_id, user_id, period, bucket, value)
        SELECT $1, $2, 0, t.user_id, 'all', '-infinity'::date, t.value
        FROM UNNEST($3::bigint[], $4::bigint[]) AS t (user_id, value)",
        HIGHERLOWER.key,
        slot.as_str(),
        users,
        &best
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Inserted in reverse, so only the tie-break can put lower ids first.
async fn seed(pool: &PgPool) -> sqlx::Result<()> {
    let users: Vec<i64> = (1..=USERS).rev().collect();
    insert_wallets(pool, Slot::Zayden, &users, seeded).await?;
    insert_wallets(pool, Slot::Maria, &[1, 2, 900], |_, user| 5_000 + user).await?;

    let mut conn = pool.acquire().await?;
    for guild in [HOME, AWAY] {
        let ids: Vec<i64> = users
            .iter()
            .copied()
            .filter(|user| belongs(Place::Server(guild), *user))
            .collect();
        members::seen(&mut conn, Slot::Zayden, guild, &ids).await?;
    }
    members::seen(&mut conn, Slot::Maria, HOME, &[1, 2, 900]).await
}

fn expected(choice: &str, place: Place) -> Vec<(u64, i64)> {
    let mut rows: Vec<_> = (1..=USERS)
        .filter(|user| belongs(place, *user))
        .map(|user| (user.unsigned_abs(), seeded(choice, user)))
        .filter(|(_, value)| *value > 0)
        .collect();
    rows.sort_by_key(|(user, value)| (-value, *user));
    rows
}

async fn entries(
    pool: &PgPool,
    mut q: BoardQuery,
) -> Result<Vec<Entry>, ContractError> {
    let mut entries = Vec::new();
    loop {
        let page = GamblingBoards.page(pool, &q).await?;
        entries.extend(page.entries);
        if !page.has_next {
            return Ok(entries);
        }
        q.page += 1;
    }
}

#[test]
fn boards_follow_the_contract() {
    let boards: Vec<_> = GamblingBoards
        .boards()
        .iter()
        .map(|b| (b.key, b.choice, b.label, b.emoji, b.value_label, b.unit))
        .collect();

    assert_eq!(boards, [
        ("gambling.coins", "coins", "Coins", "🪙", "Coins", Unit::None),
        ("gambling.gems", "gems", "Gems", "💎", "Gems", Unit::Emoji("💎")),
        (
            "gambling.eggplants",
            "eggplants",
            "Eggplant",
            "🍆",
            "Eggplants",
            Unit::Emoji("🍆")
        ),
        (
            "gambling.lottotickets",
            "lottotickets",
            "Lottery Ticket",
            "🎟️",
            "Tickets",
            Unit::Emoji("🎟️")
        ),
        (
            "gambling.higherlower",
            "higherlower",
            "Higher or Lower",
            "🃏",
            "Best score",
            Unit::None
        ),
    ]);
    for board in GamblingBoards.boards() {
        assert_eq!(board.scopes, [ScopeKind::Server, ScopeKind::Global]);
        let periods: &[BoardPeriod] = if board.key == HIGHERLOWER.key {
            &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month]
        } else {
            &[BoardPeriod::All]
        };
        assert_eq!(board.periods, periods);
        assert_eq!(board.empty, "Nobody is on this board yet.");
        assert_eq!(board.extra, [""; 0]);
        assert!(board.ranks_users);
    }
    let group = GamblingBoards.group();
    assert_eq!(
        (group.name, group.description, group.option),
        ("gambling", "Coins, items and game scores.", "board")
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn every_board_is_ordered_and_scoped(pool: PgPool) {
    seed(&pool).await.unwrap();

    for board in GamblingBoards.boards() {
        for place in [Place::Server(HOME), Place::Server(AWAY), Place::Global] {
            let rows = entries(&pool, query(board, place, 1)).await.unwrap();
            let expected: Vec<_> = expected(board.choice, place)
                .into_iter()
                .map(|(user, value)| Entry {
                    subject: Subject::User(UserId::new(user)),
                    value,
                    extra: Vec::new(),
                    text: None,
                    live: false,
                })
                .collect();

            assert!(!expected.is_empty(), "{} {place:?}", board.key);
            assert_eq!(rows, expected, "{} {place:?}", board.key);
        }

        let empty = query(board, Place::Server(EMPTY), 1);
        assert_eq!(entries(&pool, empty).await.unwrap(), []);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rank_equals_the_position_on_the_page(pool: PgPool) {
    seed(&pool).await.unwrap();

    for board in GamblingBoards.boards() {
        for place in [Place::Server(HOME), Place::Server(AWAY), Place::Global] {
            let q = query(board, place, 1);
            let order = expected(board.choice, place);
            for user in (1..=USERS.unsigned_abs()).chain([900, 999]) {
                let position = order
                    .iter()
                    .zip(1_u64..)
                    .find_map(|((id, _), rank)| (*id == user).then_some(rank));
                let rank =
                    GamblingBoards.rank_of(&pool, &q, UserId::new(user)).await;

                assert_eq!(
                    rank.unwrap(),
                    position,
                    "{} {place:?} {user}",
                    board.key
                );
            }
        }
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn slots_have_their_own_boards(pool: PgPool) {
    seed(&pool).await.unwrap();

    for board in GamblingBoards.boards() {
        for place in [Place::Server(HOME), Place::Global] {
            let q = BoardQuery { slot: Slot::Maria, ..query(board, place, 1) };
            let rows: Vec<_> = entries(&pool, q)
                .await
                .unwrap()
                .into_iter()
                .map(|entry| (entry.subject, entry.value))
                .collect();

            assert_eq!(rows, [
                (Subject::User(UserId::new(900)), 5_900),
                (Subject::User(UserId::new(2)), 5_002),
                (Subject::User(UserId::new(1)), 5_001),
            ]);
        }
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn looks_one_row_ahead(pool: PgPool) {
    let users: Vec<i64> = (1..=10).collect();
    insert_wallets(&pool, Slot::Zayden, &users, |_, _| 1).await.unwrap();

    for board in GamblingBoards.boards() {
        let page = GamblingBoards
            .page(&pool, &query(board, Place::Global, 1))
            .await
            .unwrap();
        assert_eq!((page.entries.len(), page.has_next), (10, false));
    }

    insert_wallets(&pool, Slot::Zayden, &[11], |_, _| 1).await.unwrap();
    for board in GamblingBoards.boards() {
        let page = GamblingBoards
            .page(&pool, &query(board, Place::Global, 1))
            .await
            .unwrap();
        assert_eq!((page.entries.len(), page.has_next), (10, true));

        let second = query(board, Place::Global, 2);
        let page = GamblingBoards.page(&pool, &second).await.unwrap();
        assert_eq!((page.entries.len(), page.has_next), (1, false));

        let last = query(board, Place::Global, MAX_PAGE);
        let page = GamblingBoards.page(&pool, &last).await.unwrap();
        assert_eq!((page.entries.len(), page.has_next), (0, false));
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn other_queries_are_not_supported(pool: PgPool) {
    static FOREIGN: BoardDef = BoardDef {
        key: "arcade.pie",
        choice: "coins",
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
    let coins = GamblingBoards.boards().first().unwrap();
    let channel = Place::Channel { guild: HOME, channel: GenericChannelId::new(3) };
    let weekly =
        BoardQuery { period: BoardPeriod::Week, ..query(coins, Place::Global, 1) };
    let started = Some(date(2026, 3, 2));
    let closed = BoardQuery { start: started, ..query(coins, Place::Global, 1) };
    let all_time = BoardQuery {
        start: started,
        ..query(higherlower().unwrap(), Place::Global, 1)
    };

    for (q, key) in [
        (query(coins, channel, 1), "gambling.coins"),
        (weekly, "gambling.coins"),
        (closed, "gambling.coins"),
        (all_time, "gambling.higherlower"),
        (query(&FOREIGN, Place::Global, 1), "arcade.pie"),
    ] {
        let page = GamblingBoards.page(&pool, &q).await;
        let rank = GamblingBoards.rank_of(&pool, &q, UserId::new(1)).await;

        assert!(matches!(page, Err(ContractError::UnsupportedQuery(k)) if k == key));
        assert!(matches!(rank, Err(ContractError::UnsupportedQuery(k)) if k == key));
    }
}

fn higherlower() -> Option<&'static BoardDef> {
    GamblingBoards.boards().iter().find(|b| b.key == HIGHERLOWER.key)
}

async fn score(
    pool: &PgPool,
    user: i64,
    score: i64,
    at: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let at: Timestamp = at.parse()?;
    let mut conn = pool.acquire().await?;
    let bump = Bump { user, stat: HIGHERLOWER, amount: score };
    bump_at(&mut conn, Slot::Zayden, None, &[bump], at).await?;
    Ok(())
}

/// The page as `(user, value)`, after checking that `rank_of` agrees with it.
async fn ranked(
    pool: &PgPool,
    q: BoardQuery,
) -> Result<Vec<(u64, i64)>, ContractError> {
    let mut rows = Vec::new();
    for entry in entries(pool, q).await? {
        if let Subject::User(user) = entry.subject {
            rows.push((user.get(), entry.value));
            let rank = GamblingBoards.rank_of(pool, &q, user).await?;
            assert_eq!(rank, u64::try_from(rows.len()).ok(), "{user}");
        }
    }
    Ok(rows)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_lower_score_changes_nothing(pool: PgPool) {
    insert_wallets(&pool, Slot::Zayden, &[1], |_, _| 0).await.unwrap();
    let user = UserId::new(1);

    let mut reached = Vec::new();
    for value in [7, 3] {
        let mut tx = pool.begin().await.unwrap();
        StatsManager::higherlower(&mut tx, Slot::Zayden, user, value).await.unwrap();
        tx.commit().await.unwrap();
        reached.push(
            sqlx::query!(
                r#"SELECT period, value, reached_at::text AS "at!" FROM stat_values
                WHERE stat = $1 AND user_id = 1 AND value > 0 ORDER BY period"#,
                HIGHERLOWER.key
            )
            .fetch_all(&pool)
            .await
            .unwrap()
            .into_iter()
            .map(|row| (row.period, row.value, row.at))
            .collect::<Vec<_>>(),
        );
    }

    assert_eq!(reached[0], reached[1]);
    let periods: Vec<_> = reached[0]
        .iter()
        .map(|(period, value, _)| (period.as_str(), *value))
        .collect();
    assert_eq!(periods, [("all", 7), ("month", 7), ("week", 7)]);

    let stored = sqlx::query!(
        "SELECT higher_or_lower_score, weekly_higher_or_lower_score
        FROM gambling_stats WHERE slot = 'zayden' AND user_id = 1"
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (stored.higher_or_lower_score, stored.weekly_higher_or_lower_score),
        (7, 0)
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn week_and_month_boards_read_their_own_period(pool: PgPool) {
    let now = Timestamp::now().to_string();
    score(&pool, 1, 9, "2026-03-04T12:00:00Z").await.unwrap();
    score(&pool, 2, 4, &now).await.unwrap();

    for period in [BoardPeriod::Week, BoardPeriod::Month] {
        let q =
            BoardQuery { period, ..query(higherlower().unwrap(), Place::Global, 1) };
        assert_eq!(ranked(&pool, q).await.unwrap(), [(2, 4)]);
    }
    let all_time = query(higherlower().unwrap(), Place::Global, 1);
    assert_eq!(ranked(&pool, all_time).await.unwrap(), [(1, 9), (2, 4)]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_closed_period_is_read_through_its_start(pool: PgPool) {
    score(&pool, 1, 9, "2026-03-04T12:00:00Z").await.unwrap();
    score(&pool, 2, 4, "2026-03-11T12:00:00Z").await.unwrap();

    for (period, start, expected) in [
        (BoardPeriod::Week, date(2026, 3, 2), vec![(1, 9)]),
        (BoardPeriod::Week, date(2026, 3, 9), vec![(2, 4)]),
        (BoardPeriod::Month, date(2026, 3, 1), vec![(1, 9), (2, 4)]),
        (BoardPeriod::Month, date(2026, 2, 1), Vec::new()),
    ] {
        let q = BoardQuery {
            period,
            start: Some(start),
            ..query(higherlower().unwrap(), Place::Global, 1)
        };
        assert_eq!(ranked(&pool, q).await.unwrap(), expected);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_first_to_reach_a_score_ranks_first(pool: PgPool) {
    let at = "2026-03-04T12:00:00Z";
    score(&pool, 20, 5, at).await.unwrap();
    score(&pool, 10, 5, at).await.unwrap();
    score(&pool, 20, 5, at).await.unwrap();

    let all_time = query(higherlower().unwrap(), Place::Global, 1);
    let week = BoardQuery {
        period: BoardPeriod::Week,
        start: Some(date(2026, 3, 2)),
        ..all_time
    };
    for q in [all_time, week] {
        assert_eq!(ranked(&pool, q).await.unwrap(), [(20, 5), (10, 5)]);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn server_periods_only_rank_the_servers_players(pool: PgPool) {
    insert_wallets(&pool, Slot::Zayden, &[1, 2], |_, _| 0).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    members::seen(&mut conn, Slot::Zayden, HOME, &[2]).await.unwrap();
    score(&pool, 1, 9, "2026-03-04T12:00:00Z").await.unwrap();
    score(&pool, 2, 4, "2026-03-04T12:00:00Z").await.unwrap();

    for period in [BoardPeriod::Week, BoardPeriod::Month] {
        let start = period.start("2026-03-04T12:00:00Z".parse().unwrap());
        let server = BoardQuery {
            period,
            start,
            ..query(higherlower().unwrap(), Place::Server(HOME), 1)
        };
        assert_eq!(ranked(&pool, server).await.unwrap(), [(2, 4)]);
        let outsider = GamblingBoards.rank_of(&pool, &server, UserId::new(1)).await;
        assert_eq!(outsider.unwrap(), None);
    }
}
