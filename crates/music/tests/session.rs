//! Ending a session when the bot is disconnected from voice.

use std::sync::Arc;

use jiff::Timestamp;
use music::MusicManager;
use music::voice::{channel_of, end_lost_session, get_call, humans};
use serenity::all::{ChannelId, GenericChannelId, GuildId, UserId};
use songbird::Songbird;
use zayden_app::presence::{Presence, Seat};
use zayden_core::as_i64;

const GUILD: GuildId = GuildId::new(1);
const BOT: UserId = UserId::new(100);
const MEMBER: UserId = UserId::new(10);
const OTHER_BOT: UserId = UserId::new(101);
const CHANNEL: ChannelId = ChannelId::new(50);
const ELSEWHERE: ChannelId = ChannelId::new(51);
const TEXT: GenericChannelId = GenericChannelId::new(60);

fn songbird() -> Arc<Songbird> {
    let songbird = Songbird::serenity();
    songbird.initialise_client_data(1, BOT);
    songbird
}

fn sit(presence: &Presence, user: UserId, channel: ChannelId, bot: bool) {
    presence.update(
        as_i64(GUILD.get()),
        as_i64(user.get()),
        Some(Seat { channel: as_i64(channel.get()), deafened: false, bot }),
        Timestamp::now(),
    );
}

#[tokio::test]
async fn a_lost_connection_clears_the_player_and_the_call() {
    let (songbird, music) = (songbird(), MusicManager::new());
    let _ = songbird.get_or_insert(GUILD);
    let player = music.get_or_create_player(GUILD, TEXT, 100);

    end_lost_session(&songbird, &music, GUILD).await.unwrap();

    assert!(music.get(GUILD).is_none());
    assert!(get_call(&songbird, GUILD).is_none());
    assert!(!music.is_current(GUILD, &player));
}

#[tokio::test]
async fn a_session_that_is_starting_again_is_left_alone() {
    let (songbird, music) = (songbird(), MusicManager::new());
    let call = songbird.get_or_insert(GUILD);
    let player = music.get_or_create_player(GUILD, TEXT, 100);
    let joining = call.lock().await.join(CHANNEL).await.unwrap();

    end_lost_session(&songbird, &music, GUILD).await.unwrap();

    assert!(music.is_current(GUILD, &player));
    assert!(get_call(&songbird, GUILD).is_some());
    drop(joining);
}

#[tokio::test]
async fn a_player_without_a_call_is_cleared_without_an_error() {
    let (songbird, music) = (songbird(), MusicManager::new());
    let _ = music.get_or_create_player(GUILD, TEXT, 100);

    end_lost_session(&songbird, &music, GUILD).await.unwrap();
    end_lost_session(&songbird, &music, GUILD).await.unwrap();

    assert!(music.get(GUILD).is_none());
}

#[tokio::test]
async fn ending_waits_for_a_session_that_is_being_set_up() {
    let (songbird, music) = (songbird(), MusicManager::new());
    let call = songbird.get_or_insert(GUILD);
    let player = music.get_or_create_player(GUILD, TEXT, 100);
    let setup = music.lock_session(GUILD).await;

    let start = async {
        tokio::task::yield_now().await;
        let joining = call.lock().await.join(CHANNEL).await.unwrap();
        drop(setup);
        // Keeps the join pending for as long as the test looks at it.
        Some(joining)
    };

    let (ended, joining) =
        tokio::join!(end_lost_session(&songbird, &music, GUILD), start);
    ended.unwrap();

    assert!(music.is_current(GUILD, &player));
    drop(joining);
}

#[tokio::test]
async fn a_new_session_does_not_adopt_the_old_player() {
    let music = MusicManager::new();
    let old = music.get_or_create_player(GUILD, TEXT, 100);
    let _ = music.remove(GUILD);
    let new = music.get_or_create_player(GUILD, TEXT, 100);

    assert!(!music.is_current(GUILD, &old));
    assert!(music.is_current(GUILD, &new));
}

#[test]
fn listeners_are_the_people_in_the_bots_channel() {
    let presence = Presence::new();
    sit(&presence, BOT, CHANNEL, true);
    sit(&presence, OTHER_BOT, CHANNEL, true);
    sit(&presence, MEMBER, CHANNEL, false);
    assert!(humans(&presence, GUILD, CHANNEL).contains(&MEMBER));
    assert_eq!(humans(&presence, GUILD, CHANNEL).len(), 1);

    sit(&presence, BOT, ELSEWHERE, true);
    assert_eq!(channel_of(&presence, GUILD, BOT), Some(ELSEWHERE));
    assert!(humans(&presence, GUILD, ELSEWHERE).is_empty());
}
