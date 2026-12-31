use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use contracts::profile::Badge;
use contracts::{
    LedgerStats,
    ProfileSection,
    Section,
    SectionCx,
    StatInfo,
    StatRef,
    StatSource,
};
use milestones::badges::{self, BadgesSection, GuildBadge, MAX_BADGES, NewBadge};
use milestones::error::BadgeError;
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use tokio::sync::Barrier;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;
use zayden_app::stats::{self, Bump, StatDef};
use zayden_core::as_u64;

const GUILD: i64 = 10;
const USER: i64 = 100;
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
const OF: StatRef<'static> =
    StatRef { slot: Slot::Zayden, guild: GuildId::new(10), stat: "party.trivia" };
const PIE: StatRef<'static> = StatRef { stat: "arcade.pie", ..OF };

const TRIVIA: StatInfo = StatInfo {
    key: OF.stat,
    label: "Party trivia",
    prefix: "",
    suffix: " points",
    flag: false,
};
static STATS: [StatInfo; 2] =
    [TRIVIA, StatInfo { key: PIE.stat, label: "Pie", ..TRIVIA }];
static GONE: StatInfo = StatInfo { key: "gone.stat", ..TRIVIA };

const fn badge(name: &str, threshold: i64) -> NewBadge<'_> {
    NewBadge {
        guild: GUILD,
        slot: Slot::Zayden,
        stat: &STATS[0],
        threshold,
        name,
        colour: 0x33_66_99,
    }
}

async fn add(pool: &PgPool, new: &NewBadge<'_>) -> Result<i64, BadgeError> {
    let mut conn = pool.acquire().await?;
    badges::add(&mut conn, new, BY).await
}

/// Each call counts.
fn next_key() -> String {
    static KEYS: AtomicU64 = AtomicU64::new(0);
    format!("score:{}", KEYS.fetch_add(1, Ordering::Relaxed))
}

async fn score(pool: &PgPool, stat: &'static str, amount: i64) -> sqlx::Result<()> {
    let bump = Bump { user: USER, stat: StatDef::counter(stat), amount };
    let mut conn = pool.acquire().await?;
    stats::bump(&mut conn, Slot::Zayden, Some(GUILD), &next_key(), &[bump]).await?;
    Ok(())
}

async fn names(pool: &PgPool, guild: i64, slot: Slot) -> sqlx::Result<Vec<String>> {
    let saved = badges::list(pool, guild, slot).await?;
    Ok(saved.into_iter().map(|badge| badge.name).collect())
}

async fn section(
    pool: &PgPool,
    user: i64,
) -> Result<Option<Section>, contracts::ContractError> {
    let stats: [Arc<dyn StatSource>; 1] = [Arc::new(LedgerStats(&STATS))];
    let cx = SectionCx {
        pool,
        slot: OF.slot,
        guild: OF.guild,
        user: UserId::new(as_u64(user)),
        stats: &stats,
    };
    BadgesSection.section(&cx).await
}

fn pill(label: &str) -> Badge {
    Badge { label: label.to_owned(), colour: 0x33_66_99 }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_badge_is_saved_with_a_trimmed_name(pool: PgPool) {
    let id = add(&pool, &badge("  Quiz whiz ", 10)).await.unwrap();

    assert_eq!(badges::list(&pool, GUILD, Slot::Zayden).await.unwrap(), [
        GuildBadge {
            id,
            stat: OF.stat.to_owned(),
            threshold: 10,
            name: "Quiz whiz".to_owned(),
            colour: 0x33_66_99,
        }
    ]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn bad_badges_are_refused(pool: PgPool) {
    let long = "é".repeat(25);
    for name in ["", "   ", "two\nlines", &long] {
        let refused = add(&pool, &badge(name, 1)).await;
        assert!(matches!(refused, Err(BadgeError::Name)), "{name:?}: {refused:?}");
    }
    for colour in [-1, 0x100_0000] {
        let refused = add(&pool, &NewBadge { colour, ..badge("A", 1) }).await;
        assert!(matches!(refused, Err(BadgeError::Colour)), "{refused:?}");
    }
    for threshold in [0, -5] {
        let refused = add(&pool, &badge("A", threshold)).await;
        assert!(matches!(refused, Err(BadgeError::Threshold)), "{refused:?}");
    }
    assert_eq!(names(&pool, GUILD, Slot::Zayden).await.unwrap(), [""; 0]);

    let longest = "é".repeat(24);
    add(&pool, &NewBadge { colour: 0, ..badge(&longest, 1) }).await.unwrap();
    add(&pool, &NewBadge { colour: 0xff_ffff, ..badge("A", 1) }).await.unwrap();
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_yes_or_no_stat_is_saved_with_goal_one(pool: PgPool) {
    let flag = StatInfo { flag: true, ..TRIVIA };

    add(&pool, &NewBadge { stat: &flag, ..badge("Verified", 40) }).await.unwrap();

    let saved = badges::list(&pool, GUILD, Slot::Zayden).await.unwrap();
    assert_eq!(saved[0].threshold, 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn names_are_unique_and_places_limited_per_server_and_bot(pool: PgPool) {
    for n in 1..=MAX_BADGES {
        add(&pool, &badge(&format!("Badge {n}"), n)).await.unwrap();
    }

    let again = add(&pool, &badge(" Badge 1", 99)).await;
    assert!(matches!(again, Err(BadgeError::Exists)), "{again:?}");
    let past = add(&pool, &badge("One more", 1)).await;
    assert!(matches!(past, Err(BadgeError::Full)), "{past:?}");

    add(&pool, &NewBadge { slot: Slot::Maria, ..badge("Badge 1", 1) })
        .await
        .unwrap();
    add(&pool, &NewBadge { guild: 11, ..badge("Badge 1", 1) }).await.unwrap();
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn two_adds_cannot_share_the_last_place(pool: PgPool) {
    for n in 1..MAX_BADGES {
        add(&pool, &badge(&format!("Badge {n}"), n)).await.unwrap();
    }
    let barrier = Barrier::new(2);
    let race = async |name| {
        let mut conn = pool.acquire().await?;
        barrier.wait().await;
        badges::add(&mut conn, &badge(name, 1), BY).await
    };

    let (first, second) = tokio::join!(race("First"), race("Second"));

    assert!(first.is_ok() != second.is_ok(), "{first:?}, {second:?}");
    let refused = first.and(second);
    assert!(matches!(refused, Err(BadgeError::Full)), "{refused:?}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn remove_needs_the_right_server_and_bot(pool: PgPool) {
    let id = add(&pool, &badge("Quiz whiz", 10)).await.unwrap();

    let mut conn = pool.acquire().await.unwrap();

    for (guild, slot) in [(GUILD + 1, Slot::Zayden), (GUILD, Slot::Maria)] {
        let removed =
            badges::remove(&mut conn, guild, slot, id, &STATS, BY).await.unwrap();
        assert!(!removed, "guild {guild}, {slot:?}");
    }
    for removes in [true, false] {
        let removed = badges::remove(&mut conn, GUILD, Slot::Zayden, id, &STATS, BY)
            .await
            .unwrap();
        assert_eq!(removed, removes);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_member_shows_the_highest_badge_of_each_stat(pool: PgPool) {
    let pie =
        |name, threshold| NewBadge { stat: &STATS[1], ..badge(name, threshold) };
    for new in [
        badge("Gold", 20),
        badge("Bronze", 5),
        badge("Silver", 10),
        pie("Baker", 3),
        pie("Chef", 4),
        NewBadge { stat: &GONE, ..badge("Lost", 1) },
        NewBadge { slot: Slot::Maria, ..badge("Other bot", 11) },
        NewBadge { guild: 11, ..badge("Other server", 11) },
    ] {
        add(&pool, &new).await.unwrap();
    }
    assert_eq!(section(&pool, USER).await.unwrap(), None);

    score(&pool, OF.stat, 12).await.unwrap();
    score(&pool, PIE.stat, 3).await.unwrap();

    let shown = section(&pool, USER).await.unwrap().unwrap();
    assert_eq!(shown.badges, [pill("Baker"), pill("Silver")]);
    assert_eq!(section(&pool, USER + 1).await.unwrap(), None);
}
