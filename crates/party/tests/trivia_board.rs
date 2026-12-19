use jiff::Timestamp;
use party::Trivia;
use party::trivia::{Question, leaderboard, store};
use sqlx::PgPool;
use zayden_app::applications::Slot;

const GUILD: i64 = 1;
const APP: i64 = 2;
const SLOT: Slot = Slot::Zayden;

const JAN_01: Timestamp = Timestamp::constant(1_735_689_600, 0);
const JAN_20: Timestamp = Timestamp::constant(1_737_331_200, 0);
const JAN_27: Timestamp = Timestamp::constant(1_737_936_000, 0);
const FEB_01: Timestamp = Timestamp::constant(1_738_368_000, 0);
const FUTURE: Timestamp = Timestamp::constant(1_893_456_000, 0);

async fn round_id(pool: &PgPool, round_no: i32) -> party::Result<i64> {
    let session = store::create_session(pool, GUILD, SLOT, APP, 3, 4, 30).await?;
    let question = Question {
        prompt_id: None,
        body: "q".to_owned(),
        format: Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned()],
            answer: 0,
        },
    };
    let round = store::start_round(pool, session, round_no, &question, FUTURE)
        .await?
        .ok_or(party::PartyError::NotFound)?;
    store::claim_reveal(pool, round.id).await?;
    Ok(round.id)
}

async fn correct(
    pool: &PgPool,
    round_id: i64,
    user_id: i64,
    graded_at: &str,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO party_trivia_answers
            (round_id, guild_id, slot, user_id, choice, verdict,
            graded_by, graded_at)
        VALUES ($1, $2, $3, $4, 0, 'correct', 'auto', $5::text::timestamptz)",
        round_id,
        GUILD,
        SLOT.as_str(),
        user_id,
        graded_at
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn windows_filter_by_graded_at(pool: PgPool) {
    let old = round_id(&pool, 1).await.unwrap();
    let recent = round_id(&pool, 2).await.unwrap();
    correct(&pool, old, 10, "2025-01-05T12:00:00Z").await.unwrap();
    correct(&pool, old, 11, "2025-01-20T12:00:00Z").await.unwrap();
    correct(&pool, recent, 10, "2025-01-21T12:00:00Z").await.unwrap();

    let all = leaderboard::page(&pool, GUILD, SLOT, None, None, 0).await.unwrap();
    assert_eq!(all.entries.len(), 2);
    assert_eq!((all.entries[0].user_id, all.entries[0].points), (10, 2));
    assert_eq!(all.entries[0].rank, 1);

    let month = leaderboard::page(&pool, GUILD, SLOT, Some(JAN_01), Some(FEB_01), 0)
        .await
        .unwrap();
    assert_eq!(month.entries.len(), 2);

    let week = leaderboard::page(&pool, GUILD, SLOT, Some(JAN_20), Some(JAN_27), 0)
        .await
        .unwrap();
    let scores: Vec<_> =
        week.entries.iter().map(|e| (e.user_id, e.points)).collect();
    assert_eq!(scores, vec![(11, 1), (10, 1)]);

    let top = leaderboard::top(&pool, GUILD, SLOT, JAN_20, JAN_27).await.unwrap();
    assert_eq!(top, Some(11));
    assert_eq!(leaderboard::points(&pool, GUILD, SLOT, 10).await.unwrap(), 2);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unrevealed_rounds_do_not_count(pool: PgPool) {
    let session =
        store::create_session(&pool, GUILD, SLOT, APP, 3, 4, 30).await.unwrap();
    let question = Question {
        prompt_id: None,
        body: "q".to_owned(),
        format: Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned()],
            answer: 0,
        },
    };
    let round = store::start_round(&pool, session, 1, &question, FUTURE)
        .await
        .unwrap()
        .unwrap();
    correct(&pool, round.id, 10, "2025-01-05T12:00:00Z").await.unwrap();

    assert_eq!(leaderboard::points(&pool, GUILD, SLOT, 10).await.unwrap(), 0);
    let page = leaderboard::page(&pool, GUILD, SLOT, None, None, 0).await.unwrap();
    assert_eq!(page.entries, Vec::new());

    store::claim_reveal(&pool, round.id).await.unwrap();
    assert_eq!(leaderboard::points(&pool, GUILD, SLOT, 10).await.unwrap(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn ties_go_to_the_earlier_finisher(pool: PgPool) {
    let round = round_id(&pool, 1).await.unwrap();
    correct(&pool, round, 20, "2025-01-02T00:00:00Z").await.unwrap();
    correct(&pool, round, 10, "2025-01-03T00:00:00Z").await.unwrap();

    let page = leaderboard::page(&pool, GUILD, SLOT, None, None, 0).await.unwrap();
    let users: Vec<_> = page.entries.iter().map(|e| e.user_id).collect();
    assert_eq!(users, vec![20, 10]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn has_next_with_eleven_users(pool: PgPool) {
    let round = round_id(&pool, 1).await.unwrap();
    for user in 1..=11 {
        correct(&pool, round, user, "2025-01-02T00:00:00Z").await.unwrap();
    }

    let first = leaderboard::page(&pool, GUILD, SLOT, None, None, 0).await.unwrap();
    assert_eq!(first.entries.len(), 10);
    assert!(first.has_next);

    let second = leaderboard::page(&pool, GUILD, SLOT, None, None, 1).await.unwrap();
    assert_eq!(second.entries.len(), 1);
    assert_eq!(second.entries[0].rank, 11);
    assert!(!second.has_next);
}
