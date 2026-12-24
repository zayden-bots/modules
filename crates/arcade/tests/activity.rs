use arcade::activity::game_won;
use contracts::{Activity, ActivityEvent, Game};
use serenity::all::{GenericChannelId, GuildId, UserId};
use zayden_app::applications::Slot;

fn won(winner: u64, game_id: u64) -> ActivityEvent {
    game_won(
        GuildId::new(1),
        Slot::Maria,
        UserId::new(winner),
        GenericChannelId::new(3),
        game_id,
    )
}

#[test]
fn the_winner_gets_the_win_where_they_played() {
    let ev = won(10, 812);

    assert_eq!(ev.guild, GuildId::new(1));
    assert_eq!(ev.slot, Slot::Maria);
    assert_eq!(ev.user, UserId::new(10));
    assert_eq!(ev.channel, Some(GenericChannelId::new(3)));
    assert_eq!(ev.kind, Activity::GameWon(Game::Arcade));
    assert!(ev.announce);
}

#[test]
fn a_game_keeps_its_key() {
    assert_eq!(won(10, 812).key, "arcade:812");
    assert_eq!(won(10, 812).key, won(10, 812).key);
    assert_ne!(won(10, 812).key, won(10, 813).key);
}
