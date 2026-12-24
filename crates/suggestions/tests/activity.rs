use contracts::Activity;
use serenity::all::{GuildId, ThreadId, UserId};
use suggestions::activity::{is_rewarded, suggestion_accepted};
use zayden_app::applications::Slot;

const AUTHOR: UserId = UserId::new(1000);
const STAFF: UserId = UserId::new(2000);

#[test]
fn another_member_is_rewarded() {
    assert!(is_rewarded(AUTHOR, false, STAFF));
}

#[test]
fn accepting_your_own_suggestion_earns_nothing() {
    assert!(!is_rewarded(STAFF, false, STAFF));
}

#[test]
fn a_bot_earns_nothing() {
    assert!(!is_rewarded(AUTHOR, true, STAFF));
}

#[test]
fn a_suggestion_keeps_its_key_however_often_it_is_accepted() {
    let thread = ThreadId::new(812);
    let ev = suggestion_accepted(GuildId::new(1), Slot::Maria, AUTHOR, thread);

    assert_eq!(ev.guild, GuildId::new(1));
    assert_eq!(ev.slot, Slot::Maria);
    assert_eq!(ev.user, AUTHOR);
    assert_eq!(ev.key, "suggestion:812");
    assert_eq!(ev.channel, Some(thread.widen()));
    assert_eq!(ev.kind, Activity::SuggestionAccepted);
    assert!(!ev.announce);
    let again = suggestion_accepted(GuildId::new(1), Slot::Maria, AUTHOR, thread);
    assert_eq!(again.key, ev.key);
}
