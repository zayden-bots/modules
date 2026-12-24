mod caps;

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use contracts::trivia::{Ask, QuestionFormat, SourceInfo, SourcedQuestion};
use contracts::{ContractError, QuestionSource};
use jiff::{SignedDuration, Timestamp};
use party::trivia::source::{self, Origin};
use party::trivia::store::{self, NewSession};
use party::trivia::{Question, Response};
use party::{PartyError, RoundError, Trivia};
use serenity::all::{GuildId, Http};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_core::{Capabilities, CapabilityBuilder};

const GUILD: GuildId = GuildId::new(1);

static FILMS: SourceInfo = SourceInfo { key: "films", label: "Movies and shows" };
static GAMES: SourceInfo = SourceInfo { key: "games", label: "Old games" };

enum Reply {
    Question(SourcedQuestion),
    Nothing,
    Broken,
}

struct Fake {
    info: &'static SourceInfo,
    reply: Reply,
    recent: Mutex<Vec<String>>,
}

impl Fake {
    fn new(info: &'static SourceInfo, reply: Reply) -> Arc<Self> {
        Arc::new(Self { info, reply, recent: Mutex::default() })
    }
}

#[async_trait]
impl QuestionSource for Fake {
    fn info(&self) -> &'static SourceInfo {
        self.info
    }

    async fn question(
        &self,
        ask: &Ask<'_>,
    ) -> Result<Option<SourcedQuestion>, ContractError> {
        *self.recent.lock().unwrap_or_else(PoisonError::into_inner) =
            ask.recent.to_vec();
        match &self.reply {
            Reply::Question(question) => Ok(Some(question.clone())),
            Reply::Nothing => Ok(None),
            Reply::Broken => Err(ContractError::InvalidAmount(0)),
        }
    }
}

fn caps_with(pool: &PgPool, sources: &[(&'static str, &Arc<Fake>)]) -> Capabilities {
    let mut builder = CapabilityBuilder::new();
    for (module, source) in sources {
        builder.offer::<dyn QuestionSource>(module, Arc::<Fake>::clone(source));
    }
    builder.build(caps::app(pool))
}

fn choice(choices: &[&str], answer: usize) -> SourcedQuestion {
    SourcedQuestion {
        key: "year:1".to_owned(),
        body: "When did **It** come out?".to_owned(),
        format: QuestionFormat::Choice {
            choices: choices.iter().map(|&choice| choice.to_owned()).collect(),
            answer,
        },
    }
}

fn open(accepted: &[&str]) -> SourcedQuestion {
    SourcedQuestion {
        format: QuestionFormat::Open {
            accepted: accepted.iter().map(|&text| text.to_owned()).collect(),
        },
        ..choice(&[], 0)
    }
}

async fn switch_off(pool: &PgPool, module: &str) -> sqlx::Result<()> {
    sqlx::query!("INSERT INTO guilds (id) VALUES (1) ON CONFLICT DO NOTHING")
        .execute(pool)
        .await?;
    sqlx::query!(
        "INSERT INTO guild_slot_modules (guild_id, slot, module, enabled)
        VALUES (1, 'zayden', $1, FALSE)",
        module
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn suggested(caps: &Capabilities, typed: &str) -> Vec<&'static str> {
    source::suggest(caps, GUILD, Slot::Zayden, typed)
        .await
        .into_iter()
        .map(|info| info.key)
        .collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn suggestions_list_party_and_every_enabled_source(pool: PgPool) {
    let films = Fake::new(&FILMS, Reply::Nothing);
    let games = Fake::new(&GAMES, Reply::Nothing);
    switch_off(&pool, "games").await.unwrap();
    let on = caps_with(&pool, &[("films", &films)]);
    let one_off = caps_with(&pool, &[("films", &films), ("games", &games)]);

    assert_eq!(suggested(&caps::caps(&pool), "").await, ["party"]);
    assert_eq!(suggested(&on, "").await, ["party", "films"]);
    assert_eq!(suggested(&one_off, "").await, ["party", "films"]);
    assert_eq!(suggested(&on, " MOVIES").await, ["films"]);
    assert_eq!(suggested(&on, "zzz").await, Vec::<&str>::new());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_unknown_or_switched_off_source_is_refused_alike(pool: PgPool) {
    let films = Fake::new(&FILMS, Reply::Nothing);
    let games = Fake::new(&GAMES, Reply::Nothing);
    switch_off(&pool, "games").await.unwrap();
    let caps = caps_with(&pool, &[("films", &films), ("games", &games)]);
    let find = |key| source::find(&caps, GUILD, Slot::Zayden, key);

    assert!(matches!(find("party").await, Ok(Origin::Party)));
    assert_eq!(find("films").await.unwrap().key(), "films");
    for key in ["games", "nope", ""] {
        assert!(
            matches!(
                find(key).await,
                Err(PartyError::Round(RoundError::SourceUnavailable))
            ),
            "{key}"
        );
    }
}

#[test]
fn a_good_question_keeps_its_key_and_format() {
    let question = source::convert(choice(&["1990", "2017"], 1)).unwrap();
    assert_eq!(question, Question {
        prompt_id: None,
        source_key: Some("year:1".to_owned()),
        body: "When did **It** come out?".to_owned(),
        format: Trivia::Choice {
            choices: vec!["1990".to_owned(), "2017".to_owned()],
            answer: 1,
        },
    });
    assert!(!question.is_one_off());
    assert!(source::convert(open(&["It"])).is_ok());
}

#[test]
fn malformed_questions_are_refused() {
    let long = "x".repeat(101);
    let blank_key = SourcedQuestion { key: " ".to_owned(), ..open(&["It"]) };
    let blank_body = SourcedQuestion { body: " ".to_owned(), ..open(&["It"]) };
    let long_body = SourcedQuestion { body: "x".repeat(501), ..open(&["It"]) };
    for (name, question) in [
        ("answer out of range", choice(&["a", "b"], 2)),
        ("one choice", choice(&["a"], 0)),
        ("five choices", choice(&["a", "b", "c", "d", "e"], 0)),
        ("blank choice", choice(&["a", " "], 0)),
        ("long choice", choice(&["a", &long], 0)),
        ("nothing accepted", open(&[])),
        ("only blanks accepted", open(&[" "])),
        ("long accepted answer", open(&[&long])),
        ("eleven accepted answers", open(&["a"; 11])),
        ("blank key", blank_key),
        ("blank body", blank_body),
        ("long body", long_body),
    ] {
        assert!(source::convert(question).is_err(), "{name}");
    }
}

async fn ask(pool: &PgPool, fake: &Fake) -> party::Result<Question> {
    let http = Http::without_token();
    source::question(fake, &caps::app(pool), &http, GUILD, Slot::Zayden).await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_source_without_a_usable_question_gives_a_friendly_error(pool: PgPool) {
    for (reply, expected) in [
        (Reply::Nothing, RoundError::SourceEmpty),
        (Reply::Broken, RoundError::SourceFailed),
        (Reply::Question(choice(&["a"], 0)), RoundError::SourceFailed),
    ] {
        let error = ask(&pool, &Fake::new(&FILMS, reply)).await.unwrap_err();
        assert!(matches!(error, PartyError::Round(got) if got == expected));
    }
}

const fn session(guild_id: i64, slot: Slot) -> NewSession<'static> {
    NewSession {
        guild_id,
        slot,
        application_id: 2,
        channel_id: 3,
        host_id: 4,
        reveal_secs: 30,
        source: "films",
    }
}

fn keyed(key: Option<String>) -> Question {
    Question {
        prompt_id: None,
        source_key: key,
        body: "q".to_owned(),
        format: Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned()],
            answer: 0,
        },
    }
}

/// One round per key, in order.
async fn play(
    pool: &PgPool,
    new: NewSession<'_>,
    keys: impl IntoIterator<Item = Option<String>>,
) -> party::Result<()> {
    let session = store::create_session(pool, new).await?;
    let deadline = Timestamp::now() + SignedDuration::from_hours(1);
    for (round_no, key) in (1..).zip(keys) {
        store::start_round(pool, session, round_no, &keyed(key), deadline).await?;
    }
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_source_hears_the_last_fifty_keys_of_its_guild_and_slot(pool: PgPool) {
    let mine = (0..60).map(|n| (n != 58).then(|| format!("k{n}")));
    play(&pool, session(1, Slot::Zayden), mine).await.unwrap();
    for (guild, slot) in [(2, Slot::Zayden), (1, Slot::Maria)] {
        let other = [Some("other".to_owned())];
        play(&pool, session(guild, slot), other).await.unwrap();
    }

    let fake = Fake::new(&FILMS, Reply::Question(open(&["It"])));
    ask(&pool, &fake).await.unwrap();

    let heard = fake.recent.lock().unwrap().clone();
    let expected: Vec<_> =
        (9..60).rev().filter(|n| *n != 58).map(|n| format!("k{n}")).collect();
    assert_eq!(heard.len(), 50);
    assert_eq!(heard, expected);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_host_can_answer_a_sourced_round_but_not_a_one_off_one(pool: PgPool) {
    let session =
        store::create_session(&pool, session(1, Slot::Zayden)).await.unwrap();
    let now = Timestamp::now();
    let deadline = now + SignedDuration::from_hours(1);
    let start = async |round_no, question: Question| {
        store::start_round(&pool, session, round_no, &question, deadline)
            .await
            .unwrap()
            .unwrap()
    };

    let sourced = start(1, keyed(Some("year:1".to_owned()))).await;
    assert_eq!(sourced.source, "films");
    assert_eq!(sourced.question.source_key.as_deref(), Some("year:1"));
    store::answer(&pool, &sourced, 4, &Response::Choice(0), now).await.unwrap();

    let one_off = start(2, keyed(None)).await;
    assert_eq!(one_off.source, "films");
    assert!(matches!(
        store::answer(&pool, &one_off, 4, &Response::Choice(0), now).await,
        Err(PartyError::Round(RoundError::HostCannotAnswer))
    ));
}
