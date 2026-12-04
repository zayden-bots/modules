use discover::freegames::{Giveaway, MAX_SEEN, detect_change};

fn g(id: i64) -> Giveaway {
    Giveaway {
        id,
        title: format!("Game {id}"),
        worth: None,
        platforms: String::new(),
        ends: None,
        url: format!("https://www.gamerpower.com/{id}"),
    }
}

fn games(ids: &[i64]) -> Vec<Giveaway> {
    ids.iter().copied().map(g).collect()
}

#[test]
fn first_run_announces_everything() {
    let change = detect_change(&[], &games(&[3, 2, 1])).unwrap();
    assert_eq!(change.new, games(&[3, 2, 1]));
    assert_eq!(change.next_seen, [3, 2, 1]);
}

#[test]
fn nothing_new_is_no_change() {
    assert!(detect_change(&[3, 2, 1], &games(&[3, 2])).is_none());
    assert!(detect_change(&[3, 2, 1], &[]).is_none());
    assert!(detect_change(&[], &[]).is_none());
}

#[test]
fn one_new_item() {
    let change = detect_change(&[3, 2, 1], &games(&[4, 3, 2])).unwrap();
    assert_eq!(change.new, games(&[4]));
    assert_eq!(change.next_seen, [4, 3, 2, 1]);
}

#[test]
fn returning_giveaway_is_not_new() {
    assert!(detect_change(&[3, 2, 1], &games(&[3, 1])).is_none());
    let change = detect_change(&[3, 2, 1], &games(&[5, 1])).unwrap();
    assert_eq!(change.new, games(&[5]));
    assert_eq!(change.next_seen, [5, 1, 3, 2]);
}

#[test]
fn next_seen_is_capped() {
    let seen: Vec<i64> = (1..=600).collect();
    let change = detect_change(&seen, &games(&[1000])).unwrap();
    assert_eq!(change.next_seen.len(), MAX_SEEN);
    assert_eq!(change.next_seen.first(), Some(&1000));
    assert_eq!(change.next_seen.get(1), Some(&1));
}
