mod caps;

use contracts::{BoardPeriod, BoardProvider, BoardQuery, Place, Subject};
use jiff::Timestamp;
use party::settings::{self, PartySettings};
use party::trivia::store::NewSession;
use party::trivia::{Question, store};
use party::{PARTY_BOARDS, PromptKind, Trivia};
use serenity::all::{GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::as_u64;

const GUILD: i64 = 1;
const DEFAULT_APP: i64 = 100;
const CUSTOM_APP: i64 = 200;
const MARIA_APP: i64 = 300;
const FUTURE: Timestamp = Timestamp::constant(1_893_456_000, 0);

async fn seed_defaults(pool: &PgPool) -> party::Result<()> {
    sqlx::query!(
        "INSERT INTO applications (application_id, slot, kind, bot_user_id, name)
        VALUES (100, 'zayden', 'default', 100, 'z'), (300, 'maria', 'default', 300, 'm')"
    )
    .execute(pool)
    .await?;
    sqlx::query!("INSERT INTO guilds (id) VALUES ($1)", GUILD).execute(pool).await?;
    Ok(())
}

async fn seed_custom_serving(pool: &PgPool) -> party::Result<()> {
    sqlx::query!(
        "INSERT INTO applications
            (application_id, slot, kind, bot_user_id, name, public_key,
            token_ct, token_nonce, key_id, registered_by)
        VALUES (200, 'zayden', 'custom', 200, 'custom', 'pk', '\\x01', '\\x02', 1, 1)"
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO application_guilds (guild_id, slot, application_id, attached_by)
        VALUES ($1, 'zayden', 200, 1)",
        GUILD
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO guild_presence (guild_id, application_id) VALUES ($1, 200)",
        GUILD
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO entitlements (provider, external_id, scope_type, scope_id, tier) VALUES ('test', 'e1', 'guild', $1, 'ultra')",
        GUILD
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn disable_party(pool: &PgPool, slot: Slot) -> party::Result<()> {
    sqlx::query!(
        "INSERT INTO guild_slot_modules (guild_id, slot, module, enabled)
        VALUES ($1, $2, 'party', FALSE)",
        GUILD,
        slot.as_str()
    )
    .execute(pool)
    .await?;
    Ok(())
}

const fn qotd_settings(slot: Slot) -> PartySettings {
    let mut row = PartySettings::empty(GUILD, slot);
    row.qotd_channel_id = Some(10);
    row.qotd_hour_utc = Some(5);
    row
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn custom_app_reads_settings_written_by_default_app(pool: PgPool) {
    seed_defaults(&pool).await.unwrap();
    seed_custom_serving(&pool).await.unwrap();

    let mut row = qotd_settings(Slot::Zayden);
    row.disabled_kinds = vec![PromptKind::Dare];
    settings::upsert(&pool, &row).await.unwrap();

    let got = settings::get(&pool, GUILD, Slot::Zayden).await.unwrap();
    assert_eq!(got, row);
    let other = settings::get(&pool, GUILD, Slot::Maria).await.unwrap();
    assert_eq!(other, PartySettings::empty(GUILD, Slot::Maria));

    let listed = settings::list_qotd(&pool, Slot::Zayden, CUSTOM_APP).await.unwrap();
    assert_eq!(listed, vec![row]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn qotd_selector_skips_non_serving_app(pool: PgPool) {
    seed_defaults(&pool).await.unwrap();
    seed_custom_serving(&pool).await.unwrap();
    settings::upsert(&pool, &qotd_settings(Slot::Zayden)).await.unwrap();

    let default =
        settings::list_qotd(&pool, Slot::Zayden, DEFAULT_APP).await.unwrap();
    assert_eq!(default.len(), 0);
    let custom = settings::list_qotd(&pool, Slot::Zayden, CUSTOM_APP).await.unwrap();
    assert_eq!(custom.len(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn qotd_selector_skips_guild_with_party_disabled(pool: PgPool) {
    seed_defaults(&pool).await.unwrap();
    settings::upsert(&pool, &qotd_settings(Slot::Zayden)).await.unwrap();
    assert_eq!(
        settings::list_qotd(&pool, Slot::Zayden, DEFAULT_APP).await.unwrap().len(),
        1
    );

    disable_party(&pool, Slot::Zayden).await.unwrap();
    let got = settings::list_qotd(&pool, Slot::Zayden, DEFAULT_APP).await.unwrap();
    assert_eq!(got.len(), 0);
}

async fn answered_round(
    pool: &PgPool,
    slot: Slot,
    app: i64,
    user: i64,
) -> party::Result<i64> {
    let new = NewSession {
        guild_id: GUILD,
        slot,
        application_id: app,
        channel_id: 3,
        host_id: 4,
        reveal_secs: 30,
        source: "party",
    };
    let session = store::create_session(pool, new).await?;
    let question = Question {
        prompt_id: None,
        source_key: None,
        body: "q".to_owned(),
        format: Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned()],
            answer: 0,
        },
    };
    let round = store::start_round(pool, session, 1, &question, FUTURE)
        .await?
        .ok_or(party::PartyError::NotFound)?;
    store::claim_reveal(pool, round.id).await?;
    sqlx::query!(
        "INSERT INTO party_trivia_answers
            (round_id, guild_id, slot, user_id, choice, verdict, graded_by, graded_at)
        VALUES ($1, $2, $3, $4, 0, 'correct', 'auto', now())",
        round.id,
        GUILD,
        slot.as_str(),
        user
    )
    .execute(pool)
    .await?;
    Ok(round.id)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn scores_are_isolated_by_slot(pool: PgPool) {
    seed_defaults(&pool).await.unwrap();
    let caps = caps::caps(&pool);
    for (slot, app, user) in
        [(Slot::Zayden, DEFAULT_APP, 10), (Slot::Maria, MARIA_APP, 11)]
    {
        let round = answered_round(&pool, slot, app, user).await.unwrap();
        assert_eq!(store::score_round(&pool, &caps, round).await.unwrap(), [user]);
    }

    let board = PARTY_BOARDS.boards().first().unwrap();
    for (slot, user) in [(Slot::Zayden, 10), (Slot::Maria, 11)] {
        let query = BoardQuery {
            slot,
            board,
            place: Place::Server(GuildId::new(as_u64(GUILD))),
            period: BoardPeriod::All,
            start: None,
            page: 1,
        };
        let page = PARTY_BOARDS.page(&pool, &query).await.unwrap();
        let listed: Vec<_> =
            page.entries.iter().map(|entry| entry.subject).collect();
        assert_eq!(listed, [Subject::User(UserId::new(user))]);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn review_selector_skips_non_serving_app(pool: PgPool) {
    seed_defaults(&pool).await.unwrap();
    seed_custom_serving(&pool).await.unwrap();
    answered_round(&pool, Slot::Zayden, CUSTOM_APP, 10).await.unwrap();

    let rounds = store::rounds_awaiting_review(&pool, Slot::Zayden, DEFAULT_APP)
        .await
        .unwrap();
    assert_eq!(rounds.len(), 0);
}
