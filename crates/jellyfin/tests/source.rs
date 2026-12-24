//! Who the watch history questions may be about. Every test goes through the
//! source as party does, against a fake Discord and a fake Playback Reporting.

mod app;
mod fake;

use std::sync::Arc;

use contracts::trivia::{Ask, QuestionFormat, SourcedQuestion};
use contracts::{ContractError, PrivacySource, QuestionSource};
use fake::{Fake, Request};
use jellyfin::{
    JellyfinLinkRow,
    JellyfinModule,
    JellyfinQuestions,
    JellyfinRuntime,
    LibraryItemRow,
};
use secrecy::SecretString;
use serde_json::json;
use serenity::all::{GuildId, UserId};
use serenity::http::{Http, HttpBuilder};
use sqlx::PgPool;
use zayden_app::applications::Slot;
use zayden_app::config::JellyfinConfig;
use zayden_app::state::AppState;
use zayden_core::{CapabilityBuilder, Module};

const GUILD: GuildId = GuildId::new(10);
/// Chose to be asked about and is in the server.
const CHOSE: u64 = 101;
/// In the server, never chose.
const SILENT: u64 = 102;
/// Chose, but belongs to another server.
const ELSEWHERE: u64 = 103;
const FILMS: [&str; 4] = ["Arrival", "Heat", "Up", "Jaws"];

#[derive(Clone, Copy)]
struct Services {
    member_status: u16,
    history_status: u16,
}

const WORKING: Services = Services { member_status: 200, history_status: 200 };

fn answer(services: Services, request: &Request) -> (u16, String) {
    if let Some((_, user)) = request.path.split_once("/members/") {
        if user == ELSEWHERE.to_string() {
            return (
                404,
                json!({"code": 10007, "message": "Unknown Member"}).to_string(),
            );
        }
        let member = json!({
            "user": {"id": user, "username": "m", "discriminator": "0", "avatar": null},
            "roles": [], "joined_at": "2020-01-01T00:00:00Z",
            "deaf": false, "mute": false, "flags": 0,
        });
        return (services.member_status, member.to_string());
    }

    let plays = json!({
        "colums": ["ItemId", "ItemName", "ItemType", "DateCreated"],
        "results": [["f0", FILMS[0], "Movie", "2026-01-01 20:00:00"]],
    });
    (services.history_status, plays.to_string())
}

struct World {
    fake: Fake,
    app: Arc<AppState>,
    http: Http,
    runtime: Arc<JellyfinRuntime>,
}

impl World {
    async fn new(
        pool: &PgPool,
        services: Services,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let fake = Fake::start(move |request| answer(services, request)).await?;
        let http = HttpBuilder::new("a.b.c".parse()?)
            .proxy(fake.url.clone())
            .ratelimiter_disabled(true)
            .build();
        let runtime =
            JellyfinRuntime::new(reqwest::Client::new(), &JellyfinConfig {
                internal_url: fake.url.clone(),
                public_url: fake.url.clone(),
                api_key: SecretString::from("key"),
                movie_library_id: "movies".to_owned(),
                show_library_id: "shows".to_owned(),
                seer_base_url: fake.url.clone(),
                seer_api_key: SecretString::from("key"),
                region: "GB".to_owned(),
                dddie_api_key: None,
            })?;

        Ok(Self { fake, app: app::app(pool), http, runtime })
    }

    async fn ask(
        &self,
        recent: &[String],
    ) -> Result<Option<SourcedQuestion>, ContractError> {
        let ask = Ask {
            app: &self.app,
            http: &self.http,
            guild: GUILD,
            slot: Slot::Zayden,
            recent,
        };
        JellyfinQuestions::new(Arc::clone(&self.runtime)).question(&ask).await
    }

    /// The Jellyfin accounts whose history was read.
    fn histories_read(&self) -> Vec<String> {
        self.fake
            .requests()
            .iter()
            .filter(|request| request.path.ends_with("/submit_custom_query"))
            .map(|request| {
                request
                    .body
                    .split_once("WHERE UserId = '")
                    .and_then(|(_, rest)| rest.split_once('\''))
                    .map_or_else(|| "everyone".to_owned(), |(id, _)| id.to_owned())
            })
            .collect()
    }
}

/// Films with no year or runtime, so only a history question can be built.
async fn films(pool: &PgPool) -> sqlx::Result<()> {
    for (index, name) in FILMS.iter().enumerate() {
        film(&format!("f{index}"), name, None).upsert(pool).await?;
    }
    Ok(())
}

fn film(id: &str, name: &str, year: Option<i32>) -> LibraryItemRow {
    LibraryItemRow {
        item_id: id.to_owned(),
        item_type: "Movie".to_owned(),
        name: name.to_owned(),
        sort_name: name.to_lowercase(),
        production_year: year,
        tmdb_id: None,
        imdb_id: None,
        tvdb_id: None,
        runtime_ticks: None,
        community_rating: None,
        genres: Vec::new(),
        parent_path: None,
    }
}

async fn link(pool: &PgPool, user: u64) -> jellyfin::Result<()> {
    let account = format!("jf{user}");
    JellyfinLinkRow::insert(pool, UserId::new(user), "name", &account, "name").await
}

async fn choose(pool: &PgPool, user: u64, allowed: bool) -> sqlx::Result<()> {
    let mut conn = pool.acquire().await?;
    zayden_app::privacy::set(&mut conn, user.cast_signed(), &[(
        "jellyfin.trivia",
        allowed,
    )])
    .await
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_a_member_who_chose_it_is_asked_about(pool: PgPool) {
    films(&pool).await.unwrap();
    for user in [CHOSE, SILENT, ELSEWHERE] {
        link(&pool, user).await.unwrap();
    }
    choose(&pool, CHOSE, true).await.unwrap();
    choose(&pool, ELSEWHERE, true).await.unwrap();
    let world = World::new(&pool, WORKING).await.unwrap();

    for _ in 0..20 {
        let question = world.ask(&[]).await.unwrap().unwrap();

        assert_eq!(question.key, format!("watched:{CHOSE}:f0"));
        assert_eq!(
            question.body,
            format!("Which of these did <@{CHOSE}> watch most recently?")
        );
        let QuestionFormat::Choice { choices, answer } = question.format else {
            panic!("not a choice question");
        };
        assert_eq!(choices.len(), 4);
        assert_eq!(choices[answer], FILMS[0]);
    }

    assert_eq!(world.histories_read(), [format!("jf{CHOSE}")]);
    let silent = format!("/members/{SILENT}");
    assert!(!world.fake.requests().iter().any(|r| r.path.ends_with(&silent)));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn someone_who_has_not_chosen_it_is_never_asked_about(pool: PgPool) {
    films(&pool).await.unwrap();
    link(&pool, SILENT).await.unwrap();
    link(&pool, CHOSE).await.unwrap();
    choose(&pool, CHOSE, false).await.unwrap();
    let world = World::new(&pool, WORKING).await.unwrap();

    assert_eq!(world.ask(&[]).await.unwrap(), None);
    assert_eq!(world.fake.requests().len(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn someone_from_another_server_is_never_asked_about(pool: PgPool) {
    films(&pool).await.unwrap();
    link(&pool, ELSEWHERE).await.unwrap();
    choose(&pool, ELSEWHERE, true).await.unwrap();
    let world = World::new(&pool, WORKING).await.unwrap();

    assert_eq!(world.ask(&[]).await.unwrap(), None);
    assert_eq!(world.ask(&[]).await.unwrap(), None);
    assert_eq!(world.histories_read(), Vec::<String>::new());
    assert_eq!(world.fake.requests().len(), 1);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failed_membership_check_leaves_the_person_out(pool: PgPool) {
    films(&pool).await.unwrap();
    link(&pool, CHOSE).await.unwrap();
    choose(&pool, CHOSE, true).await.unwrap();
    let world =
        World::new(&pool, Services { member_status: 500, ..WORKING }).await.unwrap();

    assert_eq!(world.ask(&[]).await.unwrap(), None);
    assert_eq!(world.histories_read(), Vec::<String>::new());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_failed_history_lookup_leaves_the_person_out(pool: PgPool) {
    films(&pool).await.unwrap();
    link(&pool, CHOSE).await.unwrap();
    choose(&pool, CHOSE, true).await.unwrap();
    let world = World::new(&pool, Services { history_status: 400, ..WORKING })
        .await
        .unwrap();

    assert_eq!(world.ask(&[]).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn taking_the_choice_back_stops_the_questions(pool: PgPool) {
    films(&pool).await.unwrap();
    link(&pool, CHOSE).await.unwrap();
    choose(&pool, CHOSE, true).await.unwrap();
    let world = World::new(&pool, WORKING).await.unwrap();
    assert!(world.ask(&[]).await.unwrap().is_some());

    choose(&pool, CHOSE, false).await.unwrap();

    assert_eq!(world.ask(&[]).await.unwrap(), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_empty_library_has_no_question(pool: PgPool) {
    link(&pool, CHOSE).await.unwrap();
    choose(&pool, CHOSE, true).await.unwrap();
    let world = World::new(&pool, WORKING).await.unwrap();

    assert_eq!(world.ask(&[]).await.unwrap(), None);
    assert_eq!(world.fake.requests().len(), 0);

    films(&pool).await.unwrap();
    assert!(world.ask(&[]).await.unwrap().is_some(), "an empty index was kept");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_library_is_asked_about_without_anyone_linked(pool: PgPool) {
    film("y", "Arrival", Some(2016)).upsert(&pool).await.unwrap();
    let world = World::new(&pool, WORKING).await.unwrap();

    let question = world.ask(&[]).await.unwrap().unwrap();

    assert_eq!(question.key, "year:y");
    assert_eq!(world.ask(&[question.key]).await.unwrap(), None);
    assert_eq!(world.fake.requests().len(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_source_needs_a_runtime_but_the_choice_is_always_listed(pool: PgPool) {
    let world = World::new(&pool, WORKING).await.unwrap();

    for (runtime, sources) in
        [(None, Vec::new()), (Some(Arc::clone(&world.runtime)), vec!["jellyfin"])]
    {
        let mut builder = CapabilityBuilder::new();
        JellyfinModule::new(runtime).provide(&mut builder);
        let caps = builder.build(app::app(&pool));

        let offered: Vec<_> = caps
            .offered::<dyn QuestionSource>()
            .into_iter()
            .map(|(_, source)| source.info().key)
            .collect();
        assert_eq!(offered, sources);

        let features: Vec<_> = caps
            .offered::<dyn PrivacySource>()
            .into_iter()
            .flat_map(|(_, source)| source.features())
            .map(|feature| (feature.key, feature.default))
            .collect();
        assert_eq!(features, [("jellyfin.trivia", false)]);
    }
}
