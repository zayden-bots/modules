use counting::settings::is_safe_fail_role;
use serenity::all::Permissions;

#[test]
fn everyone_role_is_unsafe() {
    assert!(!is_safe_fail_role(5, 5, false, Permissions::empty()));
}

#[test]
fn managed_role_is_unsafe() {
    assert!(!is_safe_fail_role(5, 6, true, Permissions::empty()));
}

#[test]
fn moderation_permissions_are_unsafe() {
    assert!(!is_safe_fail_role(5, 6, false, Permissions::MANAGE_MESSAGES));
    assert!(!is_safe_fail_role(5, 6, false, Permissions::ADMINISTRATOR));
}

#[test]
fn plain_role_is_safe() {
    let permissions = Permissions::SEND_MESSAGES | Permissions::VIEW_CHANNEL;
    assert!(is_safe_fail_role(5, 6, false, permissions));
}
