mod app;
mod caps;

use contracts::{Activity, ActivityEvent, Game};
use jellyfin::games::{GUESS, NewRound, Play, RoundRow, ScoreRow};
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

async fn register_app(pool: &PgPool) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES (7001, 'zayden', 'default', 7001, 'zayden')"
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn queued(pool: &PgPool) -> sqlx::Result<Vec<ActivityEvent>> {
    let payloads = sqlx::query_scalar!(
        "SELECT payload FROM scheduled_tasks WHERE kind = 'activity' ORDER BY id"
    )
    .fetch_all(pool)
    .await?;
    payloads
        .into_iter()
        .map(|payload| {
            serde_json::from_value(payload)
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))
        })
        .collect()
}

/// All-time values by stat.
async fn stats(pool: &PgPool) -> sqlx::Result<Vec<(String, i64)>> {
    let rows = sqlx::query!(
        "SELECT stat, value FROM stat_values WHERE period = 'all' ORDER BY stat"
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| (row.stat, row.value)).collect())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_right_guess_is_counted_and_queued_once(pool: PgPool) {
    register_app(&pool).await.unwrap();
    ensure_guild(&pool, 1).await.unwrap();
    let id = NewRound {
        application_id: 7001,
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
    let won = round.won(Slot::Zayden, WINNER, Timestamp::now());
    let caps = caps::caps(&pool);
    let play = Play {
        slot: Slot::Zayden,
        guild: GUILD,
        user: WINNER,
        game: GUESS,
        correct: true,
        key: "jellyfin:9001",
    };

    for _ in 0..2 {
        ScoreRow::record(&pool, &caps, play, Some(&won)).await.unwrap();
    }

    let once = [
        ("jellyfin.guess", 10),
        ("jellyfin.guess.correct", 1),
        ("jellyfin.guess.played", 1),
    ]
    .map(|(stat, value)| (stat.to_owned(), value));
    assert_eq!(stats(&pool).await.unwrap(), once);
    assert_eq!(queued(&pool).await.unwrap(), [won]);
}
