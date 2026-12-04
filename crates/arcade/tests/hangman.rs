use arcade::ArcadeError;
use arcade::hangman::{
    ALL_LETTERS,
    MAX_WRONG,
    Status,
    gallows,
    guess,
    letter_bit,
    masked,
    points,
    status,
    unguessed,
    wrong_count,
    wrong_letters,
};

fn guess_all(word: &str, letters: &str) -> u32 {
    letters.chars().fold(0, |guessed, c| guess(word, guessed, c).unwrap_or(guessed))
}

#[test]
fn letter_bit_bounds() {
    assert_eq!(letter_bit('a'), Some(1));
    assert_eq!(letter_bit('A'), Some(1));
    assert_eq!(letter_bit('z'), Some(1 << 25));
    assert_eq!(letter_bit('1'), None);
    assert_eq!(letter_bit('é'), None);
    assert_eq!(letter_bit(' '), None);
}

#[test]
fn guess_happy_path_and_errors() {
    let guessed = guess("cat", 0, 'C').unwrap();
    assert_eq!(guessed, letter_bit('c').unwrap());
    assert!(matches!(guess("cat", guessed, 'c'), Err(ArcadeError::AlreadyGuessed)));
    assert!(matches!(guess("cat", 0, '7'), Err(ArcadeError::NotALetter)));
}

#[test]
fn guess_after_game_over_fails() {
    let lost = guess_all("cat", "bdefgh");
    assert_eq!(status("cat", lost), Status::Lost);
    assert!(matches!(guess("cat", lost, 'c'), Err(ArcadeError::GameOver)));

    let won = guess_all("cat", "cat");
    assert!(matches!(guess("cat", won, 'z'), Err(ArcadeError::GameOver)));
}

#[test]
fn status_win_and_loss() {
    assert_eq!(status("cat", 0), Status::Playing);
    assert_eq!(status("cat", guess_all("cat", "cat")), Status::Won {
        lives_left: MAX_WRONG
    });
    assert_eq!(status("cat", guess_all("cat", "xycat")), Status::Won {
        lives_left: MAX_WRONG - 2
    });
    assert_eq!(status("cat", guess_all("cat", "bdefg")), Status::Playing);
    assert_eq!(wrong_count("cat", guess_all("cat", "bdefg")), 5);
    assert_eq!(status("cat", guess_all("cat", "bdefgh")), Status::Lost);
}

#[test]
fn masked_and_wrong_letters() {
    let guessed = guess_all("cat", "cxb");
    assert_eq!(masked("cat", guessed), "C _ _");
    assert_eq!(masked("cat", 0), "_ _ _");
    assert_eq!(wrong_letters("cat", guessed), "B X");
    assert_eq!(wrong_letters("cat", 0), "-");
}

#[test]
fn unguessed_letters() {
    let guessed = guess_all("cat", "bz");
    assert_eq!(unguessed(0, 'a', 'c'), vec!['a', 'b', 'c']);
    assert_eq!(unguessed(guessed, 'a', 'c'), vec!['a', 'c']);
    assert_eq!(unguessed(guessed, 'n', 'z').len(), 12);
    assert_eq!(unguessed(ALL_LETTERS, 'a', 'z'), Vec::<char>::new());
}

#[test]
fn points_scale_with_lives() {
    assert_eq!(points(0), 1);
    assert_eq!(points(MAX_WRONG), 7);
    assert_eq!(points(MAX_WRONG + 10), 7);
}

#[test]
fn gallows_stages_are_distinct() {
    let stages: Vec<&str> = (0..=MAX_WRONG).map(gallows).collect();
    for (i, a) in stages.iter().enumerate() {
        for b in &stages[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_eq!(gallows(MAX_WRONG + 5), gallows(MAX_WRONG));
}
