#[path = "common/discord.rs"]
mod discord;

use std::sync::Arc;

use contracts::privacy::LEADERBOARDS;
use contracts::{Place, Subject};
use discord::{Call, Discord};
use leaderboard::LeaderboardError;
use leaderboard::names::Names;
use leaderboard::privacy::{Audience, HIDDEN};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::privacy::set;
use zayden_app::restrictions::{Action, NewRestriction, restrict};
use zayden_core::error::Respond;

const SERVER: Place = Place::Server(GuildId::new(10));
const CHANNEL: Place =
    Place::Channel { guild: GuildId::new(10), channel: GenericChannelId::new(700) };
const SHY: UserId = UserId::new(100);
const OPEN: UserId = UserId::new(101);

async fn share(pool: &PgPool, user: UserId, shown: bool) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    let user = user.get().cast_signed();
    set(&mut conn, user, &[(LEADERBOARDS.key, shown)]).await
}

async fn labels(
    names: &Names,
    discord: &Discord,
    pool: &PgPool,
    audience: Audience,
    place: Place,
) -> Vec<Arc<str>> {
    let subjects = [
        Subject::User(SHY),
        Subject::User(OPEN),
        Subject::Channel(GenericChannelId::new(700)),
    ];
    names.label(&discord.http, pool, audience, place, &subjects).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_hidden_member_has_no_name_on_any_board(pool: PgPool) {
    share(&pool, SHY, false).await.unwrap();
    share(&pool, OPEN, true).await.unwrap();
    let discord = Discord::start().await;
    let names = Names::new();

    for place in [SERVER, CHANNEL] {
        let shown = labels(&names, &discord, &pool, Audience::Everyone, place).await;
        assert_eq!(shown, [HIDDEN.into(), "<@101>".into(), "<#700>".into()]);
    }
    assert_eq!(discord.requests(), []);

    let shown =
        labels(&names, &discord, &pool, Audience::Everyone, Place::Global).await;
    assert_eq!(shown, [HIDDEN.into(), "Name 101".into(), "<#700>".into()]);
    let calls: Vec<_> =
        discord.requests().into_iter().map(|(call, _)| call).collect();
    assert_eq!(calls, [Call::User(101)], "a hidden name is never fetched");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_choice_counts_although_the_name_is_cached(pool: PgPool) {
    let discord = Discord::start().await;
    let names = Names::new();
    let first =
        labels(&names, &discord, &pool, Audience::Everyone, Place::Global).await;
    assert_eq!(&*first[0], "Name 100");

    share(&pool, SHY, false).await.unwrap();
    let second =
        labels(&names, &discord, &pool, Audience::Everyone, Place::Global).await;
    assert_eq!(&*second[0], HIDDEN);

    share(&pool, SHY, true).await.unwrap();
    let third =
        labels(&names, &discord, &pool, Audience::Everyone, Place::Global).await;
    assert_eq!(&*third[0], "Name 100");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_the_reader_sees_their_own_hidden_name(pool: PgPool) {
    share(&pool, SHY, false).await.unwrap();
    share(&pool, OPEN, false).await.unwrap();
    let discord = Discord::start().await;

    let shown =
        labels(&Names::new(), &discord, &pool, Audience::Only(SHY), SERVER).await;

    assert_eq!(shown[..2], ["<@100>".into(), HIDDEN.into()]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unreadable_choices_hide_every_member(pool: PgPool) {
    let discord = Discord::start().await;
    pool.close().await;

    for place in [SERVER, Place::Global] {
        let shown =
            labels(&Names::new(), &discord, &pool, Audience::Everyone, place).await;
        assert_eq!(shown, [HIDDEN.into(), HIDDEN.into(), "<#700>".into()]);
    }
    assert_eq!(discord.requests(), []);

    let own = Audience::of(&pool, SERVER, SHY, SHY).await.unwrap();
    assert_eq!(own, Audience::Only(SHY));
    let other = Audience::of(&pool, SERVER, OPEN, SHY).await;
    assert!(matches!(other, Err(LeaderboardError::Contract(_))), "{other:?}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn others_cannot_look_a_hidden_member_up(pool: PgPool) {
    let ask =
        async |viewer, target| Audience::of(&pool, SERVER, viewer, target).await;
    assert_eq!(ask(OPEN, SHY).await.unwrap(), Audience::Everyone);
    assert_eq!(ask(SHY, SHY).await.unwrap(), Audience::Everyone);

    share(&pool, SHY, false).await.unwrap();

    let refused = ask(OPEN, SHY).await.unwrap_err();
    assert!(matches!(refused, LeaderboardError::Hidden), "{refused:?}");
    assert_eq!(
        refused.user_message().as_deref(),
        Some("Their place on leaderboards is hidden.")
    );
    assert_eq!(ask(SHY, SHY).await.unwrap(), Audience::Only(SHY));
    assert_eq!(ask(SHY, OPEN).await.unwrap(), Audience::Everyone);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_restricted_member_is_hidden_in_that_server(pool: PgPool) {
    const ELSEWHERE: Place = Place::Server(GuildId::new(11));
    let mut conn = pool.acquire().await.unwrap();
    restrict(&mut conn, &NewRestriction {
        guild: 10,
        user: 100,
        action: Action::Leaderboard,
        by: 9,
        reason: None,
        until: None,
    })
    .await
    .unwrap();
    let discord = Discord::start().await;
    let names = Names::new();

    for (place, expected) in
        [(SERVER, HIDDEN), (CHANNEL, HIDDEN), (ELSEWHERE, "<@100>")]
    {
        let shown = labels(&names, &discord, &pool, Audience::Everyone, place).await;
        assert_eq!(shown[..2], [expected.into(), "<@101>".into()], "{place:?}");
    }
    let shown =
        labels(&names, &discord, &pool, Audience::Everyone, Place::Global).await;
    assert_eq!(&*shown[0], "Name 100");

    let refused = Audience::of(&pool, SERVER, OPEN, SHY).await;
    assert!(matches!(refused, Err(LeaderboardError::Hidden)), "{refused:?}");
    let own = Audience::of(&pool, SERVER, SHY, SHY).await.unwrap();
    assert_eq!(own, Audience::Only(SHY));
    let elsewhere = Audience::of(&pool, ELSEWHERE, OPEN, SHY).await.unwrap();
    assert_eq!(elsewhere, Audience::Everyone);
}
