mod common;
#[path = "common/seed.rs"]
mod seed;

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use common::app;
use contracts::levels::level_for_total;
use contracts::{ContractError, LevelUp, LevelUpListener};
use levels::{LeaderboardRow, MessageXp, RankRow, XpRow, award_message};
use seed::{seed_carryover, seed_guild_row};
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::restrictions::{Action, NewRestriction, lift, restrict};
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder};

const GUILD: GuildId = GuildId::new(1_001);
const OTHER_GUILD: GuildId = GuildId::new(1_002);
const USER: UserId = UserId::new(2_001);

#[derive(Default)]
struct Spy {
    events: Mutex<Vec<LevelUp>>,
}

impl Spy {
    fn events(&self) -> Vec<LevelUp> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[async_trait]
impl LevelUpListener for Spy {
    async fn on_level_up(
        &self,
        _conn: &mut PgConnection,
        ev: &LevelUp,
    ) -> Result<(), ContractError> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner).push(*ev);
        Ok(())
    }
}

/// Writes a huge carry-over, then fails on a database error.
struct Failing;

#[async_trait]
impl LevelUpListener for Failing {
    async fn on_level_up(
        &self,
        conn: &mut PgConnection,
        ev: &LevelUp,
    ) -> Result<(), ContractError> {
        sqlx::query!(
            "INSERT INTO level_carryover (slot, user_id, total_xp, message_count)
            VALUES ($1, $2, 1000000, 0)
            ON CONFLICT (slot, user_id) DO UPDATE SET total_xp = level_carryover.total_xp + 1000000",
            ev.slot.as_str(),
            ev.user.get().cast_signed()
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query_scalar!(r#"SELECT 1 / $1::int AS "n!""#, 0)
            .fetch_one(&mut *conn)
            .await?;
        Ok(())
    }
}

fn caps(
    app: &Arc<AppState>,
    listeners: Vec<(&'static str, Arc<dyn LevelUpListener>)>,
) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    for (module, listener) in listeners {
        builder.offer::<dyn LevelUpListener>(module, listener);
    }
    builder.build(Arc::clone(app))
}

async fn global_total(
    pool: &PgPool,
    slot: Slot,
    user: UserId,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar!(
        r#"SELECT total_xp AS "total_xp!" FROM global_levels WHERE slot = $1 AND user_id = $2"#,
        slot.as_str(),
        user.get().cast_signed()
    )
    .fetch_optional(pool)
    .await
}

async fn guild_total(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: UserId,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar!(
        "SELECT total_xp FROM guild_levels WHERE slot = $1 AND guild_id = $2 AND user_id = $3",
        slot.as_str(),
        guild.get().cast_signed(),
        user.get().cast_signed()
    )
    .fetch_optional(pool)
    .await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn global_is_the_sum_of_guilds_plus_carryover(pool: PgPool) {
    let app = app(&pool);
    let caps = Capabilities::empty(Arc::clone(&app));
    seed_carryover(&pool, Slot::Zayden, USER, 500).await.unwrap();

    award_message(&pool, &caps, Slot::Zayden, GUILD, USER, MessageXp::new(20))
        .await
        .unwrap()
        .unwrap();
    award_message(&pool, &caps, Slot::Zayden, OTHER_GUILD, USER, MessageXp::new(15))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(global_total(&pool, Slot::Zayden, USER).await.unwrap(), Some(535));

    let (level, into) = level_for_total(535);
    let xp = XpRow::get(&pool, Slot::Zayden, USER).await.unwrap().unwrap();
    assert_eq!((xp.level, i64::from(xp.xp), xp.total_xp), (level, into, 535));

    let rank = RankRow::get(&pool, Slot::Zayden, USER).await.unwrap().unwrap();
    assert_eq!((rank.level, i64::from(rank.xp)), (level, into));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_gate_holds_a_second_message_within_a_minute(pool: PgPool) {
    let app = app(&pool);
    let spy = Arc::new(Spy::default());
    let caps = caps(&app, vec![("spy", Arc::<Spy>::clone(&spy))]);
    seed_carryover(&pool, Slot::Zayden, USER, 95).await.unwrap();

    let first =
        award_message(&pool, &caps, Slot::Zayden, GUILD, USER, MessageXp::new(20))
            .await
            .unwrap();
    let second =
        award_message(&pool, &caps, Slot::Zayden, GUILD, USER, MessageXp::new(20))
            .await
            .unwrap();

    assert!(first.is_some());
    assert_eq!(second, None);
    assert_eq!(global_total(&pool, Slot::Zayden, USER).await.unwrap(), Some(115));
    assert_eq!(spy.events().len(), 1, "only the first grant crossed a level");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn listeners_get_guild_and_global_level_ups(pool: PgPool) {
    let app = app(&pool);
    let spy = Arc::new(Spy::default());
    let caps = caps(&app, vec![("spy", Arc::<Spy>::clone(&spy))]);
    // Guild row 95/100 into level 0; global 245 -> 265 crosses 253 (level 2).
    seed_guild_row(&pool, Slot::Zayden, GUILD, USER, 95, 0, 95).await.unwrap();
    seed_carryover(&pool, Slot::Zayden, USER, 150).await.unwrap();

    let award =
        award_message(&pool, &caps, Slot::Zayden, GUILD, USER, MessageXp::new(20))
            .await
            .unwrap()
            .unwrap();

    assert_eq!(award.guild_level, Some(1));
    assert_eq!((award.global_before, award.global_after), (1, 2));
    assert_eq!(spy.events(), [
        LevelUp { slot: Slot::Zayden, guild: Some(GUILD), user: USER, level: 1 },
        LevelUp { slot: Slot::Zayden, guild: None, user: USER, level: 2 },
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn one_message_can_cross_several_levels(pool: PgPool) {
    let app = app(&pool);
    let spy = Arc::new(Spy::default());
    let caps = caps(&app, vec![("spy", Arc::<Spy>::clone(&spy))]);
    // 100 XP for level 1 and 153 for level 2, so 465 + 5 reaches level 3 with 5
    // left.
    seed_guild_row(&pool, Slot::Zayden, GUILD, USER, 450, 0, 450).await.unwrap();

    let award =
        award_message(&pool, &caps, Slot::Zayden, GUILD, USER, MessageXp::new(20))
            .await
            .unwrap()
            .unwrap();

    assert_eq!(award.guild_level, Some(3));
    assert_eq!((award.global_before, award.global_after), (2, 3));
    let row =
        XpRow::guild_get(&pool, Slot::Zayden, GUILD, USER).await.unwrap().unwrap();
    assert_eq!((row.level, row.xp, row.total_xp), (3, 5, 470));
    assert_eq!(
        spy.events().iter().map(|e| (e.guild, e.level)).collect::<Vec<_>>(),
        [(Some(GUILD), 1), (Some(GUILD), 2), (Some(GUILD), 3), (None, 3)]
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failing_listener_keeps_the_xp_and_the_others_run(pool: PgPool) {
    let app = app(&pool);
    let spy = Arc::new(Spy::default());
    let caps = caps(&app, vec![
        ("failing", Arc::new(Failing)),
        ("spy", Arc::<Spy>::clone(&spy)),
    ]);
    seed_guild_row(&pool, Slot::Zayden, GUILD, USER, 95, 0, 95).await.unwrap();
    seed_carryover(&pool, Slot::Zayden, USER, 150).await.unwrap();

    award_message(&pool, &caps, Slot::Zayden, GUILD, USER, MessageXp::new(20))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        guild_total(&pool, Slot::Zayden, GUILD, USER).await.unwrap(),
        Some(115)
    );
    assert_eq!(
        global_total(&pool, Slot::Zayden, USER).await.unwrap(),
        Some(265),
        "the failing listener's write is rolled back"
    );
    assert_eq!(
        spy.events().iter().map(|e| (e.guild, e.level)).collect::<Vec<_>>(),
        [(Some(GUILD), 1), (None, 2)]
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn slots_do_not_share_totals(pool: PgPool) {
    let app = app(&pool);
    let spy = Arc::new(Spy::default());
    let caps = caps(&app, vec![("spy", Arc::<Spy>::clone(&spy))]);
    let maria_only = UserId::new(2_002);
    seed_guild_row(&pool, Slot::Maria, GUILD, USER, 0, 9, 10_000).await.unwrap();
    seed_carryover(&pool, Slot::Maria, USER, 5_000).await.unwrap();
    seed_carryover(&pool, Slot::Maria, maria_only, 9_000).await.unwrap();

    let award =
        award_message(&pool, &caps, Slot::Zayden, GUILD, USER, MessageXp::new(20))
            .await
            .unwrap()
            .unwrap();

    assert_eq!((award.global_before, award.global_after), (0, 0));
    assert_eq!(spy.events(), []);
    assert_eq!(global_total(&pool, Slot::Zayden, USER).await.unwrap(), Some(20));
    assert_eq!(global_total(&pool, Slot::Maria, USER).await.unwrap(), Some(15_000));
    assert_eq!(
        guild_total(&pool, Slot::Maria, GUILD, USER).await.unwrap(),
        Some(10_000)
    );

    let board = LeaderboardRow::global_leaderboard(&pool, Slot::Zayden, 1, 10)
        .await
        .unwrap();
    let ids: Vec<i64> = board.iter().map(|r| r.user_id).collect();
    assert_eq!(ids, [USER.get().cast_signed()]);
    assert_eq!(
        RankRow::user_rank(&pool, Slot::Zayden, maria_only).await.unwrap(),
        None
    );
    assert_eq!(
        RankRow::user_rank(&pool, Slot::Maria, maria_only).await.unwrap(),
        Some(2),
        "behind USER's 15,000 Maria XP"
    );

    let guild_board =
        LeaderboardRow::guild_leaderboard(&pool, Slot::Zayden, GUILD, 1, 10)
            .await
            .unwrap();
    assert_eq!(guild_board.len(), 1);
    assert_eq!(guild_board[0].total_xp, 20);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn global_level_ups_ignore_the_guilds_gambling_state(pool: PgPool) {
    let app = app(&pool);
    let gambling = Arc::new(Spy::default());
    let caps = caps(&app, vec![("gambling", Arc::<Spy>::clone(&gambling))]);
    app.modules
        .set(GUILD.get().cast_signed(), Slot::Zayden, "gambling", false)
        .await
        .unwrap();
    seed_guild_row(&pool, Slot::Zayden, GUILD, USER, 95, 0, 95).await.unwrap();
    seed_carryover(&pool, Slot::Zayden, USER, 150).await.unwrap();

    award_message(&pool, &caps, Slot::Zayden, GUILD, USER, MessageXp::new(20))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        gambling.events(),
        [LevelUp { slot: Slot::Zayden, guild: None, user: USER, level: 2 }],
        "the guild event is filtered by enablement, the global one is not"
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_global_board_orders_by_total_then_user(pool: PgPool) {
    let (a, b, c) = (UserId::new(11), UserId::new(12), UserId::new(13));
    seed_carryover(&pool, Slot::Zayden, a, 300).await.unwrap();
    seed_carryover(&pool, Slot::Zayden, b, 500).await.unwrap();
    seed_guild_row(&pool, Slot::Zayden, GUILD, c, 0, 0, 100).await.unwrap();
    seed_carryover(&pool, Slot::Zayden, c, 200).await.unwrap();

    let board = LeaderboardRow::global_leaderboard(&pool, Slot::Zayden, 1, 10)
        .await
        .unwrap();
    assert_eq!(board.iter().map(|r| (r.user_id, r.total_xp)).collect::<Vec<_>>(), [
        (12, 500),
        (11, 300),
        (13, 300)
    ]);
    let (level, into) = level_for_total(500);
    assert_eq!((board[0].level, i64::from(board[0].xp)), (level, into));

    for (rank, user) in [(1, b), (2, a), (3, c)] {
        assert_eq!(
            RankRow::user_rank(&pool, Slot::Zayden, user).await.unwrap(),
            Some(rank)
        );
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_restricted_member_earns_nothing_in_that_server(pool: PgPool) {
    let app = app(&pool);
    let caps = caps(&app, Vec::new());
    let guild = GUILD.get().cast_signed();
    let user = USER.get().cast_signed();
    let mut conn = pool.acquire().await.unwrap();
    restrict(&mut conn, &NewRestriction {
        guild,
        user,
        action: Action::Xp,
        by: 9,
        reason: None,
        until: None,
    })
    .await
    .unwrap();
    let award = async |guild| {
        award_message(&pool, &caps, Slot::Zayden, guild, USER, MessageXp::new(20))
            .await
            .unwrap()
    };

    assert_eq!(award(GUILD).await, None);
    assert_eq!(guild_total(&pool, Slot::Zayden, GUILD, USER).await.unwrap(), None);
    assert!(award(OTHER_GUILD).await.is_some());

    assert!(lift(&pool, guild, user, Action::Xp).await.unwrap());
    assert!(award(GUILD).await.is_some(), "the one-minute gate stayed open");
}
