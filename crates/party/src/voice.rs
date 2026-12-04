use crate::rating::Rating;

#[derive(Debug)]
pub struct Voice {
    pub colour: u32,
    pub tod_title: &'static str,
    pub tod_intro: &'static str,
    pub truth: &'static str,
    pub dare: &'static str,
    pub nhie_title: &'static str,
    pub nhie_have: &'static str,
    pub nhie_never: &'static str,
    pub wyr_title: &'static str,
    pub most_likely_title: &'static str,
    pub trivia_title: &'static str,
    pub spin_title: &'static str,
    pub ship_title: &'static str,
    pub eight_ball_title: &'static str,
    pub rate_line: &'static str,
    pub choose_line: &'static str,
    pub reverse_title: &'static str,
    pub press_f_title: &'static str,
    pub joke_title: &'static str,
    pub bored_title: &'static str,
    pub fortune_title: &'static str,
    pub qotd_title: &'static str,
    pub qotd_thread: &'static str,
}

pub const TEEN: Voice = Voice {
    colour: 0x0058_65f2,
    tod_title: "Truth or Dare",
    tod_intro: "Pick Truth, Dare or Random. Skipping is always free.",
    truth: "Truth",
    dare: "Dare",
    nhie_title: "Never Have I Ever",
    nhie_have: "I have",
    nhie_never: "Never",
    wyr_title: "Would You Rather",
    most_likely_title: "Who's Most Likely To...",
    trivia_title: "Trivia",
    spin_title: "Spin the Bottle",
    ship_title: "Matchmaker",
    eight_ball_title: "Magic 8-Ball",
    rate_line: "I'd rate {thing} a **{score}/10**.",
    choose_line: "I choose **{choice}**.",
    reverse_title: "Reversed",
    press_f_title: "Press F to pay respects",
    joke_title: "Here's a joke",
    bored_title: "Bored? Try this",
    fortune_title: "Your fortune",
    qotd_title: "Question of the Day",
    qotd_thread: "Answers",
};

pub const ADULT: Voice = Voice {
    colour: 0x00e9_1e63,
    tod_title: "Truth or Dare: After Dark",
    tod_intro: "Pick your poison, darling. Skipping is always free.",
    truth: "Spicy Truth",
    dare: "Spicy Dare",
    nhie_title: "Never Have I Ever: After Dark",
    nhie_have: "Guilty",
    nhie_never: "Innocent",
    wyr_title: "Would You Rather: After Dark",
    most_likely_title: "Who's Most Likely To... (18+)",
    trivia_title: "Trivia After Dark",
    spin_title: "Spin the Bottle",
    ship_title: "Maria's Matchmaking",
    eight_ball_title: "Maria's Crystal Ball",
    rate_line: "{thing}? Mmm, I'd give it a **{score}/10**, darling.",
    choose_line: "Obviously **{choice}**, darling.",
    reverse_title: "Reversed",
    press_f_title: "Press F to pay respects",
    joke_title: "A naughty little joke",
    bored_title: "Bored? Try this, darling",
    fortune_title: "Your fortune, darling",
    qotd_title: "Maria's Question of the Day",
    qotd_thread: "Confessions",
};

impl Voice {
    #[must_use]
    pub const fn for_rating(rating: Rating) -> &'static Self {
        match rating {
            Rating::Teen => &TEEN,
            Rating::Adult => &ADULT,
        }
    }
}
