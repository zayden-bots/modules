use contracts::{Activity, ActivityEvent, Game};
use jiff::Timestamp;
use serenity::all::{GenericChannelId, GuildId, UserId};
use zayden_app::applications::Slot;

/// `game_id` names one game, which at most one member wins.
#[must_use]
pub fn game_won(
    guild: GuildId,
    slot: Slot,
    winner: UserId,
    channel: GenericChannelId,
    game_id: u64,
) -> ActivityEvent {
    ActivityEvent {
        guild,
        slot,
        user: winner,
        at: Timestamp::now(),
        key: format!("arcade:{game_id}"),
        channel: Some(channel),
        announce: true,
        kind: Activity::GameWon(Game::Arcade),
    }
}
