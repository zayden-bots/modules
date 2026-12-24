use std::time::Duration;

use party::RoundError;
use party::round::RoundStore;
use party::round::most_likely::{MAX_PLAYERS, MostLikely, Phase, Player};
use party::round::press_f::PressF;
use party::round::tally::{Tally, Vote};

fn player(id: u64) -> Player {
    Player { id, name: format!("p{id}") }
}

const fn deadline() -> jiff::Timestamp {
    jiff::Timestamp::UNIX_EPOCH
}

fn round() -> MostLikely {
    MostLikely::new(1, "x".to_owned(), player(1), deadline())
}

#[test]
fn tally_votes() {
    let mut t = Tally::new(2);
    assert_eq!(t.vote(10, 0), Ok(Vote::Cast));
    assert_eq!(t.vote(11, 0), Ok(Vote::Cast));
    assert_eq!(t.vote(5, 1), Ok(Vote::Cast));
    assert_eq!(t.counts(), vec![2, 1]);
    assert_eq!(t.voters(0), vec![10, 11]);
    assert_eq!(t.vote(10, 1), Ok(Vote::Changed));
    assert_eq!(t.counts(), vec![1, 2]);
    assert_eq!(t.vote(10, 1), Ok(Vote::Retracted));
    assert_eq!(t.total(), 2);
    assert_eq!(t.vote(10, 2), Err(RoundError::InvalidChoice));
}

#[test]
fn most_likely_join_rules() {
    let mut r = round();
    assert_eq!(r.join(player(1)), Err(RoundError::AlreadyJoined));
    for id in 2..=u64::try_from(MAX_PLAYERS).unwrap() {
        r.join(player(id)).unwrap();
    }
    assert_eq!(r.join(player(99)), Err(RoundError::Full));

    let mut r = round();
    r.join(player(2)).unwrap();
    r.start(1).unwrap();
    assert_eq!(r.join(player(3)), Err(RoundError::NotJoining));
}

#[test]
fn most_likely_start_rules() {
    let mut r = round();
    assert_eq!(r.start(1), Err(RoundError::NotEnoughPlayers));
    r.join(player(2)).unwrap();
    assert_eq!(r.start(2), Err(RoundError::NotHost));
    r.start(1).unwrap();
    assert_eq!(r.phase(), Phase::Voting);
    assert_eq!(r.start(1), Err(RoundError::NotJoining));
}

#[test]
fn most_likely_vote_and_close() {
    let mut r = round();
    r.join(player(2)).unwrap();
    r.join(player(3)).unwrap();
    assert_eq!(r.vote(1, 2), Err(RoundError::NotVoting));
    r.start(1).unwrap();
    assert_eq!(r.vote(9, 2), Err(RoundError::NotAPlayer));
    assert_eq!(r.vote(1, 9), Err(RoundError::InvalidTarget));
    r.vote(1, 2).unwrap();
    r.vote(1, 3).unwrap();
    assert_eq!(r.votes_cast(), 1);
    assert!(!r.all_voted());
    r.vote(2, 3).unwrap();
    r.vote(3, 1).unwrap();
    assert!(r.all_voted());

    let standings = r.close();
    let order: Vec<u64> = standings.iter().map(|s| s.player.id).collect();
    assert_eq!(order, vec![3, 1, 2]);
    assert_eq!(standings.iter().map(|s| s.votes).collect::<Vec<_>>(), vec![2, 1, 0]);
    assert_eq!(r.close(), standings);
    assert_eq!(r.phase(), Phase::Closed);
    assert_eq!(r.vote(1, 2), Err(RoundError::Ended));
    assert_eq!(r.join(player(4)), Err(RoundError::Ended));
}

#[test]
fn most_likely_close_ties_keep_join_order() {
    let mut r = round();
    r.join(player(2)).unwrap();
    r.force_start().unwrap();
    let order: Vec<u64> = r.close().iter().map(|s| s.player.id).collect();
    assert_eq!(order, vec![1, 2]);
}

#[test]
fn press_f_dedupes() {
    let mut f = PressF::new(None);
    assert_eq!(f.pay(1), Ok(1));
    assert_eq!(f.pay(2), Ok(2));
    assert_eq!(f.pay(1), Err(RoundError::AlreadyPaid));
    assert_eq!(f.count(), 2);
}

#[test]
fn round_store() {
    let store = RoundStore::new(Duration::from_secs(60));
    let id = store.insert(5_u32);
    assert_eq!(
        store.with(id, |v| {
            *v += 1;
            *v
        }),
        Some(6)
    );
    assert_eq!(store.with(id, |v| *v), Some(6));
    assert_eq!(store.with(id.wrapping_add(1), |v| *v), None);
}

#[test]
fn most_likely_seats_attendees_after_the_host_until_full() {
    let mut r = round();
    r.seat([player(2), player(1), player(2), player(3)]);
    let ids: Vec<u64> = r.players().iter().map(|p| p.id).collect();
    assert_eq!(ids, vec![1, 2, 3]);

    r.seat((4..100).map(player));
    assert_eq!(r.players().len(), MAX_PLAYERS);
    assert_eq!(r.phase(), Phase::Joining);
}
