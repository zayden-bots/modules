use std::path::PathBuf;
use std::sync::Arc;

use contracts::{
    BoardDef,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    ScopeKind,
    Subject,
    Unit,
};
use jiff::{SignedDuration, Timestamp};
use party::trivia::{Period, Question, store};
use party::{PartyBoards, PartyModule, Rating, Trivia};
use secrecy::SecretString;
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::config::BotConfig;
use zayden_app::state::AppState;
use zayden_core::{CapabilityBuilder, Module, as_i64};

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const LONG_AGO: &str = "2000-01-05T12:00:00Z";

fn config() -> BotConfig {
    BotConfig {
        discord_token: SecretString::from("test-bot-token"),
        bungie_api_key: None,
        ai_provider_key: None,
        google_api_key: None,
        discord_client_secret: None,
        spotify: None,
        ai_api_endpoint: String::new(),
        ai_model: String::new(),
        ai_model_structured: String::new(),
        ai_model_pro: String::new(),
        bot_owner: 0,
        zayden_guild: 0,
        llamad2_guild: 0,
        zayden_id: 0,
        maria_id: None,
        auto_leave: false,
        error_log_webhook: None,
        normal_log_webhook: None,
        cf_proxy_url: None,
        deadlock_api_key: None,
        youtube_cookies: None,
        palworld_paldex_url: None,
        palworld_palcalc_url: None,
        palworld_save_dir: None,
        palworld_uploads_dir: PathBuf::new(),
        pelican: None,
        jellyfin: None,
        hosting: None,
        redirect_uri: String::new(),
        dashboard_url: String::new(),
        bind_addr: String::new(),
        invite_url: None,
        upgrade_url: None,
        kofi_verification_token: None,
        patreon: None,
        youtube: None,
        discord_sku_pro: None,
        discord_sku_ultra: None,
        radio_stations: Arc::from(Vec::new()),
    }
}

fn board() -> Option<&'static BoardDef> {
    PartyBoards.boards().first()
}

const fn query(board: &'static BoardDef, period: BoardPeriod) -> BoardQuery {
    BoardQuery {
        slot: Slot::Zayden,
        board,
        place: Place::Server(HOME),
        period,
        page: 1,
    }
}

async fn round_id(
    pool: &PgPool,
    guild: GuildId,
    slot: Slot,
    revealed: bool,
) -> party::Result<i64> {
    let session =
        store::create_session(pool, as_i64(guild.get()), slot, 2, 3, 4, 30).await?;
    let question = Question {
        prompt_id: None,
        body: "q".to_owned(),
        format: Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned()],
            answer: 0,
        },
    };
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let round = store::start_round(pool, session, 1, &question, deadline)
        .await?
        .ok_or(party::PartyError::NotFound)?;
    if revealed {
        store::claim_reveal(pool, round.id).await?;
    }
    Ok(round.id)
}

async fn correct(
    pool: &PgPool,
    round: i64,
    user: i64,
    graded_at: &str,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO party_trivia_answers
            (round_id, guild_id, slot, user_id, choice, verdict,
            graded_by, graded_at)
        SELECT r.id, s.guild_id, s.slot, $2, 0, 'correct', 'auto',
            $3::text::timestamptz
        FROM party_trivia_rounds r
        JOIN party_trivia_sessions s ON s.id = r.session_id
        WHERE r.id = $1",
        round,
        user,
        graded_at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// `users` single-point players, graded so that later ids finished later.
async fn seed_players(pool: &PgPool, users: i64) -> party::Result<()> {
    let round = round_id(pool, HOME, Slot::Zayden, true).await?;
    for user in 1..=users {
        let graded = format!("2000-01-05T12:00:{user:02}Z");
        correct(pool, round, user, &graded).await?;
    }
    Ok(())
}

async fn entries(
    pool: &PgPool,
    mut q: BoardQuery,
) -> Result<Vec<Entry>, ContractError> {
    let mut entries = Vec::new();
    loop {
        let page = PartyBoards.page(pool, &q).await?;
        entries.extend(page.entries);
        if !page.has_next {
            return Ok(entries);
        }
        q.page += 1;
    }
}

fn scores(entries: &[Entry]) -> Vec<(u64, i64)> {
    entries
        .iter()
        .filter_map(|entry| {
            if let Subject::User(user) = entry.subject {
                Some((user.get(), entry.value))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn board_follows_the_contract() {
    let group = PartyBoards.group();
    assert_eq!(
        (group.name, group.description, group.option),
        ("trivia", "Who knows the most.", "board")
    );

    assert_eq!(PartyBoards.boards().len(), 1);
    let trivia = board().unwrap();
    assert_eq!(
        (trivia.key, trivia.choice, trivia.label, trivia.emoji),
        ("party.trivia", "trivia", "Trivia", "🧠")
    );
    assert_eq!(trivia.value_label, "Correct answers");
    assert_eq!(trivia.prefix, "");
    assert_eq!(trivia.unit, Unit::Text("pts"));
    assert_eq!(trivia.extra, [""; 0]);
    assert_eq!(trivia.scopes, [ScopeKind::Server]);
    assert_eq!(trivia.periods, [
        BoardPeriod::All,
        BoardPeriod::Week,
        BoardPeriod::Month
    ]);
    assert_eq!(trivia.note, None);
    assert_eq!(trivia.empty, "No points yet.");
    assert!(trivia.ranks_users);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_module_offers_its_boards(pool: PgPool) {
    let mut builder = CapabilityBuilder::new();
    PartyModule::new(Rating::Teen).provide(&mut builder);
    let caps = builder.build(Arc::new(AppState::new(pool, &config())));

    let offered: Vec<_> = caps
        .offered::<dyn BoardProvider>()
        .into_iter()
        .map(|(module, provider)| (module, provider.group().name))
        .collect();
    assert_eq!(offered, [("party", "trivia")]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_page_looks_ahead_one_row(pool: PgPool) {
    let trivia = board().unwrap();
    seed_players(&pool, 10).await.unwrap();

    let q = query(trivia, BoardPeriod::All);
    let page = PartyBoards.page(&pool, &q).await.unwrap();
    assert_eq!((page.entries.len(), page.has_next), (10, false));

    let round = round_id(&pool, HOME, Slot::Zayden, true).await.unwrap();
    correct(&pool, round, 11, LONG_AGO).await.unwrap();

    let first = PartyBoards.page(&pool, &q).await.unwrap();
    assert_eq!((first.entries.len(), first.has_next), (10, true));
    let second =
        PartyBoards.page(&pool, &BoardQuery { page: 2, ..q }).await.unwrap();
    assert_eq!((second.entries.len(), second.has_next), (1, false));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn orders_by_points_then_finish_time_then_user(pool: PgPool) {
    let first = round_id(&pool, HOME, Slot::Zayden, true).await.unwrap();
    let second = round_id(&pool, HOME, Slot::Zayden, true).await.unwrap();
    correct(&pool, first, 10, "2000-01-02T00:00:00Z").await.unwrap();
    correct(&pool, second, 10, "2000-01-09T00:00:00Z").await.unwrap();
    correct(&pool, first, 30, "2000-01-03T00:00:00Z").await.unwrap();
    correct(&pool, first, 40, "2000-01-04T00:00:00Z").await.unwrap();
    correct(&pool, first, 20, "2000-01-04T00:00:00Z").await.unwrap();

    let q = query(board().unwrap(), BoardPeriod::All);
    let page = PartyBoards.page(&pool, &q).await.unwrap();

    assert_eq!(scores(&page.entries), [(10, 2), (30, 1), (20, 1), (40, 1)]);
    assert!(page.entries.iter().all(|entry| entry.extra.is_empty() && !entry.live));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn periods_start_where_trivia_periods_do(pool: PgPool) {
    let round = round_id(&pool, HOME, Slot::Zayden, true).await.unwrap();
    let now = Timestamp::now();
    let month = Period::Month.current_start(now).unwrap();
    let week = Period::Week.current_start(now).unwrap();
    for (user, graded) in [(1, LONG_AGO.to_owned()), (2, month.to_string())] {
        correct(&pool, round, user, &graded).await.unwrap();
    }
    correct(&pool, round, 3, &week.to_string()).await.unwrap();
    let trivia = board().unwrap();

    for (period, start) in [
        (BoardPeriod::All, None),
        (BoardPeriod::Week, Some(week)),
        (BoardPeriod::Month, Some(month)),
    ] {
        let q = query(trivia, period);
        let found = scores(&entries(&pool, q).await.unwrap());
        for (user, graded) in [(1, None), (2, Some(month)), (3, Some(week))] {
            let inside =
                start.is_none_or(|start| graded.is_some_and(|g| g >= start));
            let listed = found.iter().any(|(listed, _)| *listed == user);
            assert_eq!(listed, inside, "{period:?} {user}");
            let rank =
                PartyBoards.rank_of(&pool, &q, UserId::new(user)).await.unwrap();
            assert_eq!(rank.is_some(), inside, "{period:?} {user}");
        }
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn guilds_slots_and_unrevealed_rounds_are_left_out(pool: PgPool) {
    let home = round_id(&pool, HOME, Slot::Zayden, true).await.unwrap();
    let away = round_id(&pool, AWAY, Slot::Zayden, true).await.unwrap();
    let maria = round_id(&pool, HOME, Slot::Maria, true).await.unwrap();
    let open = round_id(&pool, HOME, Slot::Zayden, false).await.unwrap();
    for (round, user) in [(home, 1), (away, 2), (maria, 3), (open, 4)] {
        correct(&pool, round, user, LONG_AGO).await.unwrap();
    }
    let q = query(board().unwrap(), BoardPeriod::All);

    assert_eq!(scores(&entries(&pool, q).await.unwrap()), [(1, 1)]);
    for user in [2, 3, 4] {
        let rank = PartyBoards.rank_of(&pool, &q, UserId::new(user)).await;
        assert_eq!(rank.unwrap(), None, "{user}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rank_equals_the_position_on_the_page(pool: PgPool) {
    let zayden = Slot::Zayden;
    let first = round_id(&pool, HOME, zayden, true).await.unwrap();
    let second = round_id(&pool, HOME, zayden, true).await.unwrap();
    // Points and finish times repeat, so many players tie.
    for user in 1..=23 {
        let graded = format!("2000-01-05T12:00:0{}Z", user % 3);
        correct(&pool, first, user, &graded).await.unwrap();
        if user % 4 == 0 {
            correct(&pool, second, user, &graded).await.unwrap();
        }
    }
    let q = query(board().unwrap(), BoardPeriod::All);

    let found = scores(&entries(&pool, q).await.unwrap());
    assert_eq!(found.len(), 23);
    for ((user, _), position) in found.into_iter().zip(1..) {
        let rank = PartyBoards.rank_of(&pool, &q, UserId::new(user)).await;
        assert_eq!(rank.unwrap(), Some(position), "{user}");
    }
    let absent = PartyBoards.rank_of(&pool, &q, UserId::new(999)).await;
    assert_eq!(absent.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_server_boards_are_supported(pool: PgPool) {
    let trivia = board().unwrap();
    let channel = Place::Channel { guild: HOME, channel: GenericChannelId::new(3) };

    for place in [Place::Global, channel] {
        let q = BoardQuery { place, ..query(trivia, BoardPeriod::All) };
        assert!(matches!(
            PartyBoards.page(&pool, &q).await,
            Err(ContractError::UnsupportedQuery("party.trivia"))
        ));
        assert!(matches!(
            PartyBoards.rank_of(&pool, &q, UserId::new(1)).await,
            Err(ContractError::UnsupportedQuery("party.trivia"))
        ));
    }
}
