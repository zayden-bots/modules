use jiff::civil::date;
use party::settings::{self, PartySettings};
use party::trivia::Period;
use party::trivia::config::{self, Tier};
use party::trivia::roles::{self, Claim, Holder, StaleChampion};
use party::{PartyError, TriviaSettings};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const GUILD: i64 = 1;
const SLOT: Slot = Slot::Zayden;

async fn guild(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!("INSERT INTO guilds (id) VALUES ($1)", GUILD).execute(pool).await?;
    Ok(())
}

#[test]
fn tier_for_boundaries() {
    let tiers = [Tier { points: 5, role_id: 1 }, Tier { points: 20, role_id: 2 }];
    assert_eq!(roles::tier_for(4, &tiers), None);
    assert_eq!(roles::tier_for(5, &tiers), Some(tiers[0]));
    assert_eq!(roles::tier_for(19, &tiers), Some(tiers[0]));
    assert_eq!(roles::tier_for(20, &tiers), Some(tiers[1]));
    assert_eq!(roles::tier_for(500, &tiers), Some(tiers[1]));
    assert_eq!(roles::tier_for(5, &[]), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn claim_champion_is_idempotent_per_period(pool: PgPool) {
    guild(&pool).await.unwrap();
    let week = date(2025, 1, 6);

    let first = roles::claim_champion(&pool, GUILD, SLOT, Period::Week, week, 55)
        .await
        .unwrap();
    assert_eq!(
        first,
        Some(Claim {
            previous_start: None,
            holder: Holder { user_id: None, role_id: None },
        })
    );

    let again = roles::claim_champion(&pool, GUILD, SLOT, Period::Week, week, 55)
        .await
        .unwrap();
    assert_eq!(again, None);

    roles::set_champion(&pool, GUILD, SLOT, Period::Week, Some(9), Some(55))
        .await
        .unwrap();
    let next = roles::claim_champion(
        &pool,
        GUILD,
        SLOT,
        Period::Week,
        date(2025, 1, 13),
        56,
    )
    .await
    .unwrap();
    assert_eq!(
        next,
        Some(Claim {
            previous_start: Some(week),
            holder: Holder { user_id: Some(9), role_id: Some(55) },
        })
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn release_champion_allows_a_new_claim(pool: PgPool) {
    guild(&pool).await.unwrap();
    let week = date(2025, 1, 6);
    let next_week = date(2025, 1, 13);

    let first = roles::claim_champion(&pool, GUILD, SLOT, Period::Week, week, 55)
        .await
        .unwrap()
        .unwrap();
    roles::release_champion(&pool, GUILD, SLOT, Period::Week, first.previous_start)
        .await
        .unwrap();
    let retried = roles::claim_champion(&pool, GUILD, SLOT, Period::Week, week, 55)
        .await
        .unwrap();
    assert!(retried.is_some());

    let second =
        roles::claim_champion(&pool, GUILD, SLOT, Period::Week, next_week, 55)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(second.previous_start, Some(week));
    roles::release_champion(&pool, GUILD, SLOT, Period::Week, second.previous_start)
        .await
        .unwrap();
    let blocked = roles::claim_champion(&pool, GUILD, SLOT, Period::Week, week, 55)
        .await
        .unwrap();
    assert_eq!(blocked, None);
    let retried =
        roles::claim_champion(&pool, GUILD, SLOT, Period::Week, next_week, 55)
            .await
            .unwrap();
    assert!(retried.is_some());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn stale_champions_lists_a_cleared_period_role(pool: PgPool) {
    guild(&pool).await.unwrap();
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES (2, 'zayden', 'default', 2, 'z')"
    )
    .execute(&pool)
    .await
    .unwrap();
    roles::claim_champion(&pool, GUILD, SLOT, Period::Week, date(2025, 1, 6), 55)
        .await
        .unwrap();
    roles::set_champion(&pool, GUILD, SLOT, Period::Week, Some(9), Some(55))
        .await
        .unwrap();

    let stale = roles::stale_champions(&pool, SLOT, 2).await.unwrap();
    assert_eq!(stale, vec![StaleChampion {
        guild_id: GUILD,
        period: Period::Week,
        user_id: 9,
        role_id: 55,
        current_role_id: None,
    }]);

    let settings =
        TriviaSettings { weekly_role_id: Some(55), ..TriviaSettings::default() };
    config::save(&pool, GUILD, SLOT, &settings).await.unwrap();
    assert_eq!(roles::stale_champions(&pool, SLOT, 2).await.unwrap(), Vec::new());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn trivia_roles_are_validated(pool: PgPool) {
    let everyone =
        config::add_tier(&pool, GUILD, SLOT, Tier { points: 5, role_id: GUILD })
            .await;
    assert!(matches!(everyone, Err(PartyError::InvalidRole)));

    let shared = TriviaSettings {
        weekly_role_id: Some(7),
        monthly_role_id: Some(7),
        ..TriviaSettings::default()
    };
    let overlap = config::save(&pool, GUILD, SLOT, &shared).await;
    assert!(matches!(overlap, Err(PartyError::RoleOverlap)));

    config::add_tier(&pool, GUILD, SLOT, Tier { points: 5, role_id: 100 })
        .await
        .unwrap();
    let with_tier =
        TriviaSettings { weekly_role_id: Some(100), ..TriviaSettings::default() };
    let overlap = config::save(&pool, GUILD, SLOT, &with_tier).await;
    assert!(matches!(overlap, Err(PartyError::RoleOverlap)));

    let weekly =
        TriviaSettings { weekly_role_id: Some(7), ..TriviaSettings::default() };
    config::save(&pool, GUILD, SLOT, &weekly).await.unwrap();
    let tier_vs_period =
        config::add_tier(&pool, GUILD, SLOT, Tier { points: 6, role_id: 7 }).await;
    assert!(matches!(tier_vs_period, Err(PartyError::RoleOverlap)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn review_correct_defaults_off_and_round_trips(pool: PgPool) {
    let default = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert!(!default.trivia.review_correct);

    let on = TriviaSettings { review_correct: true, ..TriviaSettings::default() };
    config::save(&pool, GUILD, SLOT, &on).await.unwrap();
    let saved = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert!(saved.trivia.review_correct);

    let mut upserted = PartySettings::empty(GUILD, SLOT);
    upserted.trivia.review_correct = true;
    settings::upsert(&pool, &upserted).await.unwrap();
    let read = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert!(read.trivia.review_correct);

    upserted.trivia.review_correct = false;
    settings::upsert(&pool, &upserted).await.unwrap();
    let read = settings::get(&pool, GUILD, SLOT).await.unwrap();
    assert!(!read.trivia.review_correct);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn claim_champion_rejects_all_time(pool: PgPool) {
    guild(&pool).await.unwrap();
    let result =
        roles::claim_champion(&pool, GUILD, SLOT, Period::All, date(2025, 1, 6), 55)
            .await;
    assert!(matches!(result, Err(PartyError::UnknownValue { .. })));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn eleventh_tier_is_rejected(pool: PgPool) {
    for points in 1..=10 {
        config::add_tier(&pool, GUILD, SLOT, Tier {
            points,
            role_id: i64::from(points) + 100,
        })
        .await
        .unwrap();
    }

    let extra =
        config::add_tier(&pool, GUILD, SLOT, Tier { points: 11, role_id: 999 })
            .await;
    assert!(matches!(extra, Err(PartyError::TooManyTiers)));

    config::add_tier(&pool, GUILD, SLOT, Tier { points: 5, role_id: 998 })
        .await
        .unwrap();
    let tiers = config::tiers(&pool, GUILD, SLOT).await.unwrap();
    assert_eq!(tiers.len(), 10);
    assert_eq!(tiers[4], Tier { points: 5, role_id: 998 });
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn tier_role_cannot_be_reused(pool: PgPool) {
    config::add_tier(&pool, GUILD, SLOT, Tier { points: 5, role_id: 100 })
        .await
        .unwrap();
    let taken =
        config::add_tier(&pool, GUILD, SLOT, Tier { points: 6, role_id: 100 }).await;
    assert!(matches!(taken, Err(PartyError::TierRoleTaken)));
}
