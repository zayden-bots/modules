use party::Rating;
use party::voice::{ADULT, TEEN, Voice};

fn fields(v: &Voice) -> Vec<&'static str> {
    vec![
        v.tod_title,
        v.tod_intro,
        v.truth,
        v.dare,
        v.nhie_title,
        v.nhie_have,
        v.nhie_never,
        v.wyr_title,
        v.most_likely_title,
        v.trivia_title,
        v.spin_title,
        v.ship_title,
        v.eight_ball_title,
        v.rate_line,
        v.choose_line,
        v.reverse_title,
        v.press_f_title,
        v.joke_title,
        v.bored_title,
        v.fortune_title,
        v.qotd_title,
        v.qotd_thread,
    ]
}

#[test]
fn voices_are_complete() {
    for v in [&TEEN, &ADULT] {
        assert!(fields(v).iter().all(|s| !s.is_empty()));
        assert!(v.rate_line.contains("{thing}") && v.rate_line.contains("{score}"));
        assert!(v.choose_line.contains("{choice}"));
    }
}

#[test]
fn for_rating_maps() {
    assert_eq!(Voice::for_rating(Rating::Teen).colour, TEEN.colour);
    assert_eq!(Voice::for_rating(Rating::Adult).colour, ADULT.colour);
    assert_ne!(TEEN.colour, ADULT.colour);
}
