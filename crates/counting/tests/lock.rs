use counting::lock::{BOT_KEEPS, LOCKED, bot_allowed, locked, unlocked};
use counting::roles::below;
use serenity::all::Permissions;

#[test]
fn lock_preserves_other_bits() {
    let allow = Permissions::SEND_MESSAGES | Permissions::ADD_REACTIONS;
    let deny = Permissions::ATTACH_FILES;
    let (allow, deny) = locked(allow, deny);
    assert_eq!(allow, Permissions::ADD_REACTIONS);
    assert_eq!(deny, Permissions::ATTACH_FILES | LOCKED);
}

#[test]
fn unlock_only_lifts_the_lock() {
    let (allow, deny) =
        unlocked(Permissions::ADD_REACTIONS, LOCKED | Permissions::ATTACH_FILES);
    assert_eq!(allow, Permissions::ADD_REACTIONS);
    assert_eq!(deny, Permissions::ATTACH_FILES);
}

#[test]
fn bot_keeps_access() {
    let (allow, deny) = bot_allowed(Permissions::empty(), Permissions::VIEW_CHANNEL);
    assert_eq!(allow, BOT_KEEPS);
    assert_eq!(deny, Permissions::empty());
}

#[test]
fn role_hierarchy_is_strict() {
    assert!(below(3, 4));
    assert!(!below(4, 4));
    assert!(!below(5, 4));
}
