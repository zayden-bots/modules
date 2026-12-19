use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use contracts::levels::level_for_total;
use contracts::{ContractError, LevelUp, LevelUpListener};
use levels::{LeaderboardRow, MessageXp, RankRow, XpRow, award_message};
use secrecy::SecretString;
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::config::BotConfig;
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder};

const GUILD: GuildId = GuildId::new(1_001);
const OTHER_GUILD: GuildId = GuildId::new(1_002);
const USER: UserId = UserId::new(2_001);

fn config() -> BotConfig {
    BotConfig {
        discord_token: SecretString::from("test-bot-token"),
        bungie_api_key: None,
        ai_provider_key: None,
        google_api_key: None,
        discord_client_secret: None,
        spotify: None,
        ai_api_endpoint: String::new(),
        ai_model: String::new(),
        ai_model_structured: String::new(),
        ai_model_pro: String::new(),
        bot_owner: 0,
        zayden_guild: 0,
        llamad2_guild: 0,
        zayden_id: 0,
        maria_id: None,
        auto_leave: false,
        error_log_webhook: None,
        normal_log_webhook: None,
        cf_proxy_url: None,
        deadlock_api_key: None,
        youtube_cookies: None,
        palworld_paldex_url: None,
        palworld_palcalc_url: None,
        palworld_save_dir: None,
        palworld_uploads_dir: PathBuf::new(),
        pelican: None,
        jellyfin: None,
        hosting: None,
        redirect_uri: String::new(),
        dashboard_url: String::new(),
        bind_addr: String::new(),
        invite_url: None,
        upgrade_url: None,
        kofi_verification_token: None,
        patreon: None,
        youtube: None,
        discord_sku_pro: None,
        discord_sku_ultra: None,
        radio_stations: Arc::from(Vec::new()),
    }
}

fn app(pool: &PgPool) -> Arc<AppState> {
    Arc::new(AppState::new(pool.clone(), &config()))
}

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

async fn seed_user(pool: &PgPool, user: UserId) -> sqlx::Result<()> {
    zayden_app::parents::ensure_user(pool, user.get().cast_signed(), "test").await
}

async fn seed_carryover(
    pool: &PgPool,
    slot: Slot,
    user: UserId,
    total_xp: i64,
) -> sqlx::Result<()> {
    seed_user(pool, user).await?;
    sqlx::query!(
        "INSERT INTO level_carryover (slot, user_id, total_xp, message_count) VALUES ($1, $2, $3, 0)",
        slot.as_str(),
        user.get().cast_signed(),
        total_xp
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn seed_guild_row(
    pool: &PgPool,
    slot: Slot,
    guild: GuildId,
    user: UserId,
    xp: i32,
    level: i32,
    total_xp: i64,
) -> sqlx::Result<()> {
    seed_user(pool, user).await?;
    zayden_app::parents::ensure_guild(pool, guild.get().cast_signed()).await?;
    sqlx::query!(
        "INSERT INTO guild_levels (slot, guild_id, user_id, xp, level, total_xp, message_count, last_xp)
        VALUES ($1, $2, $3, $4, $5, $6, 1, now() - interval '1 hour')",
        slot.as_str(),
        guild.get().cast_signed(),
        user.get().cast_signed(),
        xp,
        level,
        total_xp
    )
    .execute(pool)
    .await?;
    Ok(())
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

    let board =
        LeaderboardRow::global_leaderboard(&pool, Slot::Zayden, 1).await.unwrap();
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
        LeaderboardRow::guild_leaderboard(&pool, Slot::Zayden, GUILD, 1)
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

    let board =
        LeaderboardRow::global_leaderboard(&pool, Slot::Zayden, 1).await.unwrap();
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
