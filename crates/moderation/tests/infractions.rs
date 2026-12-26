use moderation::{
    BAN_POINTS,
    InfractionKind,
    InfractionRow,
    NewInfraction,
    REASON_MAX_CHARS,
    check_may_punish,
    recent_points,
};
use serenity::all::{GuildId, Permissions, UserId};
use sqlx::PgPool;
use zayden_core::paginate::{PAGE_SIZE, Window};

const HOME: GuildId = GuildId::new(1_001);
const AWAY: GuildId = GuildId::new(1_002);
const TARGET: UserId = UserId::new(7);

async fn record(
    pool: &PgPool,
    guild_id: GuildId,
    points: i32,
    reason: &str,
) -> sqlx::Result<()> {
    NewInfraction {
        guild_id,
        target_id: TARGET,
        target_username: "target",
        kind: InfractionKind::Warn,
        moderator_id: UserId::new(8),
        moderator_username: "moderator",
        points,
        reason,
    }
    .record(pool)
    .await
}

async fn page(
    pool: &PgPool,
    guild_id: GuildId,
    recent: bool,
    page: u32,
) -> sqlx::Result<(Vec<String>, bool)> {
    let window = Window::new(page, PAGE_SIZE);
    let (rows, has_next) =
        InfractionRow::page(pool, guild_id, TARGET, recent, window).await?;
    Ok((rows.into_iter().map(|row| row.reason).collect(), has_next))
}

fn reasons(numbers: impl Iterator<Item = u32>) -> Vec<String> {
    numbers.map(|n| format!("reason {n}")).collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn infractions_stay_in_the_server_that_gave_them(pool: PgPool) {
    record(&pool, HOME, 1, "home").await.unwrap();
    record(&pool, AWAY, 4, "away").await.unwrap();

    for recent in [true, false] {
        for (guild, reason) in [(HOME, "home"), (AWAY, "away")] {
            let found = page(&pool, guild, recent, 1).await.unwrap();
            assert_eq!(found, (vec![reason.to_owned()], false));
        }
    }
    assert_eq!(recent_points(&pool, HOME, TARGET).await.unwrap(), 1);
    assert_eq!(recent_points(&pool, AWAY, TARGET).await.unwrap(), 4);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn recent_leaves_out_infractions_older_than_six_months(pool: PgPool) {
    record(&pool, HOME, 1, "old").await.unwrap();
    sqlx::query!("UPDATE infractions SET created_at = now() - INTERVAL '7 months'")
        .execute(&pool)
        .await
        .unwrap();
    record(&pool, HOME, 2, "new").await.unwrap();

    let recent = page(&pool, HOME, true, 1).await.unwrap().0;
    let all = page(&pool, HOME, false, 1).await.unwrap().0;
    assert_eq!(recent, ["new"]);
    assert_eq!(all, ["new", "old"]);
    assert_eq!(recent_points(&pool, HOME, TARGET).await.unwrap(), 2);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pages_run_newest_first_without_gaps_or_repeats(pool: PgPool) {
    let total = PAGE_SIZE * 2 + 5;
    for n in 1..=total {
        record(&pool, HOME, 1, &format!("reason {n}")).await.unwrap();
    }

    let mut left = reasons((1..=total).rev());
    for (number, has_next) in [(1, true), (2, true), (3, false)] {
        let rest = left.split_off(left.len().min(PAGE_SIZE as usize));
        let found = page(&pool, HOME, false, number).await.unwrap();
        assert_eq!(found, (left, has_next), "page {number}");
        left = rest;
    }
    assert_eq!(left, Vec::<String>::new());
    assert_eq!(page(&pool, HOME, false, 4).await.unwrap(), (Vec::new(), false));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn points_add_up_past_the_width_of_one_record(pool: PgPool) {
    assert_eq!(recent_points(&pool, HOME, TARGET).await.unwrap(), 0);

    record(&pool, HOME, i32::MAX, "one").await.unwrap();
    record(&pool, HOME, i32::MAX, "two").await.unwrap();

    let points = recent_points(&pool, HOME, TARGET).await.unwrap();
    assert_eq!(points, i64::from(i32::MAX) * 2);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_longest_reason_is_recorded(pool: PgPool) {
    let longest = "é".repeat(usize::from(REASON_MAX_CHARS));
    record(&pool, HOME, 1, &longest).await.unwrap();

    assert_eq!(page(&pool, HOME, true, 1).await.unwrap().0, [longest.as_str()]);

    let too_long = format!("{longest}é");
    assert!(record(&pool, HOME, 1, &too_long).await.is_err());
}

#[test]
fn only_a_ban_needs_the_ban_permission() {
    let moderator = Some(Permissions::MODERATE_MEMBERS);
    assert!(check_may_punish(BAN_POINTS - 1, moderator).is_ok());
    assert!(check_may_punish(BAN_POINTS, moderator).is_err());
    assert!(check_may_punish(BAN_POINTS, None).is_err());
    for held in [Permissions::BAN_MEMBERS, Permissions::ADMINISTRATOR] {
        assert!(check_may_punish(BAN_POINTS, Some(held)).is_ok());
    }
}
