use discover::chess::{is_due, today};
use discover::settings::DiscoverSettings;
use jiff::Timestamp;
use jiff::civil::date;

const DAY_START: i64 = 1_796_342_400;

const fn at(seconds_into_day: i64) -> Timestamp {
    Timestamp::constant(DAY_START + seconds_into_day, 0)
}

fn configured() -> DiscoverSettings {
    DiscoverSettings { chess_channel_id: Some(10), ..DiscoverSettings::empty(1) }
}

#[test]
fn today_is_the_utc_date() {
    assert_eq!(today(at(86_399)), date(2026, 12, 4));
    assert_eq!(today(at(86_400)), date(2026, 12, 5));
}

#[test]
fn needs_a_channel() {
    let now = at(43_200);
    assert!(!is_due(&DiscoverSettings::empty(1), now));
    let zero = DiscoverSettings { chess_channel_id: Some(0), ..configured() };
    assert!(!is_due(&zero, now));
}

#[test]
fn waits_for_the_hour() {
    let settings = configured();
    assert!(!is_due(&settings, at(43_199)));
    assert!(is_due(&settings, at(43_200)));
    assert!(is_due(&settings, at(66_600)));
}

#[test]
fn posts_once_per_day() {
    let now = at(43_200);
    let posted_today = DiscoverSettings {
        chess_last_posted: Some(date(2026, 12, 4)),
        ..configured()
    };
    assert!(!is_due(&posted_today, now));
    let posted_yesterday = DiscoverSettings {
        chess_last_posted: Some(date(2026, 12, 3)),
        ..configured()
    };
    assert!(is_due(&posted_yesterday, now));
}
