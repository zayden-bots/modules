use contracts::{StatRef, StatSource};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use verify::{VERIFIED, VerifyStats};
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;
use zayden_app::role_grants::{self, RuleRef, Source};

const GUILD: i64 = 10;
const ROLE: i64 = 500;
const OF: StatRef<'static> = StatRef {
    slot: Slot::Zayden,
    guild: GuildId::new(GUILD.cast_unsigned()),
    stat: VERIFIED.key,
};
const RULE: RuleRef<'static> = RuleRef {
    guild: GUILD,
    slot: Slot::Zayden,
    source: Source::Verify,
    rule: "verified",
};

async fn grant(
    pool: &PgPool,
    rule: RuleRef<'_>,
    role: i64,
    users: &[i64],
) -> sqlx::Result<()> {
    ensure_guild(pool, rule.guild).await?;
    let mut conn = pool.acquire().await?;
    role_grants::add(&mut conn, rule, role, users).await?;
    Ok(())
}

fn verified(users: &[u64]) -> Vec<(UserId, i64)> {
    users.iter().map(|user| (UserId::new(*user), 1)).collect()
}

/// Grants that say nothing about verification with this bot in this server.
async fn unrelated(pool: &PgPool, user: i64) -> sqlx::Result<()> {
    for rule in [
        RuleRef { guild: GUILD + 1, ..RULE },
        RuleRef { slot: Slot::Maria, ..RULE },
        RuleRef { source: Source::Reaction, ..RULE },
        RuleRef { rule: "other", ..RULE },
    ] {
        grant(pool, rule, ROLE, &[user]).await?;
    }
    Ok(())
}

#[test]
fn the_label_says_it_all() {
    assert_eq!(VerifyStats.stats(), [VERIFIED]);
    assert_eq!(VERIFIED.describe(1), "Verified");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_value_is_one_with_a_verification_grant(pool: PgPool) {
    grant(&pool, RULE, ROLE, &[1]).await.unwrap();
    unrelated(&pool, 2).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    for (user, value) in [(1, 1), (2, 0), (3, 0)] {
        let found = VerifyStats.value(&mut conn, OF, UserId::new(user)).await;
        assert_eq!(found.unwrap(), value, "user {user}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn verified_members_are_paged_by_id(pool: PgPool) {
    grant(&pool, RULE, ROLE, &[5, 1, 3, 4]).await.unwrap();
    // The server picked another role later.
    grant(&pool, RULE, ROLE + 1, &[3]).await.unwrap();
    unrelated(&pool, 2).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();

    for (min, after, limit, users) in [
        (1, 0, 3, [1, 3, 4].as_slice()),
        (1, 4, 3, &[5]),
        (1, 5, 3, &[]),
        (2, 0, 3, &[]),
    ] {
        let page = VerifyStats.at_least(&mut conn, OF, min, after, limit).await;
        assert_eq!(page.unwrap(), verified(users), "min {min}, after {after}");
    }
}
