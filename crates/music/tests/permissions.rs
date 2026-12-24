use std::collections::HashSet;

use contracts::Room;
use music::permissions::{
    can_manage_track,
    is_privileged,
    may_control,
    vote_threshold,
    votes_present,
};
use serenity::all::{Permissions, RoleId, UserId};

const OWNER: UserId = UserId::new(1);
const TRUSTED: UserId = UserId::new(2);
const STRANGER: UserId = UserId::new(3);
const DJ: RoleId = RoleId::new(42);
const DJ_ROLE: Option<i64> = Some(42);

fn room() -> Room {
    Room { owner: OWNER, trusted: vec![TRUSTED] }
}

#[test]
fn no_dj_role_means_everyone_privileged() {
    assert!(is_privileged(&[], None, None));
}

#[test]
fn manage_guild_is_always_privileged() {
    assert!(is_privileged(&[], Some(Permissions::MANAGE_GUILD), Some(1)));
}

#[test]
fn dj_role_required_when_configured() {
    let dj = RoleId::new(42);
    assert!(is_privileged(&[dj], None, Some(42)));
    assert!(!is_privileged(&[RoleId::new(1)], None, Some(42)));
}

#[test]
fn requester_can_always_manage_own_track() {
    let user = UserId::new(1);
    assert!(can_manage_track(false, user, user));
    assert!(!can_manage_track(false, user, UserId::new(2)));
    assert!(can_manage_track(true, user, UserId::new(2)));
}

#[test]
fn vote_threshold_rounds_up_and_has_floor_of_one() {
    assert_eq!(vote_threshold(0), 1);
    assert_eq!(vote_threshold(1), 1);
    assert_eq!(vote_threshold(2), 1);
    assert_eq!(vote_threshold(3), 2);
    assert_eq!(vote_threshold(4), 2);
    assert_eq!(vote_threshold(5), 3);
}

#[test]
fn a_room_is_controlled_by_its_owner_and_trusted_people() {
    for dj_role in [None, DJ_ROLE] {
        assert!(may_control(OWNER, &[], None, dj_role, Some(&room())));
        assert!(may_control(TRUSTED, &[], None, dj_role, Some(&room())));
        assert!(!may_control(STRANGER, &[], None, dj_role, Some(&room())));
    }
}

#[test]
fn djs_and_managers_control_any_room() {
    let manager = Some(Permissions::MANAGE_GUILD);
    assert!(may_control(STRANGER, &[DJ], None, DJ_ROLE, Some(&room())));
    assert!(may_control(STRANGER, &[], manager, None, Some(&room())));
}

#[test]
fn a_role_is_no_dj_role_until_the_server_sets_one() {
    assert!(!may_control(STRANGER, &[DJ], None, None, Some(&room())));
}

#[test]
fn outside_a_room_the_servers_rule_applies() {
    assert!(may_control(STRANGER, &[], None, None, None));
    assert!(may_control(STRANGER, &[DJ], None, DJ_ROLE, None));
    assert!(!may_control(STRANGER, &[], None, DJ_ROLE, None));
}

#[test]
fn votes_of_people_who_left_do_not_count() {
    let votes = HashSet::from([OWNER, TRUSTED]);
    assert_eq!(votes_present(&votes, &HashSet::from([OWNER, STRANGER])), 1);
    assert_eq!(votes_present(&votes, &HashSet::from([OWNER, TRUSTED])), 2);
}
