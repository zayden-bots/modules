use contracts::{Activity, Game};
use jellyfin::games::{GUESS, NewRound, RoundRow};
use jiff::Timestamp;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::parents::ensure_guild;

const GUILD: GuildId = GuildId::new(1);
const CHANNEL: GenericChannelId = GenericChannelId::new(2);
const WINNER: UserId = UserId::new(3);

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_won_round_is_a_game_win_in_its_channel(pool: PgPool) {
    ensure_guild(&pool, 1).await.unwrap();
    let id = NewRound {
        application_id: 1,
        guild_id: GUILD,
        channel_id: CHANNEL,
        started_by: WINNER,
        started_by_name: "winner",
        game: GUESS,
        kind: "text",
        answer: "Arrival",
        reveal_image_url: None,
    }
    .open(&pool)
    .await
    .unwrap();
    let round = RoundRow::get(&pool, id).await.unwrap().unwrap();
    let at = Timestamp::now();

    let event = round.won(Slot::Maria, WINNER, at);

    assert_eq!(event.key, format!("jellyfin:{id}"));
    assert_eq!(event.kind, Activity::GameWon(Game::Jellyfin));
    assert_eq!((event.guild, event.user, event.slot), (GUILD, WINNER, Slot::Maria));
    assert_eq!((event.channel, event.announce, event.at), (Some(CHANNEL), true, at));
}
