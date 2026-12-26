use contracts::eligibility::{eligible_at, newest_eligible};
use gambling::commands::send::SendManager;
use gambling::transfer::{check_restrictions, reserve};
use gambling::{GamblingError, tomorrow};
use jiff::Timestamp;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::restrictions::{self, Action, NewRestriction};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const DAY_ONE: &str = "2026-03-04T23:59:59Z";
const DAY_TWO: &str = "2026-03-05T00:00:00Z";

const GUILD: GuildId = GuildId::new(50);
const OTHER_GUILD: GuildId = GuildId::new(51);

const fn id(raw: i64) -> UserId {
    UserId::new(raw.unsigned_abs())
}

async fn wallet(pool: &PgPool, user: i64, coins: i64) -> sqlx::Result<()> {
    sqlx::query!("INSERT INTO users (id, username) VALUES ($1, 'tester')", user)
        .execute(pool)
        .await?;
    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins) VALUES ('zayden', $1, $2)",
        user,
        coins
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn prestige(pool: &PgPool, user: i64, prestige: i64) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO gambling_mine (slot, user_id, prestige) VALUES ('zayden', $1, $2)",
        user,
        prestige
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn attempt(
    pool: &PgPool,
    sender: i64,
    recipient: i64,
    amount: i64,
    at: Timestamp,
) -> gambling::Result<()> {
    let mut tx = pool.begin().await?;
    reserve(&mut tx, Slot::Zayden, GUILD, id(sender), id(recipient), amount, at)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn send(
    pool: &PgPool,
    sender: i64,
    recipient: i64,
    amount: i64,
) -> gambling::Result<bool> {
    SendManager::transfer(
        pool,
        Slot::Zayden,
        GUILD,
        id(sender),
        id(recipient),
        amount,
    )
    .await
}

/// `(user, sent, received)` of every stored row.
async fn counted(pool: &PgPool) -> sqlx::Result<Vec<(i64, i64, i64)>> {
    let rows = sqlx::query!(
        "SELECT user_id, sent, received FROM gambling_transfers ORDER BY user_id, day"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.user_id, row.sent, row.received)).collect())
}

const fn send_left(result: &gambling::Result<()>) -> Option<i64> {
    match result {
        Err(GamblingError::SendLimit { left, .. }) => Some(*left),
        _ => None,
    }
}

const fn receive_left(result: &gambling::Result<()>) -> Option<i64> {
    match result {
        Err(GamblingError::ReceiveLimit { left, .. }) => Some(*left),
        _ => None,
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_floor_cap_follows_the_senders_prestige(pool: PgPool) -> TestResult {
    wallet(&pool, 1, 0).await?;
    wallet(&pool, 3, 0).await?;
    prestige(&pool, 3, 2).await?;
    let at: Timestamp = DAY_ONE.parse()?;

    let over = attempt(&pool, 1, 2, 10_001, at).await;
    assert_eq!(send_left(&over), Some(10_000));
    attempt(&pool, 1, 2, 10_000, at).await?;
    assert_eq!(send_left(&attempt(&pool, 1, 2, 1, at).await), Some(0));

    let over = attempt(&pool, 3, 4, 30_001, at).await;
    assert_eq!(send_left(&over), Some(30_000));
    attempt(&pool, 3, 4, 30_000, at).await?;
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_poorer_of_two_rich_wallets_scales_the_cap(pool: PgPool) -> TestResult {
    wallet(&pool, 1, 1_000_000).await?;
    wallet(&pool, 2, 500_000).await?;
    let at: Timestamp = DAY_ONE.parse()?;

    let over = attempt(&pool, 1, 2, 50_001, at).await;
    assert_eq!(send_left(&over), Some(50_000));
    attempt(&pool, 1, 2, 50_000, at).await?;
    assert_eq!(counted(&pool).await?, [(1, 50_000, 0), (2, 0, 50_000)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_senders_limit_spans_recipients(pool: PgPool) -> TestResult {
    let at: Timestamp = DAY_ONE.parse()?;

    attempt(&pool, 1, 2, 6_000, at).await?;
    let refused = attempt(&pool, 1, 3, 6_000, at).await;

    let Err(GamblingError::SendLimit { left, resets }) = refused else {
        return Err("expected the sender's limit".into());
    };
    assert_eq!((left, resets), (4_000, tomorrow(Some(at))?));
    assert_eq!(counted(&pool).await?, [(1, 6_000, 0), (2, 0, 6_000)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn senders_share_the_recipients_limit(pool: PgPool) -> TestResult {
    let at: Timestamp = DAY_ONE.parse()?;

    attempt(&pool, 1, 9, 6_000, at).await?;
    assert_eq!(receive_left(&attempt(&pool, 2, 9, 6_000, at).await), Some(4_000));
    attempt(&pool, 2, 9, 4_000, at).await?;
    assert_eq!(receive_left(&attempt(&pool, 3, 9, 1, at).await), Some(0));
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_day_starts_at_zero_with_one_row_each(pool: PgPool) -> TestResult {
    attempt(&pool, 1, 2, 10_000, DAY_ONE.parse()?).await?;
    attempt(&pool, 1, 2, 10_000, DAY_TWO.parse()?).await?;

    assert_eq!(counted(&pool).await?, [(1, 10_000, 0), (2, 0, 10_000)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn young_accounts_neither_send_nor_receive(pool: PgPool) -> TestResult {
    let now = Timestamp::now();
    let young = newest_eligible(now) + (60_000 << 22);
    let ready = eligible_at(id(young)).as_second();

    let sender = attempt(&pool, young, 1, 1, now).await;
    assert!(matches!(
        sender,
        Err(GamblingError::AccountTooNew { yours: true, at }) if at == ready
    ));
    let recipient = attempt(&pool, 1, young, 1, now).await;
    assert!(matches!(
        recipient,
        Err(GamblingError::AccountTooNew { yours: false, at }) if at == ready
    ));
    assert_eq!(counted(&pool).await?, []);
    Ok(())
}

#[test]
fn refusals_say_why() {
    for (error, message) in [
        (
            GamblingError::AccountTooNew { yours: true, at: 5 },
            "Your account is too new to send coins. Try again <t:5:R>.",
        ),
        (
            GamblingError::AccountTooNew { yours: false, at: 5 },
            "Their account is too new to receive coins. Try again <t:5:R>.",
        ),
        (
            GamblingError::SendLimit { left: 4_000, resets: 5 },
            "You can send `4,000` more coins today. The limit resets <t:5:R>.",
        ),
        (
            GamblingError::ReceiveLimit { left: 0, resets: 5 },
            "They can receive `0` more coins today. The limit resets <t:5:R>.",
        ),
        (GamblingError::NotInServer, "They aren't in this server."),
        (
            GamblingError::Restricted { yours: true },
            "A moderator has stopped you from moving coins to or from other members in this server.",
        ),
        (
            GamblingError::Restricted { yours: false },
            "They can't send or receive coins in this server.",
        ),
    ] {
        assert_eq!(error.to_string(), message);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_unaffordable_send_counts_nothing(pool: PgPool) -> TestResult {
    wallet(&pool, 1, 10).await?;

    assert!(!send(&pool, 1, 2, 11).await?);
    assert_eq!(counted(&pool).await?, []);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_a_positive_amount_can_be_sent(pool: PgPool) -> TestResult {
    wallet(&pool, 1, 100).await?;
    wallet(&pool, 2, 100).await?;

    let zero = send(&pool, 1, 2, 0).await;
    assert!(matches!(zero, Err(GamblingError::ZeroAmount)), "{zero:?}");
    let negative = send(&pool, 1, 2, -50).await;
    assert!(matches!(negative, Err(GamblingError::NegativeAmount)), "{negative:?}");

    assert_eq!(counted(&pool).await?, []);
    let coins = sqlx::query_scalar!("SELECT coins FROM gambling ORDER BY user_id")
        .fetch_all(&pool)
        .await?;
    assert_eq!(coins, [100, 100]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn opposite_transfers_at_once_both_finish(pool: PgPool) -> TestResult {
    for pair in 0..10 {
        let (a, b) = (100 + pair * 2, 101 + pair * 2);
        wallet(&pool, a, 1_000).await?;
        wallet(&pool, b, 1_000).await?;

        let (there, back) =
            tokio::join!(send(&pool, b, a, 10), send(&pool, a, b, 20));

        assert!(there? && back?, "{pair}");
    }
    Ok(())
}

/// Two sends of 6,000 at once, after `earlier` coins already sent today.
async fn race(pool: &PgPool, earlier: i64) -> TestResult {
    for round in 0..10 {
        let sender = 100 + round * 3;
        wallet(pool, sender, 20_000).await?;
        wallet(pool, sender + 1, 0).await?;
        wallet(pool, sender + 2, 0).await?;
        if earlier > 0 {
            assert!(send(pool, sender, sender + 1, earlier).await?);
        }

        let (first, second) = tokio::join!(
            send(pool, sender, sender + 1, 6_000),
            send(pool, sender, sender + 2, 6_000)
        );

        let sent = [&first, &second].into_iter().filter(|r| matches!(r, Ok(true)));
        assert_eq!(sent.count(), 1, "{round}: {first:?} {second:?}");
        let refused = first.and(second);
        assert!(
            matches!(
                refused,
                Err(GamblingError::SendLimit { left, .. }) if left == 4_000 - earlier
            ),
            "{round}: {refused:?}"
        );
    }
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn first_transfers_at_once_cannot_pass_the_cap(pool: PgPool) -> TestResult {
    race(&pool, 0).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn later_transfers_at_once_cannot_pass_the_cap(pool: PgPool) -> TestResult {
    race(&pool, 100).await
}

async fn restrict(pool: &PgPool, guild: GuildId, user: i64) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    restrictions::restrict(&mut conn, &NewRestriction {
        guild: guild.get().cast_signed(),
        user,
        action: Action::Transfer,
        by: 9,
        reason: None,
        until: None,
    })
    .await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_restricted_member_neither_sends_nor_receives(pool: PgPool) -> TestResult {
    wallet(&pool, 1, 100).await?;
    wallet(&pool, 2, 100).await?;
    restrict(&pool, OTHER_GUILD, 1).await?;
    assert!(send(&pool, 1, 2, 10).await?, "another server's restriction");

    restrict(&pool, GUILD, 1).await?;
    let sent = send(&pool, 1, 2, 10).await;
    assert!(matches!(sent, Err(GamblingError::Restricted { yours: true })));
    let received = send(&pool, 2, 1, 10).await;
    assert!(matches!(received, Err(GamblingError::Restricted { yours: false })));

    let coins = sqlx::query_scalar!("SELECT coins FROM gambling ORDER BY user_id")
        .fetch_all(&pool)
        .await?;
    assert_eq!(coins, [90, 110]);
    assert_eq!(counted(&pool).await?, [(1, 10, 0), (2, 0, 10)]);
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_restriction_covers_both_sides_of_a_stake(pool: PgPool) -> TestResult {
    let check = async |you, other: Option<i64>| {
        check_restrictions(&pool, GUILD, id(you), other.map(id)).await
    };
    check(1, Some(2)).await?;

    restrict(&pool, GUILD, 1).await?;
    for (you, other, whose) in
        [(1, None, true), (1, Some(2), true), (2, Some(1), false)]
    {
        let refused = check(you, other).await;
        assert!(
            matches!(refused, Err(GamblingError::Restricted { yours }) if yours == whose),
            "{you} {other:?}: {refused:?}"
        );
    }
    check(2, None).await?;
    check(2, Some(3)).await?;
    Ok(())
}
