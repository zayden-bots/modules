use jiff::Timestamp;
use jiff::civil::date;
use party::PromptKind;
use party::qotd::{can_manage, is_due, today};
use party::settings::PartySettings;
use serenity::all::Permissions;

const fn configured(hour: i16) -> PartySettings {
    let mut settings = PartySettings::empty(1, 2);
    settings.qotd_channel_id = Some(55);
    settings.qotd_hour_utc = Some(hour);
    settings
}

#[test]
fn not_due_without_channel() {
    let mut settings = configured(14);
    settings.qotd_channel_id = None;
    assert!(!is_due(
        &settings,
        "2026-12-03T14:00:00Z".parse::<Timestamp>().unwrap()
    ));
}

#[test]
fn not_due_without_hour() {
    let mut settings = configured(14);
    settings.qotd_hour_utc = None;
    assert!(!is_due(
        &settings,
        "2026-12-03T14:00:00Z".parse::<Timestamp>().unwrap()
    ));
}

#[test]
fn not_due_with_zero_channel() {
    let mut settings = configured(14);
    settings.qotd_channel_id = Some(0);
    assert!(!is_due(
        &settings,
        "2026-12-03T14:00:00Z".parse::<Timestamp>().unwrap()
    ));
}

#[test]
fn not_due_with_out_of_range_hour() {
    let settings = configured(24);
    assert!(!is_due(
        &settings,
        "2026-12-03T23:59:59Z".parse::<Timestamp>().unwrap()
    ));
}

#[test]
fn not_due_when_qotd_disabled() {
    let mut settings = configured(14);
    settings.disabled_kinds = vec![PromptKind::Qotd];
    assert!(!is_due(
        &settings,
        "2026-12-03T14:00:00Z".parse::<Timestamp>().unwrap()
    ));
}

#[test]
fn due_when_another_kind_disabled() {
    let mut settings = configured(14);
    settings.disabled_kinds = vec![PromptKind::Dare];
    assert!(is_due(&settings, "2026-12-03T14:00:00Z".parse::<Timestamp>().unwrap()));
}

#[test]
fn due_from_the_configured_hour_onward() {
    let settings = configured(14);
    assert!(!is_due(
        &settings,
        "2026-12-03T13:59:59Z".parse::<Timestamp>().unwrap()
    ));
    assert!(is_due(&settings, "2026-12-03T14:00:00Z".parse::<Timestamp>().unwrap()));
    assert!(is_due(&settings, "2026-12-03T22:30:00Z".parse::<Timestamp>().unwrap()));
}

#[test]
fn last_posted_gates_by_day() {
    let now = "2026-12-03T14:00:00Z".parse::<Timestamp>().unwrap();
    let mut settings = configured(14);

    settings.qotd_last_posted = Some(date(2026, 12, 3));
    assert!(!is_due(&settings, now));

    settings.qotd_last_posted = Some(date(2026, 12, 2));
    assert!(is_due(&settings, now));

    settings.qotd_last_posted = Some(date(2026, 12, 4));
    assert!(!is_due(&settings, now));
}

#[test]
fn hour_boundaries() {
    assert!(is_due(
        &configured(0),
        "2026-12-03T00:00:00Z".parse::<Timestamp>().unwrap()
    ));
    let late = configured(23);
    assert!(!is_due(&late, "2026-12-03T22:59:00Z".parse::<Timestamp>().unwrap()));
    assert!(is_due(&late, "2026-12-03T23:00:00Z".parse::<Timestamp>().unwrap()));
}

#[test]
fn today_is_the_utc_date() {
    assert_eq!(
        today("2026-12-03T23:59:59Z".parse::<Timestamp>().unwrap()),
        date(2026, 12, 3)
    );
    assert_eq!(
        today("2026-12-04T00:00:00Z".parse::<Timestamp>().unwrap()),
        date(2026, 12, 4)
    );
    assert_eq!(
        today("2026-12-03T20:00:00-05:00".parse::<Timestamp>().unwrap()),
        date(2026, 12, 4)
    );
}

#[test]
fn manage_permissions() {
    assert!(!can_manage(None));
    assert!(!can_manage(Some(Permissions::empty())));
    assert!(!can_manage(Some(Permissions::SEND_MESSAGES)));
    assert!(can_manage(Some(Permissions::MANAGE_GUILD)));
    assert!(can_manage(Some(Permissions::ADMINISTRATOR)));
}
