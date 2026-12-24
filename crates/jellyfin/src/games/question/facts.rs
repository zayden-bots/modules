use std::collections::{BTreeMap, HashSet};

use contracts::trivia::{QuestionFormat, SourcedQuestion};
use rand::Rng;
use rand::seq::{IndexedRandom, SliceRandom};
use serenity::all::UserId;
use zayden_core::escape_markdown;

use crate::transport::jellyfin::model::TICKS_PER_SECOND;
use crate::transport::playback::model::RecentPlay;

const CHOICES: usize = 4;
const YEAR_SPREAD: i32 = 15;
const RUNTIME_GAP_TICKS: u64 = 5 * 60 * TICKS_PER_SECOND.cast_unsigned();
const RUNTIME_ATTEMPTS: usize = 5;
// The trivia engine refuses longer choices.
const MAX_NAME_CHARS: usize = 100;

/// A film or series in the library index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    pub item_id: String,
    pub name: String,
    pub film: bool,
    pub year: Option<i32>,
    pub runtime_ticks: Option<i64>,
}

impl Title {
    fn askable(&self) -> bool {
        (1..=MAX_NAME_CHARS).contains(&self.name.trim().chars().count())
    }
}

#[must_use]
pub fn year<R: Rng + ?Sized>(
    titles: &[Title],
    this_year: i32,
    recent: &[String],
    rng: &mut R,
) -> Option<SourcedQuestion> {
    let dated: Vec<_> = by_name(titles.iter(), |title| title.year)
        .into_iter()
        // A title naming its own year would answer itself.
        .filter(|(title, year)| {
            *year <= this_year
                && !title.name.contains(&year.to_string())
                && !recent.contains(&year_key(title))
        })
        .collect();
    let &(title, right) = dated.choose(rng)?;

    let wrong: Vec<i32> = (right - YEAR_SPREAD..=this_year.min(right + YEAR_SPREAD))
        .filter(|year| *year != right)
        .collect();
    let mut years: Vec<i32> = wrong.sample(rng, CHOICES - 1).copied().collect();
    years.push(right);
    years.shuffle(rng);

    choice(
        year_key(title),
        format!("When did **{}** come out?", escape_markdown(&title.name)),
        years.iter().map(ToString::to_string).collect(),
        &right.to_string(),
    )
}

#[must_use]
pub fn runtime<R: Rng + ?Sized>(
    titles: &[Title],
    recent: &[String],
    rng: &mut R,
) -> Option<SourcedQuestion> {
    let mut films = by_name(titles.iter().filter(|title| title.film), |title| {
        title.runtime_ticks.filter(|ticks| *ticks > 0)
    });
    films.shuffle(rng);

    let mut apart = spread(&films);
    if apart.len() < CHOICES {
        // Taking the shortest first gives the largest such set there is.
        films.sort_by_key(|(_, ticks)| *ticks);
        apart = spread(&films);
    }
    if apart.len() < CHOICES {
        return None;
    }

    for _ in 0..RUNTIME_ATTEMPTS {
        let picked: Vec<_> = apart.sample(rng, CHOICES).copied().collect();

        let mut ids: Vec<&str> =
            picked.iter().map(|(title, _)| title.item_id.as_str()).collect();
        ids.sort_unstable();
        let key = format!("runtime:{}", ids.join(","));
        if recent.contains(&key) {
            continue;
        }

        let (longest, _) = picked.iter().max_by_key(|(_, ticks)| *ticks)?;
        return choice(
            key,
            "Which of these runs longest?".to_owned(),
            picked.iter().map(|(title, _)| title.name.clone()).collect(),
            &longest.name,
        );
    }

    None
}

/// `plays` are one member's own, newest first. The caller makes sure they may be
/// asked about.
#[must_use]
pub fn watched<R: Rng + ?Sized>(
    user: UserId,
    plays: &[RecentPlay],
    titles: &[Title],
    recent: &[String],
    rng: &mut R,
) -> Option<SourcedQuestion> {
    let (newer, latest) = plays.iter().enumerate().find_map(|(index, play)| {
        resolve(play, titles)
            .filter(|title| title.askable())
            .map(|title| (index, title))
    })?;
    let key = format!("watched:{user}:{}", latest.item_id);
    if recent.contains(&key) {
        return None;
    }

    // A newer play that matched nothing must not turn up as a wrong answer.
    let mut names: HashSet<String> =
        plays.iter().take(newer).map(|play| play.item_name.to_lowercase()).collect();
    names.insert(latest.name.to_lowercase());

    // Only the answer's own kind: that is the kind it is known to be the latest of.
    let others: Vec<&str> = titles
        .iter()
        .filter(|title| {
            title.film == latest.film
                && title.askable()
                && names.insert(title.name.to_lowercase())
        })
        .map(|title| title.name.as_str())
        .collect();
    if others.len() < CHOICES - 1 {
        return None;
    }

    let mut choices: Vec<String> =
        others.sample(rng, CHOICES - 1).map(|name| (*name).to_owned()).collect();
    choices.push(latest.name.clone());
    choices.shuffle(rng);

    choice(
        key,
        format!("Which of these did <@{user}> watch most recently?"),
        choices,
        &latest.name,
    )
}

fn year_key(title: &Title) -> String {
    format!("year:{}", title.item_id)
}

fn choice(
    key: String,
    body: String,
    choices: Vec<String>,
    right: &str,
) -> Option<SourcedQuestion> {
    let answer = choices.iter().position(|choice| choice == right)?;

    Some(SourcedQuestion {
        key,
        body,
        format: QuestionFormat::Choice { choices, answer },
    })
}

/// One title per name. Some names exist twice, so a name whose titles disagree on
/// the fact is left out.
fn by_name<'a, T: Copy + PartialEq>(
    titles: impl Iterator<Item = &'a Title>,
    fact: impl Fn(&Title) -> Option<T>,
) -> Vec<(&'a Title, T)> {
    let mut named = BTreeMap::<String, Option<(&Title, Option<T>)>>::new();

    for title in titles.filter(|title| title.askable()) {
        let value = fact(title);
        named
            .entry(title.name.to_lowercase())
            .and_modify(|entry| {
                if entry.is_some_and(|(_, known)| known != value) {
                    *entry = None;
                }
            })
            .or_insert(Some((title, value)));
    }

    named
        .into_values()
        .flatten()
        .filter_map(|(title, value)| value.map(|value| (title, value)))
        .collect()
}

/// The films, in order, whose runtimes are far enough from all those before.
fn spread<'a>(films: &[(&'a Title, i64)]) -> Vec<(&'a Title, i64)> {
    let mut kept: Vec<(&Title, i64)> = Vec::new();

    for &(title, ticks) in films {
        if kept.iter().all(|(_, other)| other.abs_diff(ticks) >= RUNTIME_GAP_TICKS) {
            kept.push((title, ticks));
        }
    }

    kept
}

/// Episodes aren't indexed; Playback Reporting names them
/// `Series - s01e01 - Title`.
fn resolve<'a>(play: &RecentPlay, titles: &'a [Title]) -> Option<&'a Title> {
    if play.item_type != "Episode" {
        return titles.iter().find(|title| title.item_id == play.item_id);
    }

    titles
        .iter()
        .filter(|title| {
            !title.film
                && play
                    .item_name
                    .strip_prefix(title.name.as_str())
                    .is_some_and(|rest| rest.starts_with(" - "))
        })
        .max_by_key(|title| title.name.len())
}
