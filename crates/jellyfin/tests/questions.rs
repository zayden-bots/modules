//! What each kind of question looks like, from facts alone.

use std::collections::HashSet;

use contracts::trivia::{QuestionFormat, SourcedQuestion};
use jellyfin::games::question::facts::{Title, runtime, watched, year};
use jellyfin::transport::jellyfin::model::TICKS_PER_SECOND;
use jellyfin::transport::playback::model::RecentPlay;
use rand::SeedableRng;
use rand::rngs::StdRng;
use serenity::all::UserId;

const WATCHER: UserId = UserId::new(7);
const SEEDS: u64 = 200;

fn rng(seed: u64) -> StdRng {
    StdRng::seed_from_u64(seed)
}

fn film(id: &str, name: &str) -> Title {
    Title {
        item_id: id.to_owned(),
        name: name.to_owned(),
        film: true,
        year: None,
        runtime_ticks: None,
    }
}

fn series(id: &str, name: &str) -> Title {
    Title { film: false, ..film(id, name) }
}

fn released(id: &str, name: &str, year: i32) -> Title {
    Title { year: Some(year), ..film(id, name) }
}

fn lasting(id: &str, minutes: i64) -> Title {
    Title { runtime_ticks: Some(minutes * 60 * TICKS_PER_SECOND), ..film(id, id) }
}

fn played(id: &str, name: &str, kind: &str) -> RecentPlay {
    RecentPlay {
        item_id: id.to_owned(),
        item_name: name.to_owned(),
        item_type: kind.to_owned(),
        played_at: String::new(),
    }
}

/// The choices and the right one; nothing for another kind of question.
fn choices(question: &SourcedQuestion) -> (&[String], &str) {
    match &question.format {
        QuestionFormat::Choice { choices, answer } => {
            (choices, choices.get(*answer).map_or("", String::as_str))
        },
        QuestionFormat::Open { .. } => (&[], ""),
    }
}

fn distinct(values: &[String]) -> bool {
    values.iter().collect::<HashSet<_>>().len() == values.len()
}

#[test]
fn a_year_question_offers_four_years_close_to_the_right_one() {
    for right in [1980, 2020, 2026] {
        let titles = [released("a", "Arrival", right)];
        for seed in 0..SEEDS {
            let question = year(&titles, 2026, &[], &mut rng(seed)).unwrap();
            let (years, answer) = choices(&question);

            assert_eq!(question.key, "year:a");
            assert_eq!(question.body, "When did **Arrival** come out?");
            assert_eq!(answer, right.to_string());
            assert_eq!(years.len(), 4);
            assert!(distinct(years));
            for year in years {
                let year: i32 = year.parse().unwrap();
                assert!(year <= 2026 && (year - right).abs() <= 15, "{year}");
            }
        }
    }
}

#[test]
fn a_title_that_cannot_be_asked_about_has_no_year_question() {
    for titles in [
        vec![released("a", "Dune", 1984), released("b", "Dune", 2021)],
        vec![released("a", "Dune", 1984), film("b", "dune")],
        vec![released("a", "Doctor Who (2005)", 2005)],
        vec![released("a", "Soon", 2030)],
        vec![film("a", "Undated")],
        vec![released("a", &"long ".repeat(30), 2000)],
    ] {
        assert_eq!(year(&titles, 2026, &[], &mut rng(0)), None, "{titles:?}");
    }
}

#[test]
fn a_recent_year_question_is_not_repeated() {
    let titles = [released("a", "Arrival", 2016), released("b", "Heat", 1995)];
    let recent = ["year:a".to_owned()];

    for seed in 0..SEEDS {
        let question = year(&titles, 2026, &recent, &mut rng(seed)).unwrap();
        assert_eq!(question.key, "year:b");
    }
}

#[test]
fn a_title_with_markdown_is_shown_as_written() {
    let titles = [released("a", "M*A*S*H", 1970)];

    let question = year(&titles, 2026, &[], &mut rng(0)).unwrap();

    assert_eq!(question.body, r"When did **M\*A\*S\*H** come out?");
}

#[test]
fn runtime_compares_four_films_at_least_five_minutes_apart() {
    let minutes = [90, 93, 96, 101, 110, 130, 131];
    let mut titles: Vec<Title> =
        minutes.iter().map(|m| lasting(&format!("{m:03}"), *m)).collect();
    titles.push(Title { film: false, ..lasting("999", 999) });

    for seed in 0..SEEDS {
        let question = runtime(&titles, &[], &mut rng(seed)).unwrap();
        let (names, answer) = choices(&question);
        let mut picked: Vec<i64> =
            names.iter().map(|name| name.parse().unwrap()).collect();
        picked.sort_unstable();

        assert_eq!(picked.len(), 4);
        assert!(picked.windows(2).all(|pair| pair[1] - pair[0] >= 5), "{picked:?}");
        assert!(!picked.contains(&999), "a series was offered");
        assert_eq!(answer.parse::<i64>().unwrap(), picked[3]);
        let ids: Vec<String> = picked.iter().map(|m| format!("{m:03}")).collect();
        assert_eq!(question.key, format!("runtime:{}", ids.join(",")));
    }
}

#[test]
fn runtime_finds_the_only_four_that_fit() {
    let titles: Vec<Title> = [100, 104, 106, 112, 118]
        .iter()
        .map(|m| lasting(&m.to_string(), *m))
        .collect();

    for seed in 0..SEEDS {
        let question = runtime(&titles, &[], &mut rng(seed)).unwrap();
        assert_eq!(question.key, "runtime:100,106,112,118");
    }

    let recent = ["runtime:100,106,112,118".to_owned()];
    assert_eq!(runtime(&titles, &recent, &mut rng(0)), None);
}

#[test]
fn films_of_much_the_same_length_are_not_compared() {
    let titles: Vec<Title> =
        (100..108).map(|m| lasting(&m.to_string(), m)).collect();

    assert_eq!(runtime(&titles, &[], &mut rng(0)), None);
}

fn library() -> Vec<Title> {
    let mut titles: Vec<Title> = ["Arrival", "Heat", "Up", "Jaws", "Alien"]
        .iter()
        .enumerate()
        .map(|(index, name)| film(&format!("f{index}"), name))
        .collect();
    titles.extend(
        ["Dark", "Lost", "Fargo", "Star Trek", "Star Trek - Picard"]
            .iter()
            .enumerate()
            .map(|(index, name)| series(&format!("s{index}"), name)),
    );
    titles
}

#[test]
fn the_latest_film_is_the_right_answer_among_films() {
    let plays = [played("f1", "Heat", "Movie"), played("f0", "Arrival", "Movie")];

    for seed in 0..SEEDS {
        let question =
            watched(WATCHER, &plays, &library(), &[], &mut rng(seed)).unwrap();
        let (names, answer) = choices(&question);

        assert_eq!(question.key, "watched:7:f1");
        assert_eq!(question.body, "Which of these did <@7> watch most recently?");
        assert_eq!(answer, "Heat");
        assert_eq!(names.len(), 4);
        assert!(distinct(names));
        let films = ["Arrival", "Heat", "Up", "Jaws", "Alien"];
        assert!(
            names.iter().all(|name| films.contains(&name.as_str())),
            "{names:?}"
        );
    }
}

#[test]
fn an_episode_counts_as_its_series() {
    for (episode, key, show) in [
        ("Dark - s01e01 - Secrets", "watched:7:s0", "Dark"),
        (
            "Star Trek - Picard - s01e01 - Remembrance",
            "watched:7:s4",
            "Star Trek - Picard",
        ),
    ] {
        let plays =
            [played("e1", episode, "Episode"), played("f1", "Heat", "Movie")];
        let question =
            watched(WATCHER, &plays, &library(), &[], &mut rng(0)).unwrap();
        let (names, answer) = choices(&question);

        assert_eq!((question.key.as_str(), answer), (key, show));
        assert!(!names.contains(&"Heat".to_owned()));
    }
}

#[test]
fn a_newer_play_that_matches_nothing_is_never_a_wrong_answer() {
    // Re-added to the library under a new id since it was watched.
    let plays = [played("gone", "Alien", "Movie"), played("f1", "Heat", "Movie")];

    for seed in 0..SEEDS {
        let question =
            watched(WATCHER, &plays, &library(), &[], &mut rng(seed)).unwrap();
        assert!(!choices(&question).0.contains(&"Alien".to_owned()));
    }
}

#[test]
fn there_is_no_history_question_without_something_new_to_ask() {
    let plays = [played("f1", "Heat", "Movie")];
    let recent = ["watched:7:f1".to_owned()];

    assert_eq!(watched(WATCHER, &plays, &library(), &recent, &mut rng(0)), None);
    assert_eq!(watched(WATCHER, &[], &library(), &[], &mut rng(0)), None);
    assert_eq!(watched(WATCHER, &plays, &library()[..3], &[], &mut rng(0)), None);
}

#[test]
fn an_empty_library_asks_nothing() {
    let plays = [played("f1", "Heat", "Movie")];

    assert_eq!(year(&[], 2026, &[], &mut rng(0)), None);
    assert_eq!(runtime(&[], &[], &mut rng(0)), None);
    assert_eq!(watched(WATCHER, &plays, &[], &[], &mut rng(0)), None);
}
