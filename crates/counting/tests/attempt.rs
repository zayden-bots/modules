use counting::attempt::{Attempt, classify};
use counting::math::{Evaluated, MathError};

const fn val(value: i64, used_math: bool) -> Attempt {
    Attempt::Value(Evaluated { value, used_math })
}

#[test]
fn classifies_messages() {
    let cases: &[(&str, bool, bool, Attempt)] = &[
        ("hello", false, true, Attempt::Ignore),
        ("5", false, true, val(5, false)),
        ("  5  ", false, true, val(5, false)),
        ("5 hello", false, true, Attempt::Ignore),
        ("5 hello", true, true, val(5, false)),
        ("2 x 3 nice", true, true, val(6, true)),
        ("5hello", true, true, Attempt::Ignore),
        ("hi 5", true, true, Attempt::Ignore),
        ("1,000", false, true, Attempt::Ignore),
        ("7/2", false, true, Attempt::Error(MathError::NotExact)),
        ("5 +", false, true, Attempt::Error(MathError::Syntax)),
        ("5 + wow", true, true, val(5, false)),
        ("1 000", true, true, Attempt::Ignore),
        ("1 000", false, true, Attempt::Ignore),
        ("5 99999999999999999999", true, true, Attempt::Ignore),
        ("5 \u{e9}", true, true, val(5, false)),
        ("5\u{1f389}", true, true, Attempt::Ignore),
        ("5 min", true, true, val(5, false)),
        ("10 min left", true, true, val(10, false)),
        ("5 min", false, true, Attempt::Error(MathError::Syntax)),
        ("5!", false, true, val(5, false)),
        ("5!!!", true, true, val(5, false)),
        ("5!", false, false, val(5, false)),
        ("(3)!", false, true, val(6, true)),
        ("3!+1", false, true, val(7, true)),
        ("**5**", false, true, val(5, false)),
        ("*5*", false, true, val(5, false)),
        ("||12||", false, false, val(12, false)),
        ("**", false, true, Attempt::Ignore),
        ("21! lol", true, true, val(21, false)),
        ("2+2", false, false, Attempt::Ignore),
        ("4", false, false, val(4, false)),
        ("4 yay", true, false, val(4, false)),
        ("04", false, false, Attempt::Ignore),
        ("0", false, false, val(0, false)),
    ];
    for &(content, talking, math, expected) in cases {
        assert_eq!(classify(content, talking, math), expected, "{content}");
    }
}

#[test]
fn long_trailing_text_is_ignored_when_talking() {
    let content = format!("5 {}", "a".repeat(3000));
    assert_eq!(classify(&content, true, true), val(5, false));
}

#[test]
fn ignores_oversized_expression() {
    let long = "1+".repeat(100);
    assert_eq!(classify(&long, false, true), Attempt::Ignore);
}
