use contracts::{
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    LevelUp,
    LevelUpListener,
    Place,
    Subject,
};
use gambling::{CoinReward, GamblingBoards, GamblingError, members};
use serde_json::json;
use serenity::all::{
    FullEvent,
    Guild,
    GuildCreateGuild,
    GuildId,
    Member,
    User,
    UserId,
};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::HandlerError;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const ALICE: UserId = UserId::new(10);
const BOB: UserId = UserId::new(20);
/// Has no `gambling` row.
const STRANGER: UserId = UserId::new(30);

async fn seed(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO users (id, username) VALUES (10, 'alice'), (20, 'bob'), (30, 'stranger')"
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins)
        VALUES ('zayden', 10, 500), ('zayden', 20, 500), ('maria', 10, 500)"
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn stored(pool: &PgPool) -> sqlx::Result<Vec<(String, i64, i64)>> {
    let rows = sqlx::query!(
        "SELECT slot, guild_id, user_id FROM gambling_guild_members ORDER BY 1, 2, 3"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.slot, row.guild_id, row.user_id)).collect())
}

fn row(slot: Slot, guild: i64, user: i64) -> (String, i64, i64) {
    (slot.as_str().to_owned(), guild, user)
}

fn user(id: UserId) -> User {
    let mut user = User::default();
    user.id = id;
    user
}

fn member(guild: GuildId, id: UserId) -> Member {
    let mut member = Member::default();
    member.guild_id = guild;
    member.user = user(id);
    member
}

fn guild_create(guild: GuildId, ids: &[UserId]) -> FullEvent {
    let mut created = Guild::default();
    created.id = guild;
    for id in ids {
        created.members.insert(member(guild, *id));
    }
    FullEvent::GuildCreate {
        guild: GuildCreateGuild::Available(created),
        is_new: None,
    }
}

fn joined(guild: GuildId, id: UserId) -> FullEvent {
    FullEvent::GuildMemberAddition { new_member: member(guild, id) }
}

fn removed(guild: GuildId, id: UserId) -> FullEvent {
    FullEvent::GuildMemberRemoval {
        guild_id: guild,
        user: user(id),
        member_data_if_available: None,
    }
}

const fn level_up(guild: GuildId, user: UserId) -> LevelUp {
    LevelUp { slot: Slot::Zayden, guild: Some(guild), user, level: 5 }
}

async fn coin_board(
    pool: &PgPool,
    guild: GuildId,
) -> Result<Vec<Subject>, Box<dyn std::error::Error>> {
    let board = GamblingBoards.boards().first().ok_or("no boards")?;
    let q = BoardQuery {
        slot: Slot::Zayden,
        board,
        place: Place::Server(guild),
        period: BoardPeriod::All,
        start: None,
        page: 1,
    };
    let page = GamblingBoards.page(pool, &q).await?;
    Ok(page.entries.into_iter().map(|entry| entry.subject).collect())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn seen_skips_users_without_a_wallet(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let mut conn = pool.acquire().await?;

    members::seen(&mut conn, Slot::Zayden, HOME, &[10, 20, 30, 999]).await?;
    members::seen(&mut conn, Slot::Maria, HOME, &[10, 20]).await?;
    members::seen(&mut conn, Slot::Zayden, AWAY, &[]).await?;

    assert_eq!(stored(&pool).await?, [
        row(Slot::Maria, 1, 10),
        row(Slot::Zayden, 1, 10),
        row(Slot::Zayden, 1, 20),
    ]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_successful_run_records_the_caller_once(pool: PgPool) -> TestResult {
    seed(&pool).await?;

    for _ in 0..2 {
        members::after_run(&pool, Slot::Zayden, Some(HOME), ALICE, Ok(())).await?;
    }
    members::after_run(&pool, Slot::Zayden, Some(HOME), STRANGER, Ok(())).await?;
    members::after_run(&pool, Slot::Zayden, None, BOB, Ok(())).await?;

    assert_eq!(stored(&pool).await?, [row(Slot::Zayden, 1, 10)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failing_run_records_nothing(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let failed = Err(HandlerError::from(GamblingError::InvalidAmount));

    let run =
        members::after_run(&pool, Slot::Zayden, Some(HOME), ALICE, failed).await;

    assert!(matches!(run, Err(HandlerError::Module { .. })));
    assert_eq!(stored(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failed_write_does_not_fail_the_run(pool: PgPool) {
    pool.close().await;

    let run =
        members::after_run(&pool, Slot::Zayden, Some(HOME), ALICE, Ok(())).await;

    assert!(run.is_ok());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn guild_create_records_its_member_list(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let unavailable: GuildCreateGuild =
        serde_json::from_value(json!({ "id": "2", "unavailable": true }))?;
    let unavailable = FullEvent::GuildCreate { guild: unavailable, is_new: None };

    let ev = guild_create(HOME, &[ALICE, BOB, STRANGER]);
    members::on_event(&pool, Slot::Zayden, &ev).await?;
    members::on_event(&pool, Slot::Zayden, &ev).await?;
    members::on_event(&pool, Slot::Zayden, &unavailable).await?;

    assert_eq!(stored(&pool).await?, [
        row(Slot::Zayden, 1, 10),
        row(Slot::Zayden, 1, 20)
    ]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn members_join_and_leave_one_guild_and_slot(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    for guild in [HOME, AWAY] {
        for id in [ALICE, STRANGER] {
            members::on_event(&pool, Slot::Zayden, &joined(guild, id)).await?;
        }
    }
    members::on_event(&pool, Slot::Maria, &joined(HOME, ALICE)).await?;
    assert_eq!(stored(&pool).await?, [
        row(Slot::Maria, 1, 10),
        row(Slot::Zayden, 1, 10),
        row(Slot::Zayden, 2, 10),
    ]);

    let left = removed(HOME, ALICE);
    members::on_event(&pool, Slot::Zayden, &left).await?;
    members::on_event(&pool, Slot::Zayden, &left).await?;
    assert_eq!(stored(&pool).await?, [
        row(Slot::Maria, 1, 10),
        row(Slot::Zayden, 2, 10)
    ]);

    for _ in 0..2 {
        members::on_event(&pool, Slot::Zayden, &joined(HOME, ALICE)).await?;
    }
    assert_eq!(stored(&pool).await?, [
        row(Slot::Maria, 1, 10),
        row(Slot::Zayden, 1, 10),
        row(Slot::Zayden, 2, 10),
    ]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_server_board_follows_membership(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    members::on_event(&pool, Slot::Zayden, &joined(HOME, ALICE)).await?;
    members::on_event(&pool, Slot::Zayden, &joined(AWAY, BOB)).await?;
    assert_eq!(coin_board(&pool, HOME).await?, [Subject::User(ALICE)]);
    assert_eq!(coin_board(&pool, AWAY).await?, [Subject::User(BOB)]);

    members::on_event(&pool, Slot::Zayden, &removed(HOME, ALICE)).await?;
    assert_eq!(coin_board(&pool, HOME).await?, []);
    assert_eq!(coin_board(&pool, AWAY).await?, [Subject::User(BOB)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_guild_level_up_records_without_paying(pool: PgPool) -> TestResult {
    seed(&pool).await?;
    let mut tx = pool.begin().await?;

    CoinReward.on_level_up(&mut tx, &level_up(HOME, ALICE)).await?;
    CoinReward.on_level_up(&mut tx, &level_up(HOME, STRANGER)).await?;
    tx.commit().await?;

    assert_eq!(stored(&pool).await?, [row(Slot::Zayden, 1, 10)]);
    let coins = sqlx::query_scalar!(
        "SELECT coins FROM gambling WHERE slot = 'zayden' AND user_id = 10"
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(coins, 500);
    Ok(())
}
