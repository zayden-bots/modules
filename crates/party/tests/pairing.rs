mod caps;

use std::sync::Arc;

use async_trait::async_trait;
use contracts::{ContractError, Kinship, Relation};
use party::pairing::{Pairing, pairing};
use serenity::all::{GuildId, UserId};
use sqlx::{PgConnection, PgPool};
use zayden_core::CapabilityBuilder;

const GUILD: GuildId = GuildId::new(1);

/// `None` fails every read.
struct Family(Option<Relation>);

#[async_trait]
impl Kinship for Family {
    async fn relation(
        &self,
        _conn: &mut PgConnection,
        _guild: GuildId,
        _a: UserId,
        _b: UserId,
    ) -> Result<Relation, ContractError> {
        self.0.ok_or(ContractError::InvalidAmount(0))
    }

    async fn partners(
        &self,
        _conn: &mut PgConnection,
        _guild: GuildId,
        _user: UserId,
    ) -> Result<Vec<UserId>, ContractError> {
        Ok(Vec::new())
    }
}

async fn ship(pool: &PgPool, relation: Option<Relation>, a: u64, b: u64) -> Pairing {
    let mut builder = CapabilityBuilder::new();
    builder.offer::<dyn Kinship>("family", Arc::new(Family(relation)));
    let caps = builder.build(caps::app(pool));
    pairing(&caps, pool, GUILD, UserId::new(a), UserId::new(b)).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn relatives_and_blocked_members_get_the_same_refusal(pool: PgPool) {
    let blocked = ship(&pool, Some(Relation::Blocked), 1, 2).await;
    let related = ship(&pool, Some(Relation::ParentChild), 1, 2).await;

    assert!(blocked.refusal().is_some());
    assert_eq!(blocked.refusal(), related.refusal());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn partners_and_strangers_are_shipped(pool: PgPool) {
    let partners = ship(&pool, Some(Relation::Partners), 1, 2).await;
    let strangers = ship(&pool, Some(Relation::None), 1, 2).await;

    assert_eq!(partners, Pairing::Partners);
    assert_eq!(strangers, Pairing::Open);
    assert_eq!(partners.refusal(), None);
    assert_eq!(strangers.refusal(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_unreadable_relation_is_refused_with_try_again(pool: PgPool) {
    let refusal = ship(&pool, None, 1, 2).await.refusal().unwrap();
    assert!(refusal.contains("Try again"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn switching_the_module_off_does_not_lift_a_refusal(pool: PgPool) {
    sqlx::query!("INSERT INTO guilds (id) VALUES (1)").execute(&pool).await.unwrap();
    sqlx::query!(
        "INSERT INTO guild_slot_modules (guild_id, slot, module, enabled)
        VALUES (1, 'zayden', 'family', FALSE)"
    )
    .execute(&pool)
    .await
    .unwrap();

    let blocked = ship(&pool, Some(Relation::Blocked), 1, 2).await;
    assert_eq!(blocked, Pairing::Refused);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn nobody_to_ask_leaves_shipping_as_it_was(pool: PgPool) {
    let (a, b) = (UserId::new(1), UserId::new(2));
    let without = pairing(&caps::caps(&pool), &pool, GUILD, a, b).await;

    assert_eq!(without, Pairing::Open);
    assert_eq!(ship(&pool, None, 1, 1).await, Pairing::Open);
}
