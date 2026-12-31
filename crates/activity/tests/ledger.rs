mod caps;

use activity::ledger::{self, Changed};
use contracts::Projection;
use counting::store::{self, Submission};
use counting::system::NumberSystem;
use counting::{CountingProjection, settings};
use gold_star::{GoldStarProjection, GoldStarRow};
use levels::{LevelsProjection, MessageXp, award_message};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;
use zayden_app::stats::{self, Bump, StatDef};

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
const GUILD: GuildId = GuildId::new(1);
const CHANNEL: i64 = 10;
const AUTHOR: UserId = UserId::new(100);
const TARGET: UserId = UserId::new(200);

fn projections() -> Vec<Box<dyn Projection>> {
    vec![
        Box::new(LevelsProjection),
        Box::new(CountingProjection),
        Box::new(GoldStarProjection),
    ]
}

/// Writes every total the way the modules do.
async fn seed(pool: &PgPool) -> Result<(), Box<dyn std::error::Error>> {
    let (guild, author) = (GUILD.get().cast_signed(), AUTHOR.get().cast_signed());
    let mut conn = pool.acquire().await?;
    for (key, amount) in [("arcade:1", 5), ("arcade:2", 3)] {
        let bump = |stat| Bump { user: author, stat, amount };
        let bumps = [
            bump(StatDef::counter("arcade.hangman")),
            bump(StatDef::max("arcade.hangman.best")),
        ];
        stats::bump(&mut conn, Slot::Zayden, Some(guild), key, &bumps).await?;
    }
    drop(conn);

    let caps = caps::caps(pool);
    let xp = MessageXp::new(150);
    award_message(pool, &caps, Slot::Zayden, GUILD, AUTHOR, xp).await?;

    settings::add_channel(pool, Slot::Zayden, guild, CHANNEL, true, BY).await?;
    for (user_id, value) in [(author, 1), (TARGET.get().cast_signed(), 2)] {
        let sub = Submission {
            user_id,
            message_id: 100 + value,
            value,
            alt: None,
            lenient: false,
            system: NumberSystem::Decimal,
            pro: false,
            bot: false,
        };
        store::apply(pool, CHANNEL, sub).await?;
    }

    GoldStarRow::give_star(pool, Slot::Zayden, AUTHOR, "a", TARGET, "t").await?;
    Ok(())
}

/// Every total, one line each.
async fn totals(pool: &PgPool) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar!(
        r#"SELECT format('%s %s %s %s', stat, period, user_id, value) AS "row!"
        FROM stat_values
        UNION ALL
        SELECT format('level %s %s %s %s %s', user_id, level, xp, total_xp, message_count)
        FROM guild_levels
        UNION ALL
        SELECT format('counting %s %s %s', user_id, correct, ranked)
        FROM counting_user_stats
        UNION ALL
        SELECT format('month %s %s %s', user_id, correct, ranked) FROM counting_monthly
        UNION ALL
        SELECT format('stars %s %s %s', id, given_stars, received_stars) FROM gold_stars
        ORDER BY 1"#
    )
    .fetch_all(pool)
    .await
}

/// Changes one row in each of the four tables behind the ledger's back.
async fn corrupt(pool: &PgPool) -> sqlx::Result<()> {
    let author = AUTHOR.get().cast_signed();
    sqlx::query!(
        "UPDATE stat_values SET value = 999
        WHERE stat = 'arcade.hangman' AND period = 'all' AND user_id = $1",
        author
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "UPDATE guild_levels SET total_xp = 999, level = 9, xp = 9 WHERE user_id = $1",
        author
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "UPDATE counting_user_stats SET correct = 999 WHERE user_id = $1",
        author
    )
    .execute(pool)
    .await?;
    sqlx::query!("UPDATE gold_stars SET given_stars = 999 WHERE id = $1", author)
        .execute(pool)
        .await?;
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_rebuild_restores_what_the_modules_wrote(pool: PgPool) {
    seed(&pool).await.unwrap();
    let projections = projections();
    let written = totals(&pool).await.unwrap();
    assert!(written.contains(&"level 100 1 50 150 1".to_owned()), "{written:?}");
    assert_eq!(ledger::check(&pool, &projections).await.unwrap(), []);

    corrupt(&pool).await.unwrap();
    let broken = totals(&pool).await.unwrap();
    let all_four = ["stat_values", "guild_levels", "counting", "gold_stars"]
        .map(|table| Changed { table, rows: 1 });

    assert_eq!(ledger::check(&pool, &projections).await.unwrap(), all_four);
    assert_eq!(totals(&pool).await.unwrap(), broken, "a check changes nothing");

    assert_eq!(ledger::rebuild(&pool, &projections).await.unwrap(), all_four);
    assert_eq!(ledger::check(&pool, &projections).await.unwrap(), []);
    assert_eq!(totals(&pool).await.unwrap(), written);
}

/// Months of the counting channel: month, member, counts, ranked counts.
async fn months(pool: &PgPool) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar!(
        r#"SELECT concat_ws(' ', month, user_id, correct, ranked) AS "row!"
        FROM counting_monthly ORDER BY month, user_id"#
    )
    .fetch_all(pool)
    .await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_months_the_ledger_saw_in_full_are_rebuilt(pool: PgPool) {
    let guild = GUILD.get().cast_signed();
    settings::add_channel(&pool, Slot::Zayden, guild, CHANNEL, true, BY)
        .await
        .unwrap();
    sqlx::query!(
        "INSERT INTO activity_days
            (guild_id, slot, stat, day, user_id, channel_id, kind, value)
        VALUES (1, 'zayden', 'counting.counts', '-infinity', 100, 10, 'counter', 10),
               (1, 'zayden', 'counting.counts', '2026-01-15', 100, 10, 'counter', 3),
               (1, 'zayden', 'counting.counts', '2026-02-10', 100, 10, 'counter', 4),
               (1, 'zayden', 'counting.ranked', '2026-02-10', 100, 10, 'counter', 2)"
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO counting_monthly (channel_id, month, user_id, guild_id, correct, ranked)
        VALUES (10, '2026-01-01', 100, 1, 99, 99),
               (10, '2026-02-01', 100, 1, 1, 1),
               (10, '2026-03-01', 200, 1, 7, 7)"
    )
    .execute(&pool)
    .await
    .unwrap();

    let changed = ledger::rebuild(&pool, &projections()).await.unwrap();

    assert_eq!(changed, [Changed { table: "counting", rows: 3 }]);
    assert_eq!(months(&pool).await.unwrap(), [
        "2026-01-01 100 99 99",
        "2026-02-01 100 4 2",
        "2026-03-01 200 0 0",
    ]);
    assert!(
        totals(&pool).await.unwrap().contains(&"counting 100 17 2".to_owned()),
        "the opening balance counts towards the total"
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn levels_follow_the_ledger(pool: PgPool) {
    sqlx::query!("INSERT INTO guilds (id) VALUES (1)").execute(&pool).await.unwrap();
    sqlx::query!("INSERT INTO users (id, username) VALUES (100, 'a'), (200, 't')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query!(
        "INSERT INTO guild_levels
            (slot, guild_id, user_id, total_xp, xp, level, message_count)
        VALUES ('zayden', 1, 100, 500, 1, 3, 20)"
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO activity_days (guild_id, slot, stat, day, user_id, kind, value)
        VALUES (1, 'zayden', 'levels.xp', '-infinity', 200, 'counter', 150)"
    )
    .execute(&pool)
    .await
    .unwrap();

    let changed = ledger::rebuild(&pool, &projections()).await.unwrap();

    assert_eq!(changed, [Changed { table: "guild_levels", rows: 2 }]);
    assert_eq!(totals(&pool).await.unwrap(), [
        "level 100 0 0 0 0",
        "level 200 1 50 150 0"
    ]);

    sqlx::query!("UPDATE guild_levels SET xp = 9 WHERE user_id = 200")
        .execute(&pool)
        .await
        .unwrap();
    let progress = [Changed { table: "guild_levels", rows: 1 }];
    assert_eq!(ledger::check(&pool, &projections()).await.unwrap(), progress);
    let carried =
        sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM level_carryover"#)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(carried, 0);
}
