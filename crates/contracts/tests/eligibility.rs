use contracts::eligibility::{RewardRules, eligible_at, newest_eligible};
use jiff::{SignedDuration, Timestamp};
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const DAY: SignedDuration = SignedDuration::from_hours(24);
const BY: Editor = Editor { user: 5, slot: Slot::Zayden };

fn account_created(at: Timestamp) -> UserId {
    let id = (at.as_millisecond() - 1_420_070_400_000) << 22;
    UserId::new(id.cast_unsigned())
}

#[test]
fn default_rules_match_the_global_ones() {
    let now = Timestamp::constant(1_798_000_000, 0);
    let user = account_created(now);
    let rules = RewardRules::default();
    assert_eq!(rules.newest_eligible(now), newest_eligible(now));
    assert_eq!(rules.eligible_at(user), eligible_at(user));
}

#[test]
fn a_server_can_set_its_own_ages() {
    let now = Timestamp::constant(1_798_000_000, 0);
    let rules = RewardRules { min_account_days: 30, min_member_days: 2 };
    let user = account_created(now - DAY * 10);
    assert!(!rules.accepts_account(user, now));
    assert!(rules.accepts_account(user, now + DAY * 20));
    assert!(!rules.accepts_member(now - DAY, now));
    assert!(rules.accepts_member(now - DAY * 2, now));

    let open = RewardRules { min_account_days: 0, min_member_days: 0 };
    assert!(open.accepts_account(account_created(now), now));
    assert!(open.accepts_member(now, now));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rules_are_saved_per_server(pool: PgPool) {
    sqlx::query!("INSERT INTO guilds (id) VALUES (1), (2)")
        .execute(&pool)
        .await
        .unwrap();
    let rules = RewardRules { min_account_days: 14, min_member_days: 3 };
    let mut conn = pool.acquire().await.unwrap();
    RewardRules::default().save(&mut conn, 1, BY).await.unwrap();
    rules.save(&mut conn, 1, BY).await.unwrap();

    assert_eq!(RewardRules::load(&pool, 1).await.unwrap(), rules);
    assert_eq!(RewardRules::load(&pool, 2).await.unwrap(), RewardRules::default());
}
