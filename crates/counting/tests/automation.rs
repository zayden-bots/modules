use counting::automation::{
    self,
    Action,
    CountEvent,
    Notification,
    NotifyMode,
    Rule,
    TemplateVars,
    Trigger,
};
use counting::error::RuleError;

const fn counted(idx: i64, user_correct: i64) -> CountEvent {
    CountEvent::Counted { idx, user_correct }
}

const fn rule(id: i64, trigger: Trigger) -> Rule {
    Rule { id, trigger, action: Action::Pin }
}

#[test]
fn each_fires_on_multiples_only() {
    assert!(automation::fires(Trigger::Each(5), counted(10, 1)));
    assert!(!automation::fires(Trigger::Each(5), counted(11, 1)));
    assert!(!automation::fires(Trigger::Each(5), counted(0, 1)));
    assert!(!automation::fires(Trigger::Each(5), CountEvent::Failed));
}

#[test]
fn at_and_at_least() {
    assert!(automation::fires(Trigger::At(7), counted(7, 1)));
    assert!(!automation::fires(Trigger::At(7), counted(8, 1)));
    assert!(automation::fires(Trigger::AtLeast(7), counted(7, 1)));
    assert!(automation::fires(Trigger::AtLeast(7), counted(900, 1)));
    assert!(!automation::fires(Trigger::AtLeast(7), counted(6, 1)));
}

#[test]
fn score_uses_user_correct() {
    assert!(automation::fires(Trigger::Score(3), counted(50, 3)));
    assert!(!automation::fires(Trigger::Score(3), counted(3, 4)));
}

#[test]
fn fail_fires_only_on_failure() {
    assert!(automation::fires(Trigger::Fail, CountEvent::Failed));
    assert!(!automation::fires(Trigger::Fail, counted(1, 1)));
}

#[test]
fn non_positive_n_never_fires() {
    for trigger in
        [Trigger::Each(0), Trigger::At(0), Trigger::AtLeast(-1), Trigger::Score(0)]
    {
        assert!(!automation::fires(trigger, counted(0, 0)), "{trigger:?}");
        assert!(!automation::fires(trigger, counted(10, 10)), "{trigger:?}");
    }
}

#[test]
fn fired_respects_the_limit() {
    let rules = [
        rule(1, Trigger::Each(1)),
        rule(2, Trigger::At(99)),
        rule(3, Trigger::Each(2)),
        rule(4, Trigger::Each(1)),
    ];
    let ids = |limit| {
        automation::fired(&rules, counted(4, 1), limit)
            .into_iter()
            .map(|rule| rule.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(3), vec![1, 3]);
    assert_eq!(ids(25), vec![1, 3, 4]);
    assert_eq!(ids(0), Vec::<i64>::new());
}

#[test]
fn db_round_trip() {
    for trigger in [
        Trigger::Each(3),
        Trigger::At(4),
        Trigger::AtLeast(5),
        Trigger::Score(6),
        Trigger::Fail,
    ] {
        assert_eq!(Trigger::from_db(trigger.kind(), trigger.n()), Some(trigger));
    }
    assert_eq!(Trigger::Fail.n(), 0);
    for action in [
        Action::AddRole(1),
        Action::RemoveRole(2),
        Action::UniqueRole(3),
        Action::Pin,
        Action::Message("hi".to_owned()),
        Action::React("🎉".to_owned()),
        Action::Lock,
    ] {
        let back = Action::from_db(
            action.kind(),
            action.role_id(),
            action.content().map(str::to_owned),
        );
        assert_eq!(back, Some(action));
    }
    assert_eq!(Action::from_db("add_role", None, None), None);
    assert_eq!(Trigger::from_db("nope", 1), None);
}

#[test]
fn validate_n_bounds() {
    assert_eq!(
        automation::validate(Trigger::At(0), &Action::Pin),
        Err(RuleError::BadN)
    );
    assert_eq!(
        automation::validate(Trigger::At(1_000_000_001), &Action::Pin),
        Err(RuleError::BadN)
    );
    assert_eq!(automation::validate(Trigger::Fail, &Action::Pin), Ok(()));
    assert_eq!(
        automation::validate(Trigger::At(1_000_000_000), &Action::Lock),
        Ok(())
    );
}

#[test]
fn validate_frequency_matrix() {
    let message = Action::Message("hi".to_owned());
    let react = Action::React("🎉".to_owned());
    for action in [&message, &Action::Pin, &Action::Lock, &react] {
        assert_eq!(
            automation::validate(Trigger::AtLeast(10), action),
            Err(RuleError::TooFrequent)
        );
    }
    assert_eq!(
        automation::validate(Trigger::AtLeast(10), &Action::AddRole(1)),
        Ok(())
    );
    assert_eq!(
        automation::validate(Trigger::Each(9), &message),
        Err(RuleError::TooFrequent)
    );
    assert_eq!(
        automation::validate(Trigger::Each(9), &Action::Lock),
        Err(RuleError::TooFrequent)
    );
    assert_eq!(automation::validate(Trigger::Each(10), &message), Ok(()));
    assert_eq!(automation::validate(Trigger::Each(1), &react), Ok(()));
    assert_eq!(
        automation::validate(Trigger::Each(99), &Action::Pin),
        Err(RuleError::TooFrequent)
    );
    assert_eq!(automation::validate(Trigger::Each(100), &Action::Pin), Ok(()));
    assert_eq!(automation::validate(Trigger::Score(1), &Action::Pin), Ok(()));
    assert_eq!(automation::validate(Trigger::Fail, &Action::UniqueRole(5)), Ok(()));
}

#[test]
fn validate_content() {
    assert_eq!(
        automation::validate(Trigger::At(5), &Action::Message("   ".to_owned())),
        Err(RuleError::TemplateLength)
    );
    assert_eq!(
        automation::validate(Trigger::At(5), &Action::Message("x".repeat(501))),
        Err(RuleError::TemplateLength)
    );
    assert_eq!(
        automation::validate(Trigger::At(5), &Action::Message("x".repeat(500))),
        Ok(())
    );
    assert_eq!(
        automation::validate(Trigger::At(5), &Action::React("abc".to_owned())),
        Err(RuleError::BadEmoji)
    );
}

#[test]
fn emoji_validation() {
    assert!(automation::valid_emoji("🎉"));
    assert!(automation::valid_emoji("👍🏽"));
    assert!(automation::valid_emoji(" 🎉 "));
    assert!(!automation::valid_emoji(""));
    assert!(!automation::valid_emoji("abc"));
    assert!(!automation::valid_emoji("<:x:1>"));
    assert!(!automation::valid_emoji("@everyone"));
    assert!(!automation::valid_emoji("🎉 🎉"));
    assert!(!automation::valid_emoji(&"🎉".repeat(10)));
    assert!(!automation::valid_emoji("!!"));
}

const fn vars(count: &str) -> TemplateVars<'_> {
    TemplateVars { user_id: 7, channel_id: 9, count, idx: 42, next: "43" }
}

#[test]
fn template_replaces_every_var() {
    let out = automation::render_template(
        "{user} hit {count} (#{idx}) in {channel}, next {next}",
        &vars("XLII"),
    );
    assert_eq!(out, "<@7> hit XLII (#42) in <#9>, next 43");
}

#[test]
fn template_leaves_unknown_braces() {
    assert_eq!(
        automation::render_template("{foo} { } {", &vars("1")),
        "{foo} { } {"
    );
    assert_eq!(automation::render_template("{{user}}", &vars("1")), "{<@7>}");
}

#[test]
fn template_does_not_rescan_replacements() {
    assert_eq!(automation::render_template("{count}", &vars("{user}")), "{user}");
}

#[test]
fn template_truncates_on_char_boundary() {
    let out =
        automation::render_template(&"é".repeat(1500), &vars(&"é".repeat(1000)));
    assert_eq!(out.chars().count(), 1500);
    let long = automation::render_template(
        "{count}{count}{count}",
        &vars(&"🎉".repeat(900)),
    );
    assert_eq!(long.chars().count(), 2000);
    assert!(long.chars().all(|c| c == '🎉'));
}

const fn note(id: i64, user_id: i64, mode: NotifyMode, n: i64) -> Notification {
    Notification { id, user_id, mode, n }
}

#[test]
fn notifications_due_filters() {
    let list = [
        note(1, 10, NotifyMode::At, 100),
        note(2, 11, NotifyMode::Each, 50),
        note(3, 12, NotifyMode::At, 99),
        note(4, 13, NotifyMode::Each, 30),
    ];
    let ids = |idx, skip| {
        automation::notifications_due(&list, idx, skip)
            .into_iter()
            .map(|n| n.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(100, 0), vec![1, 2]);
    assert_eq!(ids(100, 10), vec![2]);
    assert_eq!(ids(0, 0), Vec::<i64>::new());
    assert_eq!(ids(150, 0), vec![2, 4]);
}

fn role_text(id: i64) -> String {
    format!("<@&{id}>")
}

#[test]
fn trigger_text_covers_every_variant() {
    assert_eq!(automation::trigger_text(Trigger::Each(5)), "every 5 counts");
    assert_eq!(automation::trigger_text(Trigger::At(100)), "at count #100");
    assert_eq!(automation::trigger_text(Trigger::AtLeast(7)), "every count from #7");
    assert_eq!(
        automation::trigger_text(Trigger::Score(50)),
        "when a user reaches 50 correct counts"
    );
    assert_eq!(automation::trigger_text(Trigger::Fail), "when the count is ruined");
}

#[test]
fn action_text_covers_every_variant() {
    let text = |action: Action| automation::action_text(&action, &role_text);
    assert_eq!(text(Action::AddRole(1)), "give <@&1>");
    assert_eq!(text(Action::RemoveRole(2)), "remove <@&2>");
    assert_eq!(text(Action::UniqueRole(3)), "move <@&3> to them");
    assert_eq!(text(Action::Pin), "pin the count");
    assert_eq!(text(Action::Message("hi".to_owned())), "send \"hi\"");
    assert_eq!(text(Action::React("🎉".to_owned())), "react 🎉");
    assert_eq!(text(Action::Lock), "lock the channel");
}

#[test]
fn long_messages_are_previewed_with_an_ellipsis() {
    let long = "x".repeat(200);
    let text = automation::action_text(&Action::Message(long), &role_text);
    assert_eq!(text, format!("send \"{}…\"", "x".repeat(80)));
}

#[test]
fn action_text_uses_the_role_renderer() {
    let text =
        automation::action_text(&Action::AddRole(9), &|id| format!("@role{id}"));
    assert_eq!(text, "give @role9");
}
