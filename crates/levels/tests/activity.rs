mod common;
#[path = "common/discord.rs"]
mod discord;
#[path = "common/seed.rs"]
mod seed;

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use common::app;
use contracts::eligibility::RewardRules;
use contracts::{
    Activity,
    ActivityCx,
    ActivityEvent,
    ActivitySink,
    ContractError,
    LevelUp,
    LevelUpListener,
};
use discord::Discord;
use jiff::{SignedDuration, Timestamp};
use levels::{
    LevelsModule,
    MessageXp,
    XpRow,
    XpSource,
    award_message,
    blocked,
    save_percentages,
};
use seed::{seed_carryover, seed_guild_row};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;
use zayden_app::restrictions::{Action, NewRestriction, restrict};
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder, Module};

const GUILD: GuildId = GuildId::new(1_001);
const OTHER_GUILD: GuildId = GuildId::new(1_002);
const USER: UserId = UserId::new(2_001);
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

#[derive(Default)]
struct Spy(Mutex<Vec<(Option<GuildId>, i32)>>);

#[async_trait]
impl LevelUpListener for Spy {
    async fn on_level_up(
        &self,
        _conn: &mut PgConnection,
        ev: &LevelUp,
    ) -> Result<(), ContractError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((ev.guild, ev.level));
        Ok(())
    }
}

struct World {
    app: Arc<AppState>,
    caps: Capabilities,
    discord: Discord,
    spy: Arc<Spy>,
}

impl World {
    async fn new(pool: &PgPool) -> Self {
        let app = app(pool);
        let spy = Arc::new(Spy::default());
        let mut builder = CapabilityBuilder::new();
        LevelsModule::new().provide(&mut builder);
        builder.offer::<dyn LevelUpListener>("spy", Arc::<Spy>::clone(&spy));
        let caps = builder.build(Arc::clone(&app));
        Self { app, caps, discord: Discord::start().await, spy }
    }

    async fn send(&self, ev: &ActivityEvent) -> Result<(), ContractError> {
        let cx = ActivityCx {
            http: &self.discord.http,
            app: &self.app,
            caps: &self.caps,
        };
        for (_, sink) in self.caps.offered::<dyn ActivitySink>() {
            assert!(sink.wants(ev.kind));
            sink.on_activity(&cx, ev).await?;
        }
        Ok(())
    }

    fn level_ups(&self) -> Vec<(Option<GuildId>, i32)> {
        self.spy.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

fn answer(key: &str) -> ActivityEvent {
    ActivityEvent {
        guild: GUILD,
        slot: Slot::Zayden,
        user: USER,
        at: Timestamp::now(),
        key: key.to_owned(),
        channel: None,
        announce: false,
        kind: Activity::AnswerCorrect,
    }
}

/// XP and total in the guild; `None` without a row.
async fn xp_of(
    pool: &PgPool,
    guild: GuildId,
    user: UserId,
) -> sqlx::Result<Option<(i32, i64)>> {
    let row = XpRow::guild_get(pool, Slot::Zayden, guild, user).await?;
    Ok(row.map(|row| (row.xp, row.total_xp)))
}

async fn total(pool: &PgPool) -> sqlx::Result<i64> {
    Ok(xp_of(pool, GUILD, USER).await?.map_or(0, |(_, total)| total))
}

/// Rows in the receipts, member counters and server totals.
async fn written(pool: &PgPool) -> sqlx::Result<(i64, i64, i64)> {
    let row = sqlx::query!(
        r#"SELECT (SELECT count(*) FROM activity_receipts) AS "receipts!",
                  (SELECT count(*) FROM reward_counters) AS "counters!",
                  (SELECT count(*) FROM guild_reward_days) AS "days!""#
    )
    .fetch_one(pool)
    .await?;
    Ok((row.receipts, row.counters, row.days))
}

async fn units(pool: &PgPool, source: XpSource) -> sqlx::Result<Option<i32>> {
    sqlx::query_scalar!(
        "SELECT n FROM reward_counters
        WHERE user_id = $1 AND source = $2 AND day = (now() AT TIME ZONE 'UTC')::date",
        USER.get().cast_signed(),
        source.key()
    )
    .fetch_optional(pool)
    .await
}

async fn earned(pool: &PgPool, guild: GuildId) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar!(
        "SELECT earned FROM guild_reward_days WHERE guild_id = $1 ORDER BY day",
        guild.get().cast_signed()
    )
    .fetch_all(pool)
    .await
}

async fn rules(
    pool: &PgPool,
    min_account_days: i16,
    min_member_days: i16,
) -> sqlx::Result<()> {
    let guild = GUILD.get().cast_signed();
    zayden_app::parents::ensure_guild(pool, guild).await?;
    let mut conn = pool.acquire().await?;
    RewardRules { min_account_days, min_member_days }
        .save(&mut conn, guild, BY)
        .await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_retried_key_pays_once(pool: PgPool) {
    let world = World::new(&pool).await;

    world.send(&answer("trivia:1")).await.unwrap();
    world.send(&answer("trivia:1")).await.unwrap();

    assert_eq!(xp_of(&pool, GUILD, USER).await.unwrap(), Some((20, 20)));
    assert_eq!(units(&pool, XpSource::Trivia).await.unwrap(), Some(1));
    assert_eq!(earned(&pool, GUILD).await.unwrap(), [20]);
    assert_eq!(written(&pool).await.unwrap(), (1, 1, 1));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn two_activities_at_once_both_count(pool: PgPool) {
    let world = World::new(&pool).await;

    let (first, second) = (answer("trivia:1"), answer("trivia:2"));
    let (a, b) = tokio::join!(world.send(&first), world.send(&second));
    a.unwrap();
    b.unwrap();

    // The second is worth 20 × 10/11 × 450/470.
    assert_eq!(total(&pool).await.unwrap(), 37);
    assert_eq!(units(&pool, XpSource::Trivia).await.unwrap(), Some(2));
    assert_eq!(earned(&pool, GUILD).await.unwrap(), [37]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn one_activity_sent_twice_at_once_pays_once(pool: PgPool) {
    let world = World::new(&pool).await;

    let ev = answer("trivia:1");
    let (a, b) = tokio::join!(world.send(&ev), world.send(&ev));
    a.unwrap();
    b.unwrap();

    assert_eq!(total(&pool).await.unwrap(), 20);
    assert_eq!(units(&pool, XpSource::Trivia).await.unwrap(), Some(1));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn members_at_once_share_one_server_total(pool: PgPool) {
    let world = World::new(&pool).await;

    let events: Vec<_> = (1..=4)
        .map(|user| ActivityEvent { user: UserId::new(user), ..answer("trivia:1") })
        .collect();
    let [a, b, c, d] = &events[..] else { panic!("four events") };
    let sent =
        tokio::join!(world.send(a), world.send(b), world.send(c), world.send(d));
    for result in [sent.0, sent.1, sent.2, sent.3] {
        result.unwrap();
    }

    let mut paid = 0;
    for ev in &events {
        paid += xp_of(&pool, GUILD, ev.user).await.unwrap().unwrap().1;
    }
    assert_eq!(earned(&pool, GUILD).await.unwrap(), [paid]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_allowance_spans_servers_and_the_total_does_not(pool: PgPool) {
    let world = World::new(&pool).await;

    world.send(&answer("trivia:1")).await.unwrap();
    let elsewhere = ActivityEvent { guild: OTHER_GUILD, ..answer("trivia:2") };
    world.send(&elsewhere).await.unwrap();

    assert_eq!(xp_of(&pool, OTHER_GUILD, USER).await.unwrap(), Some((18, 18)));
    assert_eq!(earned(&pool, OTHER_GUILD).await.unwrap(), [18]);
    assert_eq!(units(&pool, XpSource::Trivia).await.unwrap(), Some(2));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_day_starts_over_and_clears_the_old_one(pool: PgPool) {
    let world = World::new(&pool).await;
    seed_guild_row(&pool, Slot::Zayden, GUILD, USER, 0, 0, 0).await.unwrap();
    sqlx::query!(
        "INSERT INTO reward_counters (slot, user_id, source, day, n)
        SELECT 'zayden', $1, source, (now() AT TIME ZONE 'UTC')::date - 1, 500
        FROM UNNEST(ARRAY['trivia', 'voice']) AS source",
        USER.get().cast_signed()
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO guild_reward_days (guild_id, slot, day, earned)
        VALUES ($1, 'zayden', (now() AT TIME ZONE 'UTC')::date - 1, 9000)",
        GUILD.get().cast_signed()
    )
    .execute(&pool)
    .await
    .unwrap();

    world.send(&answer("trivia:1")).await.unwrap();

    assert_eq!(total(&pool).await.unwrap(), 20);
    assert_eq!(written(&pool).await.unwrap(), (1, 1, 1), "only today is kept");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn active_members_raise_what_a_server_pays(pool: PgPool) {
    let world = World::new(&pool).await;
    for user in 11..=16 {
        let user = UserId::new(user);
        seed_guild_row(&pool, Slot::Zayden, GUILD, user, 0, 0, 100).await.unwrap();
    }
    sqlx::query!(
        "INSERT INTO guild_reward_days (guild_id, slot, day, earned)
        VALUES ($1, 'zayden', (now() AT TIME ZONE 'UTC')::date, 900)",
        GUILD.get().cast_signed()
    )
    .execute(&pool)
    .await
    .unwrap();

    world.send(&answer("trivia:1")).await.unwrap();

    assert_eq!(total(&pool).await.unwrap(), 10, "900 of 6 × 150 is half");
    assert_eq!(earned(&pool, GUILD).await.unwrap(), [910]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_young_account_earns_nothing(pool: PgPool) {
    let world = World::new(&pool).await;
    let now = Timestamp::now();
    let created = now - SignedDuration::from_hours(48);
    let young = (created.as_millisecond() - DISCORD_EPOCH_MS) << 22;
    let user = UserId::new(young.cast_unsigned());
    let ev = ActivityEvent { user, ..answer("trivia:1") };

    world.send(&ev).await.unwrap();
    assert_eq!(xp_of(&pool, GUILD, user).await.unwrap(), None);
    assert_eq!(written(&pool).await.unwrap(), (0, 0, 0));

    rules(&pool, 1, 0).await.unwrap();
    world.send(&ev).await.unwrap();
    assert_eq!(xp_of(&pool, GUILD, user).await.unwrap(), Some((20, 20)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_member_waits_for_the_servers_rule(pool: PgPool) {
    let world = World::new(&pool).await;
    rules(&pool, 7, 3).await.unwrap();
    let now = Timestamp::now();
    let (old, new, gone) = (UserId::new(11), UserId::new(12), UserId::new(13));
    world.discord.joined(old, now - SignedDuration::from_hours(80));
    world.discord.joined(new, now - SignedDuration::from_hours(60));

    for user in [old, new, gone] {
        world.send(&ActivityEvent { user, ..answer("trivia:1") }).await.unwrap();
    }

    assert_eq!(xp_of(&pool, GUILD, old).await.unwrap(), Some((20, 20)));
    assert_eq!(xp_of(&pool, GUILD, new).await.unwrap(), None);
    assert_eq!(
        xp_of(&pool, GUILD, gone).await.unwrap(),
        None,
        "someone who left is paid nothing"
    );

    let calls = world.discord.calls();
    world.send(&ActivityEvent { user: old, ..answer("trivia:2") }).await.unwrap();
    assert_eq!(world.discord.calls(), calls, "the join date is remembered");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_lookup_that_fails_is_tried_again(pool: PgPool) {
    let world = World::new(&pool).await;
    rules(&pool, 7, 3).await.unwrap();
    world.discord.joined(USER, Timestamp::now() - SignedDuration::from_hours(80));

    world.discord.set_down(true);
    let failed = world.send(&answer("trivia:1")).await;
    assert!(matches!(failed, Err(ContractError::Other(_))), "{failed:?}");
    assert_eq!(xp_of(&pool, GUILD, USER).await.unwrap(), None);
    assert_eq!(written(&pool).await.unwrap(), (0, 0, 0));

    world.discord.set_down(false);
    world.send(&answer("trivia:1")).await.unwrap();
    assert_eq!(xp_of(&pool, GUILD, USER).await.unwrap(), Some((20, 20)));
}

/// The member's ledger sums in the guild, as `(stat, value)`.
async fn ledger(pool: &PgPool) -> sqlx::Result<Vec<(String, i64)>> {
    let rows = sqlx::query!(
        r#"SELECT stat, sum(value)::bigint AS "value!" FROM activity_days
        WHERE slot = 'zayden' AND guild_id = $1 AND user_id = $2
        GROUP BY stat ORDER BY stat"#,
        GUILD.get().cast_signed(),
        USER.get().cast_signed()
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.stat, row.value)).collect())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn message_and_activity_xp_reach_the_ledger(pool: PgPool) {
    let world = World::new(&pool).await;
    let message = || {
        let xp = MessageXp::new(20);
        award_message(&pool, &world.caps, Slot::Zayden, GUILD, USER, xp)
    };

    message().await.unwrap().unwrap();
    let after_message =
        [("levels.messages", 1), ("levels.xp", 20)].map(|(s, v)| (s.to_owned(), v));
    assert_eq!(ledger(&pool).await.unwrap(), after_message);

    assert!(message().await.unwrap().is_none());
    assert_eq!(ledger(&pool).await.unwrap(), after_message, "held back");

    world.send(&answer("trivia:1")).await.unwrap();
    let guild_total = total(&pool).await.unwrap();
    assert!(guild_total > 20);
    assert_eq!(ledger(&pool).await.unwrap(), [
        ("levels.messages".to_owned(), 1),
        ("levels.xp".to_owned(), guild_total)
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_no_xp_channel_pays_nothing(pool: PgPool) {
    let world = World::new(&pool).await;
    blocked::add(&pool, GUILD.get().cast_signed(), 31, BY).await.unwrap();
    let at = |channel, key| ActivityEvent {
        channel: Some(GenericChannelId::new(channel)),
        ..answer(key)
    };

    world.send(&at(31, "trivia:1")).await.unwrap();
    world.send(&at(32, "trivia:2")).await.unwrap();
    assert_eq!(
        written(&pool).await.unwrap(),
        (0, 0, 0),
        "nor one that can't be looked up"
    );

    world.send(&answer("trivia:3")).await.unwrap();
    assert_eq!(total(&pool).await.unwrap(), 20, "no channel, no rule");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_source_at_zero_writes_nothing(pool: PgPool) {
    let world = World::new(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    let guild = GUILD.get().cast_signed();
    save_percentages(&mut conn, guild, &[(XpSource::Trivia, 0)], BY).await.unwrap();

    world.send(&answer("trivia:1")).await.unwrap();
    assert_eq!(xp_of(&pool, GUILD, USER).await.unwrap(), None);
    assert_eq!(written(&pool).await.unwrap(), (0, 0, 0));

    save_percentages(&mut conn, guild, &[(XpSource::Trivia, 50)], BY).await.unwrap();
    world.send(&answer("trivia:1")).await.unwrap();
    assert_eq!(total(&pool).await.unwrap(), 10);
}

/// `last_xp` as text, and the message count.
async fn gate(pool: &PgPool) -> sqlx::Result<(String, i64)> {
    let row = sqlx::query!(
        r#"SELECT last_xp::text AS "last_xp!", message_count FROM guild_levels
        WHERE guild_id = $1 AND user_id = $2"#,
        GUILD.get().cast_signed(),
        USER.get().cast_signed()
    )
    .fetch_one(pool)
    .await?;
    Ok((row.last_xp, row.message_count))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_activity_leaves_the_message_gate_alone(pool: PgPool) {
    let world = World::new(&pool).await;
    let message = || {
        let xp = MessageXp::new(20);
        award_message(&pool, &world.caps, Slot::Zayden, GUILD, USER, xp)
    };

    world.send(&answer("trivia:1")).await.unwrap();
    assert_eq!(gate(&pool).await.unwrap().1, 0);
    assert!(message().await.unwrap().is_some(), "an activity doesn't close it");

    let before = gate(&pool).await.unwrap();
    world.send(&answer("trivia:2")).await.unwrap();
    assert_eq!(gate(&pool).await.unwrap(), before);
    assert!(message().await.unwrap().is_none(), "nor open it");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn one_grant_can_cross_several_levels(pool: PgPool) {
    let world = World::new(&pool).await;
    seed_carryover(&pool, Slot::Zayden, USER, 100).await.unwrap();

    // 600 XP: 100, 153 and 212 for three levels, and 135 left.
    let kind = Activity::VoiceTime { minutes: 300 };
    world.send(&ActivityEvent { kind, ..answer("voice:1") }).await.unwrap();

    assert_eq!(xp_of(&pool, GUILD, USER).await.unwrap(), Some((135, 600)));
    assert_eq!(world.level_ups(), [
        (Some(GUILD), 1),
        (Some(GUILD), 2),
        (Some(GUILD), 3),
        (None, 2),
        (None, 3),
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_restricted_member_is_paid_elsewhere_only(pool: PgPool) {
    let world = World::new(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    restrict(&mut conn, &NewRestriction {
        guild: GUILD.get().cast_signed(),
        user: USER.get().cast_signed(),
        action: Action::Xp,
        by: 9,
        reason: None,
        until: None,
    })
    .await
    .unwrap();

    world.send(&answer("trivia:1")).await.unwrap();
    assert_eq!(xp_of(&pool, GUILD, USER).await.unwrap(), None);
    assert_eq!(written(&pool).await.unwrap(), (0, 0, 0));

    let elsewhere = ActivityEvent { guild: OTHER_GUILD, ..answer("trivia:2") };
    world.send(&elsewhere).await.unwrap();
    assert_eq!(xp_of(&pool, OTHER_GUILD, USER).await.unwrap(), Some((20, 20)));
}
