//! The watch streak on a profile card.

use contracts::profile::Field;
use contracts::{ContractError, ProfileSection, Section, SectionCx};
use jellyfin::section::INFO;
use jellyfin::{JellyfinLinkRow, JellyfinSection};
use jiff::{Span, ZonedDateTime};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const USER: UserId = UserId::new(5);

async fn section(pool: &PgPool) -> Result<Option<Section>, ContractError> {
    let cx = SectionCx {
        pool,
        slot: Slot::Zayden,
        guild: GuildId::new(1),
        user: USER,
        stats: &[],
    };
    JellyfinSection.section(&cx).await
}

#[expect(
    trivial_casts,
    reason = "not a cast: `as T` is sqlx's bind-param type-override syntax, required because DATE has no built-in jiff mapping"
)]
async fn watched_days_ago(pool: &PgPool, ago: i64) -> sqlx::Result<()> {
    let day = ZonedDateTime::now().date() - Span::new().days(ago);

    sqlx::query!(
        "INSERT INTO jellyfin_playback_daily (jellyfin_user_id, day, seconds, items)
         VALUES ('jf', $1, 60, 1)",
        jiff_sqlx::Date::from(day) as jiff_sqlx::Date
    )
    .execute(pool)
    .await
    .map(|_| ())
}

#[test]
fn it_is_private_until_chosen() {
    assert_eq!(INFO.feature.key, "profile.jellyfin");
    assert_eq!(INFO.order, 80);
    assert!(!INFO.feature.default);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn it_shows_the_current_and_longest_streak(pool: PgPool) {
    assert_eq!(section(&pool).await.unwrap(), None, "no link");

    JellyfinLinkRow::insert(&pool, USER, "name", "jf", "name").await.unwrap();
    assert_eq!(section(&pool).await.unwrap(), None, "nothing watched");

    for ago in [0, 10, 11, 12] {
        watched_days_ago(&pool, ago).await.unwrap();
    }

    let fields = section(&pool).await.unwrap().unwrap().fields;
    assert_eq!(fields, [
        Field { label: "Current streak", value: "1 day".to_owned() },
        Field { label: "Longest streak", value: "3 days".to_owned() },
    ]);
}
