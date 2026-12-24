use std::collections::{BTreeSet, HashMap};

use contracts::QuestionSource;
use contracts::trivia::{QuestionFormat, SourcedQuestion};
use destiny2::DestinyTrivia;
use destiny2::compendium::PerkInfo;
use destiny2::db::{compendium, endgame};
use destiny2::endgame_analysis::sheet::{Affinity, Tier, Weapon};
use destiny2::trivia::{self, Facts};
use rand::SeedableRng;
use rand::rngs::StdRng;
use sqlx::PgPool;

fn weapon(
    name: &str,
    frame: Option<&str>,
    affinity: Affinity,
    origin: &str,
) -> Weapon {
    Weapon {
        icon: None,
        name: name.to_owned(),
        archetype: "Hand Cannon".to_owned(),
        affinity: Some(affinity),
        frame: frame.map(str::to_owned),
        enhanceable: true,
        reserves: None,
        barrel: String::new(),
        magazine: String::new(),
        perk_1: String::new(),
        perk_2: String::new(),
        origin_trait: origin.to_owned(),
        rank: 1,
        tier: Tier::default(),
        notes: None,
    }
}

fn weapons() -> Vec<Weapon> {
    vec![
        weapon("Fatebringer", Some("Adaptive"), Affinity::Kinetic, "Souldrinker"),
        weapon(
            "Ikelos_SMG",
            Some("Precision"),
            Affinity::Solar,
            "Rasputin's Arsenal",
        ),
        weapon("Zaouli's Bane", Some("Rapid"), Affinity::Arc, "Runneth Over"),
        weapon("Cataclysmic", Some("Aggressive"), Affinity::Void, "Veist Stinger"),
        weapon(
            "Hung Jury",
            Some("Lightweight"),
            Affinity::Strand,
            "Stunning Recovery",
        ),
    ]
}

fn perk(name: &str, description: &str) -> PerkInfo {
    PerkInfo { name: name.to_owned(), description: description.to_owned() }
}

fn perks() -> Vec<PerkInfo> {
    vec![
        perk("Outlaw", "OUTLAW: precision kills\nspeed up reloads. (outlaw)"),
        perk("Kill Clip", "Reloading after a kill\ngrants Kill\nClip."),
        perk("Rampage", "Kills with this weapon stack damage."),
        perk("Frenzy", "Being in combat raises damage and handling."),
        perk("Demolitionist", "Kills grant grenade energy."),
    ]
}

/// Every question the facts can ask, by key, from many seeds.
fn every(facts: &Facts) -> HashMap<String, Vec<SourcedQuestion>> {
    let mut found: HashMap<String, Vec<SourcedQuestion>> = HashMap::new();
    for seed in 0..600 {
        let mut rng = StdRng::seed_from_u64(seed);
        if let Some(question) = facts.question(&mut rng, &[]) {
            found.entry(question.key.clone()).or_default().push(question);
        }
    }
    found
}

fn right(question: &SourcedQuestion) -> Option<(&[String], &str)> {
    let QuestionFormat::Choice { choices, answer } = &question.format else {
        return None;
    };
    Some((choices, choices.get(*answer)?))
}

#[test]
fn every_kind_is_asked_with_its_right_answer() {
    let found = every(&Facts::new(&weapons(), &perks()));

    assert_eq!(found.len(), 20);
    for (key, body, answer) in [
        ("frame:Fatebringer", "What frame does **Fatebringer** have?", "Adaptive"),
        ("element:Ikelos_SMG", "What element is **Ikelos\\_SMG**?", "Solar"),
        (
            "origin:Zaouli's Bane",
            "What is **Zaouli's Bane**'s origin trait?",
            "Runneth Over",
        ),
        (
            "perk:Rampage",
            "Which perk is this? *Kills with this weapon stack damage.*",
            "Rampage",
        ),
    ] {
        for question in &found[key] {
            assert_eq!(question.body, body);
            assert_eq!(right(question).unwrap().1, answer);
        }
    }
}

#[test]
fn choices_are_four_distinct_values_with_the_answer_once() {
    let mut places = BTreeSet::new();
    for question in every(&Facts::new(&weapons(), &perks())).values().flatten() {
        let (choices, answer) = right(question).unwrap();
        let distinct: BTreeSet<_> = choices.iter().collect();

        assert_eq!(choices.len(), 4, "{}", question.key);
        assert_eq!(distinct.len(), 4, "{}", question.key);
        assert_eq!(choices.iter().filter(|choice| *choice == answer).count(), 1);
        places.insert(choices.iter().position(|choice| choice == answer));
    }
    assert_eq!(places.len(), 4);
}

#[test]
fn a_perks_name_is_cut_from_its_description() {
    let found = every(&Facts::new(&[], &perks()));

    for (key, question) in &found {
        let name = key.strip_prefix("perk:").unwrap().to_lowercase();
        assert!(!question[0].body.to_lowercase().contains(&name), "{key}");
    }
    assert_eq!(
        found["perk:Outlaw"][0].body,
        "Which perk is this? *…: precision kills speed up reloads. \\(…\\)*"
    );
    assert_eq!(
        found["perk:Kill Clip"][0].body,
        "Which perk is this? *Reloading after a kill grants ….*"
    );
}

#[test]
fn a_perk_without_a_clue_of_its_own_is_only_a_wrong_choice() {
    let mut perks = perks();
    perks.push(perk("Swashbuckler", "swashbuckler"));
    perks.push(perk("Twin One", "The same words."));
    perks.push(perk("Twin Two", "The same words."));
    perks.push(perk("Endless", &"word ".repeat(300)));
    let found = every(&Facts::new(&[], &perks));

    for key in ["perk:Swashbuckler", "perk:Twin One", "perk:Twin Two"] {
        assert!(!found.contains_key(key), "{key}");
    }
    assert!(found["perk:Endless"][0].body.chars().count() <= 500);
    let offered: BTreeSet<_> = found
        .values()
        .flatten()
        .flat_map(|question| right(question).unwrap().0)
        .map(String::as_str)
        .collect();
    assert!(offered.contains("Swashbuckler"));
}

#[test]
fn a_name_whose_rows_disagree_is_skipped_for_that_fact_only() {
    let mut weapons = weapons();
    weapons.push(weapon(
        "Fatebringer",
        Some("Aggressive"),
        Affinity::Kinetic,
        "souldrinker",
    ));
    weapons.push(weapon("Hung Jury", None, Affinity::Strand, "Field-Tested"));
    let found = every(&Facts::new(&weapons, &[]));

    for (key, asked) in [
        ("frame:Fatebringer", false),
        ("element:Fatebringer", true),
        ("origin:Fatebringer", true),
        ("frame:Hung Jury", false),
        ("element:Hung Jury", true),
        ("origin:Hung Jury", false),
    ] {
        assert_eq!(found.contains_key(key), asked, "{key}");
    }
    let (choices, answer) = right(&found["origin:Fatebringer"][0]).unwrap();
    assert_eq!(answer, "Souldrinker");
    assert!(!choices.contains(&"souldrinker".to_owned()));
}

#[test]
fn placeholders_and_lists_are_not_values() {
    let mut weapons = weapons();
    for (name, origin) in [
        ("One", "?"),
        ("Two", ""),
        ("Three", "None"),
        ("Four", "Alacrity\nField-Tested"),
    ] {
        weapons.push(weapon(name, Some("Wave"), Affinity::Stasis, origin));
    }
    let found = every(&Facts::new(&weapons, &[]));

    for (key, questions) in found {
        let Some(name) = key.strip_prefix("origin:") else {
            continue;
        };
        assert!(!["One", "Two", "Three", "Four"].contains(&name), "{name}");
        for question in &questions {
            let (choices, _) = right(question).unwrap();
            assert!(choices.iter().all(|choice| choice.len() > 4), "{choices:?}");
            assert!(choices.iter().all(|choice| !choice.contains('\n')));
        }
    }
}

#[test]
fn recent_keys_are_not_asked_again() {
    let facts = Facts::new(&weapons(), &perks());
    let mut rng = StdRng::seed_from_u64(7);
    let mut recent = Vec::new();
    while let Some(question) = facts.question(&mut rng, &recent) {
        assert!(!recent.contains(&question.key), "{}", question.key);
        recent.push(question.key);
    }
    assert_eq!(recent.len(), 20);
}

#[test]
fn a_fact_with_fewer_than_three_other_values_is_skipped() {
    let few: Vec<_> = weapons().into_iter().take(3).collect();
    let facts = Facts::new(&few, &perks()[..3]);

    assert_eq!(every(&facts).len(), 0);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn empty_tables_have_nothing_to_ask(pool: PgPool) {
    let facts = trivia::load(&pool).await.unwrap();

    assert!(facts.is_empty());
    assert_eq!(facts.question(&mut StdRng::seed_from_u64(1), &[]), None);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn facts_come_from_the_stored_sheets(pool: PgPool) {
    endgame::replace(&pool, &weapons()).await.unwrap();
    let rows: Vec<_> =
        perks().into_iter().map(|perk| (perk.name.to_lowercase(), perk)).collect();
    compendium::replace(&pool, &rows).await.unwrap();

    let facts = trivia::load(&pool).await.unwrap();

    assert!(!facts.is_empty());
    assert_eq!(every(&facts).len(), 20);
}

#[test]
fn the_source_keeps_its_key() {
    let trivia = DestinyTrivia::new();
    let info = trivia.info();
    assert_eq!((info.key, info.label), ("destiny2", "Destiny 2"));
}
