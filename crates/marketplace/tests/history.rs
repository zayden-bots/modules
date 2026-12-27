use std::collections::BTreeMap;

use jiff::Timestamp;
use marketplace::history::{TradeHistory, line};
use zayden_app::reputation::Summary;

fn shown(topics: &[(&str, i64)], people: i64) -> TradeHistory {
    let topics: BTreeMap<String, i64> =
        topics.iter().map(|(topic, count)| ((*topic).to_owned(), *count)).collect();
    TradeHistory::Shown(Summary { total: topics.values().sum(), people, topics })
}

#[test]
fn the_line_counts_trades_and_people() {
    let history = shown(&[("market.sold", 5), ("market.bought", 2)], 6);
    let joined: Timestamp = "2024-03-31T23:30:00Z".parse().unwrap();

    assert_eq!(
        line(&history, Some(joined)),
        "7 confirmed trades with 6 people · 5 sold, 2 bought · in this server since Mar 2024"
    );
    assert_eq!(
        line(&history, None),
        "7 confirmed trades with 6 people · 5 sold, 2 bought"
    );
}

#[test]
fn one_trade_reads_well() {
    assert_eq!(
        line(&shown(&[("market.swapped", 1)], 1), None),
        "1 confirmed trade with 1 person · 1 traded"
    );
}

#[test]
fn a_new_member_has_none_yet() {
    assert_eq!(line(&shown(&[], 0), None), "No confirmed trades yet");
}

#[test]
fn a_hidden_history_gives_nothing_away() {
    let joined: Timestamp = "2024-03-31T23:30:00Z".parse().unwrap();

    assert_eq!(line(&TradeHistory::Hidden, Some(joined)), "Trade history hidden");
}
