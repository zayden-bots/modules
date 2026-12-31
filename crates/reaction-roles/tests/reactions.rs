mod fake;

use fake::{ABOVE_BOT, Change, LOW, ME};
use reaction_roles::{ReactionRole, ReactionRoleReaction};
use serde_json::{Value, json};
use serenity::all::{GenericChannelId, GuildId, MessageId, Reaction, RoleId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::mod_log::Editor;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
const USER: u64 = 1;
const CHANNEL: u64 = 20;
const MESSAGE: u64 = 30;
const EMOJI: &str = "\u{2705}";

async fn mapped(pool: &PgPool, guild: u64, role: u64) -> sqlx::Result<()> {
    ReactionRole::create(
        pool,
        GuildId::new(guild),
        GenericChannelId::new(CHANNEL),
        MessageId::new(MESSAGE),
        RoleId::new(role),
        EMOJI,
        BY,
    )
    .await?;
    Ok(())
}

/// A gateway reaction; only an added one carries the member.
fn reaction(
    guild: u64,
    user: u64,
    member_roles: Option<&[u64]>,
) -> serde_json::Result<Reaction> {
    let member: Option<Value> = member_roles.map(|roles| {
        json!({
            "user": { "id": user.to_string(), "username": "member", "avatar": null },
            "roles": roles.iter().map(u64::to_string).collect::<Vec<_>>(),
            "joined_at": "2025-01-01T00:00:00Z",
            "deaf": false,
            "mute": false,
            "flags": 0
        })
    });
    serde_json::from_value(json!({
        "user_id": user.to_string(),
        "channel_id": CHANNEL.to_string(),
        "message_id": MESSAGE.to_string(),
        "guild_id": guild.to_string(),
        "member": member,
        "emoji": { "id": null, "name": EMOJI },
        "burst": false,
        "type": 0
    }))
}

/// Every grant as `(user, source, rule)`.
async fn grants(pool: &PgPool) -> sqlx::Result<Vec<(i64, String, String)>> {
    let rows = sqlx::query!("SELECT user_id, source, rule FROM role_grants")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|row| (row.user_id, row.source, row.rule)).collect())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn reacting_gives_the_role_and_taking_it_back_removes_it(pool: PgPool) {
    let guild = 301;
    let discord = fake::setup(&pool, guild).await;
    discord.member(USER, &[]);
    mapped(&pool, guild, LOW).await.unwrap();

    let added = reaction(guild, USER, Some(&[])).unwrap();
    ReactionRoleReaction::reaction_add(&discord.http, &added, &pool, ME)
        .await
        .unwrap();

    assert_eq!(discord.changes(), [Change::Add(USER, LOW)]);
    assert_eq!(grants(&pool).await.unwrap(), [(
        1,
        "reaction".to_owned(),
        format!("{MESSAGE}:{EMOJI}")
    )]);

    let removed = reaction(guild, USER, None).unwrap();
    ReactionRoleReaction::reaction_remove(&discord.http, &removed, &pool, ME)
        .await
        .unwrap();

    assert_eq!(discord.changes(), [Change::Remove(USER, LOW)]);
    assert_eq!(grants(&pool).await.unwrap(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_role_the_member_already_had_stays(pool: PgPool) {
    let guild = 302;
    let discord = fake::setup(&pool, guild).await;
    mapped(&pool, guild, LOW).await.unwrap();

    let added = reaction(guild, USER, Some(&[LOW])).unwrap();
    ReactionRoleReaction::reaction_add(&discord.http, &added, &pool, ME)
        .await
        .unwrap();
    let removed = reaction(guild, USER, None).unwrap();
    ReactionRoleReaction::reaction_remove(&discord.http, &removed, &pool, ME)
        .await
        .unwrap();

    assert_eq!(discord.changes(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_bots_own_reaction_is_ignored(pool: PgPool) {
    let guild = 303;
    let discord = fake::setup(&pool, guild).await;
    mapped(&pool, guild, LOW).await.unwrap();

    let removed = reaction(guild, ME.user_id.get(), None).unwrap();
    ReactionRoleReaction::reaction_remove(&discord.http, &removed, &pool, ME)
        .await
        .unwrap();

    assert_eq!(discord.changes(), []);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_refused_role_is_not_an_error(pool: PgPool) {
    let guild = 304;
    let discord = fake::setup(&pool, guild).await;
    mapped(&pool, guild, ABOVE_BOT).await.unwrap();

    let added = reaction(guild, USER, Some(&[])).unwrap();
    ReactionRoleReaction::reaction_add(&discord.http, &added, &pool, ME)
        .await
        .unwrap();

    assert_eq!(discord.changes(), []);
    assert_eq!(grants(&pool).await.unwrap(), []);
}
