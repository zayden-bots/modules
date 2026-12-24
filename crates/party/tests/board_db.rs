mod caps;

use contracts::{
    BoardDef,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    ContractError,
    Entry,
    Place,
    ScopeKind,
    StatSource,
    Subject,
    Unit,
};
use jiff::civil::date;
use jiff::{SignedDuration, Timestamp};
use party::trivia::store::NewSession;
use party::trivia::{Grader, Question, Response, store};
use party::{PARTY_BOARDS, PartyModule, Rating, Trivia};
use serenity::all::{GenericChannelId, GuildId, UserId};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{CapabilityBuilder, Module, as_i64};

const HOME: GuildId = GuildId::new(1);
const AWAY: GuildId = GuildId::new(2);
const HOST: i64 = 999_999;
const PERIODS: [BoardPeriod; 3] =
    [BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month];

fn board() -> Option<&'static BoardDef> {
    PARTY_BOARDS.boards().first()
}

const fn query(board: &'static BoardDef, period: BoardPeriod) -> BoardQuery {
    BoardQuery {
        slot: Slot::Zayden,
        board,
        place: Place::Server(HOME),
        period,
        start: None,
        page: 1,
    }
}

/// A round every one of `users` answers correctly, scored when `revealed`.
async fn round(
    pool: &PgPool,
    guild: GuildId,
    slot: Slot,
    users: &[i64],
    revealed: bool,
) -> party::Result<usize> {
    let guild = as_i64(guild.get());
    let new = NewSession {
        guild_id: guild,
        slot,
        application_id: 2,
        channel_id: 3,
        host_id: HOST,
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
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    let round = store::start_round(pool, session, 1, &question, deadline)
        .await?
        .ok_or(party::PartyError::NotFound)?;
    for &user in users {
        store::answer(pool, &round, user, &Response::Choice(0), Timestamp::now())
            .await?;
    }
    let verdicts: Vec<_> = users.iter().map(|&user| (user, true)).collect();
    store::set_verdicts(pool, round.id, Grader::Auto, &verdicts).await?;
    if revealed {
        store::claim_reveal(pool, round.id).await?;
    }
    let scored = store::score_round(pool, &caps::caps(pool), round.id).await?;
    Ok(scored.len())
}

/// A scored round in `HOME`.
async fn home_round(pool: &PgPool, users: &[i64]) -> party::Result<usize> {
    round(pool, HOME, Slot::Zayden, users, true).await
}

async fn entries(
    pool: &PgPool,
    mut q: BoardQuery,
) -> Result<Vec<Entry>, ContractError> {
    let mut entries = Vec::new();
    loop {
        let page = PARTY_BOARDS.page(pool, &q).await?;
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
    let group = PARTY_BOARDS.group();
    assert_eq!(
        (group.name, group.description, group.option),
        ("trivia", "Who knows the most.", "board")
    );

    assert_eq!(PARTY_BOARDS.boards().len(), 1);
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
    assert_eq!(trivia.periods, PERIODS);
    assert_eq!(trivia.note, None);
    assert_eq!(trivia.empty, "No points yet.");
    assert!(trivia.ranks_users);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_module_offers_its_boards_and_stats(pool: PgPool) {
    let mut builder = CapabilityBuilder::new();
    PartyModule::new(Rating::Teen).provide(&mut builder);
    let caps = builder.build(caps::app(&pool));

    let offered: Vec<_> = caps
        .offered::<dyn BoardProvider>()
        .into_iter()
        .map(|(module, provider)| (module, provider.group().name))
        .collect();
    assert_eq!(offered, [("party", "trivia")]);

    let sources = caps.offered::<dyn StatSource>();
    let (module, source) = sources.first().unwrap();
    assert_eq!(*module, "party");
    let described: Vec<_> = source
        .stats()
        .iter()
        .map(|stat| (stat.key, stat.label, stat.describe(2)))
        .collect();
    assert_eq!(described, [(
        "party.trivia",
        "Trivia",
        "2 correct trivia answers".to_owned()
    )]);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_page_looks_ahead_one_row(pool: PgPool) {
    let ten: Vec<i64> = (1..=10).collect();
    home_round(&pool, &ten).await.unwrap();

    let q = query(board().unwrap(), BoardPeriod::All);
    let page = PARTY_BOARDS.page(&pool, &q).await.unwrap();
    assert_eq!((page.entries.len(), page.has_next), (10, false));

    home_round(&pool, &[11]).await.unwrap();

    let first = PARTY_BOARDS.page(&pool, &q).await.unwrap();
    assert_eq!((first.entries.len(), first.has_next), (10, true));
    let second =
        PARTY_BOARDS.page(&pool, &BoardQuery { page: 2, ..q }).await.unwrap();
    assert_eq!((second.entries.len(), second.has_next), (1, false));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn orders_by_points_then_who_got_there_first_then_user(pool: PgPool) {
    for users in [&[10][..], &[30], &[40, 20], &[10]] {
        home_round(&pool, users).await.unwrap();
    }

    let q = query(board().unwrap(), BoardPeriod::All);
    let page = PARTY_BOARDS.page(&pool, &q).await.unwrap();

    assert_eq!(scores(&page.entries), [(10, 2), (30, 1), (20, 1), (40, 1)]);
    assert!(page.entries.iter().all(|entry| entry.extra.is_empty() && !entry.live));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn weeks_and_months_hold_their_own_scores(pool: PgPool) {
    home_round(&pool, &[1, 2]).await.unwrap();
    home_round(&pool, &[2]).await.unwrap();
    let all = query(board().unwrap(), BoardPeriod::All);

    for period in [BoardPeriod::Week, BoardPeriod::Month] {
        let running = BoardQuery { period, ..all };
        let found = scores(&entries(&pool, running).await.unwrap());
        assert_eq!(found, [(2, 2), (1, 1)], "{period:?}");

        let closed = BoardQuery { start: Some(date(2000, 1, 3)), ..running };
        assert_eq!(entries(&pool, closed).await.unwrap(), [], "{period:?}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn guilds_slots_and_unrevealed_rounds_are_left_out(pool: PgPool) {
    home_round(&pool, &[1]).await.unwrap();
    round(&pool, AWAY, Slot::Zayden, &[2], true).await.unwrap();
    round(&pool, HOME, Slot::Maria, &[3], true).await.unwrap();
    assert_eq!(round(&pool, HOME, Slot::Zayden, &[4], false).await.unwrap(), 0);
    let q = query(board().unwrap(), BoardPeriod::All);

    assert_eq!(scores(&entries(&pool, q).await.unwrap()), [(1, 1)]);
    for user in [2, 3, 4] {
        let rank = PARTY_BOARDS.rank_of(&pool, &q, UserId::new(user)).await;
        assert_eq!(rank.unwrap(), None, "{user}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn rank_equals_the_position_on_the_page(pool: PgPool) {
    // Each round ties its players on both points and time.
    let everyone: Vec<i64> = (1..=23).collect();
    let fourths: Vec<i64> = (1..=23).filter(|user| user % 4 == 0).collect();
    home_round(&pool, &everyone).await.unwrap();
    home_round(&pool, &fourths).await.unwrap();
    for user in [21, 3] {
        home_round(&pool, &[user]).await.unwrap();
    }

    for period in PERIODS {
        let q = query(board().unwrap(), period);
        let found = scores(&entries(&pool, q).await.unwrap());
        assert_eq!(found.len(), 23);
        for ((user, _), position) in found.into_iter().zip(1..) {
            let rank = PARTY_BOARDS.rank_of(&pool, &q, UserId::new(user)).await;
            assert_eq!(rank.unwrap(), Some(position), "{user}");
        }
        let absent = PARTY_BOARDS.rank_of(&pool, &q, UserId::new(999)).await;
        assert_eq!(absent.unwrap(), None);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_server_boards_are_supported(pool: PgPool) {
    let trivia = board().unwrap();
    let channel = Place::Channel { guild: HOME, channel: GenericChannelId::new(3) };
    let all = query(trivia, BoardPeriod::All);

    for q in [
        BoardQuery { place: Place::Global, ..all },
        BoardQuery { place: channel, ..all },
        BoardQuery { start: Some(date(2000, 1, 3)), ..all },
    ] {
        assert!(matches!(
            PARTY_BOARDS.page(&pool, &q).await,
            Err(ContractError::UnsupportedQuery("party.trivia"))
        ));
        assert!(matches!(
            PARTY_BOARDS.rank_of(&pool, &q, UserId::new(1)).await,
            Err(ContractError::UnsupportedQuery("party.trivia"))
        ));
    }
}
