use arcade::scramble::{
    is_solution,
    normalize_guess,
    points,
    scramble_with,
    spaced,
};
use arcade::words;

fn sorted(word: &str) -> Vec<char> {
    let mut letters: Vec<char> = word.chars().collect();
    letters.sort_unstable();
    letters
}

#[test]
fn scramble_is_a_different_permutation() {
    let mut rng = rand::rng();
    for word in words::scramble() {
        for _ in 0..5 {
            let scrambled = scramble_with(word, &mut rng);
            assert_ne!(&scrambled, word);
            assert_eq!(sorted(&scrambled), sorted(word));
        }
    }
}

#[test]
fn normalize_guess_rules() {
    assert_eq!(normalize_guess("  Apple \n"), Some("apple".to_owned()));
    assert_eq!(normalize_guess(""), None);
    assert_eq!(normalize_guess("two words"), None);
    assert_eq!(normalize_guess("a1"), None);
    assert_eq!(normalize_guess(&"a".repeat(32)), Some("a".repeat(32)));
    assert_eq!(normalize_guess(&"a".repeat(33)), None);
}

#[test]
fn accented_guesses_are_folded() {
    for typed in ["Caf\u{e9}", "CAF\u{c9}", "cafe\u{301}"] {
        assert_eq!(normalize_guess(typed), Some("cafe".to_owned()), "{typed}");
    }
    assert_eq!(normalize_guess("stra\u{df}e"), Some("strasse".to_owned()));
    assert_eq!(normalize_guess("a&b"), None);
    assert_eq!(normalize_guess("\u{301}"), None);
    assert!(is_solution("cafe", &normalize_guess("Caf\u{e9}").unwrap(), &[]));
}

#[test]
fn solution_matching() {
    let list = vec!["listen".to_owned(), "silent".to_owned(), "enlist".to_owned()];
    assert!(is_solution("listen", "listen", &[]));
    assert!(is_solution("listen", "silent", &list));
    assert!(!is_solution("listen", "tinsel", &list));
    assert!(!is_solution("listen", "silents", &list));
}

#[test]
fn points_by_length() {
    assert_eq!(points(4), 1);
    assert_eq!(points(5), 1);
    assert_eq!(points(6), 2);
    assert_eq!(points(7), 2);
    assert_eq!(points(8), 3);
    assert_eq!(points(9), 3);
}

#[test]
fn spaced_uppercases() {
    assert_eq!(spaced("cat"), "C A T");
    assert_eq!(spaced(""), "");
}
