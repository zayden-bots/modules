use contracts::privacy::{
    DIRECT_MESSAGES,
    LEADERBOARDS,
    allowed,
    is_allowed,
    named_on_boards,
};
use contracts::{PrivacyFeature, PrivacyGroup};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::privacy::set;
use zayden_app::restrictions::{Action, NewRestriction, restrict};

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

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_restriction_hides_a_name_in_its_own_server_only(pool: PgPool) {
    const C: UserId = UserId::new(12);
    let mut conn = pool.acquire().await.unwrap();
    set(&mut conn, 10, &[(LEADERBOARDS.key, false)]).await.unwrap();
    for (user, action) in [(11, Action::Leaderboard), (12, Action::Xp)] {
        restrict(&mut conn, &NewRestriction {
            guild: 1,
            user,
            action,
            by: 9,
            reason: None,
            until: None,
        })
        .await
        .unwrap();
    }

    for (guild, expected) in
        [(Some(1), vec![C]), (Some(2), vec![B, C]), (None, vec![B, C])]
    {
        let guild = guild.map(GuildId::new);
        let named = named_on_boards(&pool, guild, &[A, B, C]).await.unwrap();
        assert_eq!(named, expected.into_iter().collect(), "{guild:?}");
    }
}
