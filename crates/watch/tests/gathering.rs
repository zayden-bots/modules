//! Who counts as being at a watch party.

mod app;

use std::sync::Arc;

use contracts::{ContractError, Gathering};
use jellyfin::LibraryItemRow;
use jiff::{Span, Timestamp};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use watch::party::{PartyGuestRow, PartyRow, PartyState};
use watch::{WatchModule, WatchParties};
use zayden_app::parents::{ensure_guild, ensure_user};
use zayden_app::presence::Seat;
use zayden_app::state::AppState;
use zayden_core::{CapabilityBuilder, Module};

const GUILD: GuildId = GuildId::new(1);
const CHANNEL: GenericChannelId = GenericChannelId::new(2);
const VOICE: i64 = 3;
const HOST: u64 = 100;
const GUEST: u64 = 101;
const GUEST_IN_VOICE: u64 = 102;
const LISTENER: u64 = 103;
const BOT: u64 = 104;

/// A party that started `start` minutes from now and lasts an hour.
async fn party(pool: &PgPool, start: i64) -> sqlx::Result<i64> {
    ensure_guild(pool, 1).await?;
    ensure_user(pool, HOST.cast_signed(), "host").await?;

    let item = LibraryItemRow {
        item_id: "item".to_owned(),
        item_type: "Movie".to_owned(),
        name: "Arrival".to_owned(),
        sort_name: "arrival".to_owned(),
        production_year: None,
        tmdb_id: None,
        imdb_id: None,
        tvdb_id: None,
        runtime_ticks: None,
        community_rating: None,
        genres: Vec::new(),
        parent_path: None,
    };
    let starts_at = Timestamp::now() + Span::new().minutes(start);
    let ends_at = starts_at + Span::new().hours(1);

    PartyRow::insert(
        pool,
        GUILD,
        CHANNEL,
        UserId::new(HOST),
        &item,
        "/media",
        false,
        starts_at,
        ends_at,
        ends_at + Span::new().hours(2),
        1,
    )
    .await
}

async fn join(pool: &PgPool, party_id: i64, user: u64) -> sqlx::Result<()> {
    PartyGuestRow::join(pool, party_id, UserId::new(user), "name", "name").await
}

fn sit(app: &Arc<AppState>, user: u64, channel: i64, bot: bool) {
    let seat = Seat { channel, deafened: false, bot };
    app.presence.update(1, user.cast_signed(), Some(seat), Timestamp::now());
}

async fn attendees(
    app: &Arc<AppState>,
    guild: GuildId,
    channel: GenericChannelId,
) -> Result<Option<Vec<u64>>, ContractError> {
    let users = WatchParties.attendees(app, guild, channel).await?;
    Ok(users.map(|users| users.into_iter().map(UserId::get).collect()))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_running_party_counts_its_host_guests_and_voice_channel(pool: PgPool) {
    let id = party(&pool, -10).await.unwrap();
    join(&pool, id, GUEST).await.unwrap();
    join(&pool, id, GUEST_IN_VOICE).await.unwrap();
    let app = app::app(&pool);
    for user in [HOST, GUEST_IN_VOICE, LISTENER] {
        sit(&app, user, VOICE, false);
    }
    sit(&app, BOT, VOICE, true);
    sit(&app, 200, VOICE + 1, false);

    let found = attendees(&app, GUILD, CHANNEL).await.unwrap();

    assert_eq!(found, Some(vec![HOST, GUEST, GUEST_IN_VOICE, LISTENER]));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_host_outside_voice_still_counts(pool: PgPool) {
    party(&pool, -10).await.unwrap();
    let app = app::app(&pool);
    sit(&app, LISTENER, VOICE, false);

    let found = attendees(&app, GUILD, CHANNEL).await.unwrap();

    assert_eq!(found, Some(vec![HOST]));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn there_is_no_gathering_without_a_party_running_here(pool: PgPool) {
    let app = app::app(&pool);
    assert_eq!(attendees(&app, GUILD, CHANNEL).await.unwrap(), None);

    party(&pool, 10).await.unwrap();
    party(&pool, -90).await.unwrap();
    let cancelled = party(&pool, -10).await.unwrap();
    PartyRow::set_state(&pool, cancelled, PartyState::Cancelled).await.unwrap();
    let cleaned = party(&pool, -10).await.unwrap();
    PartyRow::mark_cleaned(&pool, cleaned).await.unwrap();
    assert_eq!(attendees(&app, GUILD, CHANNEL).await.unwrap(), None);

    party(&pool, -10).await.unwrap();
    let elsewhere = attendees(&app, GUILD, GenericChannelId::new(9)).await;
    assert_eq!(elsewhere.unwrap(), None);
    let another = attendees(&app, GuildId::new(9), CHANNEL).await;
    assert_eq!(another.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_module_offers_the_gathering_under_the_jellyfin_switch(pool: PgPool) {
    let mut builder = CapabilityBuilder::new();
    WatchModule::new(None).provide(&mut builder);
    let caps = builder.build(app::app(&pool));

    let modules: Vec<_> = caps
        .offered::<dyn Gathering>()
        .into_iter()
        .map(|(module, _)| module)
        .collect();

    assert_eq!(modules, ["jellyfin"]);
}
