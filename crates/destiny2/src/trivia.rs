use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use contracts::trivia::{Ask, QuestionFormat, SourceInfo, SourcedQuestion};
use contracts::{ContractError, QuestionSource};
use moka::future::Cache;
use rand::Rng;
use rand::seq::{IteratorRandom, SliceRandom};
use sqlx::PgPool;
use zayden_core::escape_markdown;
use zayden_core::text::truncate;

use crate::compendium::PerkInfo;
use crate::db::{compendium, endgame};
use crate::endgame_analysis::sheet::Weapon;

const WRONG_CHOICES: usize = 3;
const MAX_CHOICE_CHARS: usize = 100;
const MAX_CLUE_CHARS: usize = 400;
const MAX_ESCAPED_CLUE_CHARS: usize = 470;
const REFRESH: Duration = Duration::from_hours(1);

static INFO: SourceInfo = SourceInfo { key: "destiny2", label: "Destiny 2" };

#[derive(Debug)]
struct Fact {
    key: String,
    body: String,
    answer: String,
}

/// Facts of one kind, and every value they can have.
#[derive(Debug)]
struct Topic {
    facts: Vec<Fact>,
    values: Vec<String>,
}

impl Topic {
    fn ask(
        &self,
        rng: &mut (impl Rng + ?Sized),
        recent: &[String],
    ) -> Option<SourcedQuestion> {
        let fact = self
            .facts
            .iter()
            .filter(|fact| !recent.contains(&fact.key))
            .choose(rng)?;
        let mut choices = self
            .values
            .iter()
            .filter(|value| **value != fact.answer)
            .cloned()
            .sample(rng, WRONG_CHOICES);
        if choices.len() < WRONG_CHOICES {
            return None;
        }
        choices.push(fact.answer.clone());
        choices.shuffle(rng);
        let answer = choices.iter().position(|choice| *choice == fact.answer)?;

        Some(SourcedQuestion {
            key: fact.key.clone(),
            body: fact.body.clone(),
            format: QuestionFormat::Choice { choices, answer },
        })
    }
}

#[derive(Debug)]
pub struct Facts(Vec<Topic>);

impl Facts {
    #[must_use]
    pub fn new(weapons: &[Weapon], perks: &[PerkInfo]) -> Self {
        let mut by_name: BTreeMap<String, Vec<&Weapon>> = BTreeMap::new();
        for weapon in weapons {
            if let Some(name) = known(&weapon.name) {
                by_name.entry(name.to_lowercase()).or_default().push(weapon);
            }
        }
        Self(vec![
            weapon_topic(
                &by_name,
                "frame",
                |weapon| weapon.frame.clone(),
                |name| format!("What frame does **{name}** have?"),
            ),
            weapon_topic(
                &by_name,
                "element",
                |weapon| weapon.affinity.map(|affinity| affinity.to_string()),
                |name| format!("What element is **{name}**?"),
            ),
            weapon_topic(
                &by_name,
                "origin",
                |weapon| Some(weapon.origin_trait.clone()),
                |name| format!("What is **{name}**'s origin trait?"),
            ),
            perk_topic(perks),
        ])
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|topic| topic.facts.is_empty())
    }

    /// A random question whose key is not in `recent`.
    pub fn question(
        &self,
        rng: &mut (impl Rng + ?Sized),
        recent: &[String],
    ) -> Option<SourcedQuestion> {
        let mut topics: Vec<&Topic> = self.0.iter().collect();
        topics.shuffle(rng);
        topics.into_iter().find_map(|topic| topic.ask(rng, recent))
    }
}

/// The text when it names one thing; the sheets also hold placeholders and lists.
fn known(text: &str) -> Option<&str> {
    let text = text.trim();
    let placeholder = ["", "?", "-", "N/A", "TBA", "None"]
        .iter()
        .any(|word| word.eq_ignore_ascii_case(text));
    let usable = !placeholder
        && !text.contains(['\n', '/', ','])
        && text.chars().count() <= MAX_CHOICE_CHARS;
    usable.then_some(text)
}

/// Rows of one weapon that disagree, or don't all know the value, make no fact.
fn weapon_topic(
    by_name: &BTreeMap<String, Vec<&Weapon>>,
    prefix: &str,
    value: impl Fn(&Weapon) -> Option<String>,
    body: impl Fn(&str) -> String,
) -> Topic {
    let value = |weapon: &Weapon| {
        value(weapon).as_deref().and_then(known).map(str::to_owned)
    };
    // One spelling per value, so a choice can't repeat the answer in other letters.
    let mut spellings: BTreeMap<String, String> = BTreeMap::new();
    for found in by_name.values().flatten().filter_map(|weapon| value(weapon)) {
        spellings.entry(found.to_lowercase()).or_insert(found);
    }

    let facts = by_name
        .values()
        .filter_map(|rows| {
            let (first, rest) = rows.split_first()?;
            let answer = value(first)?.to_lowercase();
            let agreed = rest.iter().all(|row| {
                value(row).is_some_and(|other| other.to_lowercase() == answer)
            });
            if !agreed {
                return None;
            }
            let name = first.name.trim();
            Some(Fact {
                key: format!("{prefix}:{name}"),
                body: body(&escape_markdown(name)),
                answer: spellings.get(&answer)?.clone(),
            })
        })
        .collect();
    Topic { facts, values: spellings.into_values().collect() }
}

fn perk_topic(perks: &[PerkInfo]) -> Topic {
    let mut clues: BTreeMap<String, Option<String>> = BTreeMap::new();
    for perk in perks {
        let name = one_line(&perk.name);
        if known(&name).is_some() {
            let clue = clue(&name, &perk.description);
            clues.insert(name, clue);
        }
    }
    // Perks described alike have more than one right answer.
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for clue in clues.values().flatten() {
        *uses.entry(clue).or_default() += 1;
    }

    let facts = clues
        .iter()
        .filter_map(|(name, clue)| {
            let clue = clue.as_deref().filter(|clue| uses.get(clue) == Some(&1))?;
            Some(Fact {
                key: format!("perk:{name}"),
                body: format!("Which perk is this? *{clue}*"),
                answer: name.clone(),
            })
        })
        .collect();
    Topic { facts, values: clues.into_keys().collect() }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The description without the perk's name, short enough for a question.
fn clue(name: &str, description: &str) -> Option<String> {
    let text = without(&one_line(description), name);
    if !text.chars().any(char::is_alphanumeric) {
        return None;
    }
    let escaped = escape_markdown(&truncate(&text, MAX_CLUE_CHARS, "…"));
    (escaped.chars().count() <= MAX_ESCAPED_CLUE_CHARS).then_some(escaped)
}

/// Replaces every `name` with `…`, ignoring case.
fn without(text: &str, name: &str) -> String {
    let name: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if let Some(after) = after_name(rest, &name) {
            out.push('…');
            rest = after;
        } else {
            out.push(first);
            rest = rest.get(first.len_utf8()..).unwrap_or_default();
        }
    }
    out
}

/// What follows `name`, in lowercase, at the start of `text`.
fn after_name<'a>(text: &'a str, name: &[char]) -> Option<&'a str> {
    let mut wanted = name;
    let mut chars = text.chars();
    while !wanted.is_empty() {
        for c in chars.next()?.to_lowercase() {
            wanted = wanted.strip_prefix(&[c])?;
        }
    }
    Some(chars.as_str())
}

pub async fn load(pool: &PgPool) -> sqlx::Result<Facts> {
    let weapons = endgame::all(pool).await?;
    let perks = compendium::all(pool).await?;
    Ok(Facts::new(&weapons, &perks))
}

pub struct DestinyTrivia {
    facts: Cache<(), Arc<Facts>>,
}

impl DestinyTrivia {
    #[must_use]
    pub fn new() -> Self {
        Self {
            facts: Cache::builder().max_capacity(1).time_to_live(REFRESH).build(),
        }
    }

    /// Empty tables are not cached: the sheets may still be on their way.
    async fn facts(&self, pool: &PgPool) -> sqlx::Result<Arc<Facts>> {
        if let Some(facts) = self.facts.get(&()).await {
            return Ok(facts);
        }
        let facts = Arc::new(load(pool).await?);
        if !facts.is_empty() {
            self.facts.insert((), Arc::clone(&facts)).await;
        }
        Ok(facts)
    }
}

impl Default for DestinyTrivia {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl QuestionSource for DestinyTrivia {
    fn info(&self) -> &'static SourceInfo {
        &INFO
    }

    async fn question(
        &self,
        ask: &Ask<'_>,
    ) -> Result<Option<SourcedQuestion>, ContractError> {
        let facts = self.facts(&ask.app.db).await?;
        Ok(facts.question(&mut rand::rng(), ask.recent))
    }
}
