use contracts::privacy::{DIRECT_MESSAGES, allowed, is_allowed};
use contracts::{PrivacyFeature, PrivacyGroup};
use serenity::all::UserId;
use sqlx::PgPool;
use zayden_app::privacy::set;

static OPT_IN: PrivacyFeature = PrivacyFeature {
    key: "test.opt_in",
    label: "Opt in",
    description: "Off until chosen.",
    group: PrivacyGroup::Other,
    default: false,
};

const A: UserId = UserId::new(10);
const B: UserId = UserId::new(11);

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn choices_override_defaults_both_ways(pool: PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    set(&mut conn, 10, &[(DIRECT_MESSAGES.key, false), (OPT_IN.key, true)])
        .await
        .unwrap();

    let messages = allowed(&pool, &DIRECT_MESSAGES, &[A, B]).await.unwrap();
    assert_eq!(messages.into_iter().collect::<Vec<_>>(), [B]);

    let opted_in = allowed(&pool, &OPT_IN, &[A, B]).await.unwrap();
    assert_eq!(opted_in.into_iter().collect::<Vec<_>>(), [A]);
    assert!(!is_allowed(&pool, &OPT_IN, B).await.unwrap());
}
