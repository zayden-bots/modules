use counting::attempt::{Attempt, classify};
use counting::math::{Evaluated, MathError};
use counting::system::NumberSystem;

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
        ("3.5+0.5", false, true, val(4, true)),
        ("1.5*2 nice", true, true, val(3, true)),
        ("7/2+1/2", false, true, val(4, true)),
    ];
    for &(content, talking, math, expected) in cases {
        assert_eq!(
            classify(content, NumberSystem::Decimal, talking, math),
            expected,
            "{content}"
        );
    }
}

#[test]
fn classifies_latex() {
    let cases: &[(&str, bool, bool, Attempt)] = &[
        (r"$\sqrt[3]{27}$", false, true, val(3, true)),
        (r"\frac{8}{2}", false, true, val(4, true)),
        (r"$\frac{8}{2}$ nice", true, true, val(4, true)),
        (r"\frac{8}{2} nice", true, true, val(4, true)),
        (r"$\frac{8}{2}$ nice", false, true, Attempt::Ignore),
        ("5 ||lol||", true, true, val(5, false)),
        ("5 |nice|", true, true, val(5, false)),
        ("5 {ish}", true, true, val(5, false)),
        (r"5 \:D", true, true, val(5, false)),
        ("||-6|| hehe", true, true, Attempt::Ignore),
        ("||-5||+10", false, true, Attempt::Ignore),
        ("$5 is cheap", true, true, Attempt::Ignore),
        ("$5$", false, true, val(5, false)),
        (r"\frac{7}{2}", false, true, Attempt::Error(MathError::NotExact)),
        (r"\foo 5", false, true, Attempt::Ignore),
        (r"5 \foo", true, true, val(5, false)),
        (r"2 \* 3", false, true, val(6, true)),
        (r"`$2^{10}$`", false, true, val(1024, true)),
        (r"\frac{8}{2}", false, false, Attempt::Ignore),
    ];
    for &(content, talking, math, expected) in cases {
        assert_eq!(
            classify(content, NumberSystem::Decimal, talking, math),
            expected,
            "{content}"
        );
    }
    let long = format!("{}0", r"\frac{1}{1}+".repeat(10));
    assert_eq!(classify(&long, NumberSystem::Decimal, false, true), val(10, true));
}

#[test]
fn long_trailing_text_is_ignored_when_talking() {
    let content = format!("5 {}", "a".repeat(3000));
    assert_eq!(classify(&content, NumberSystem::Decimal, true, true), val(5, false));
}

#[test]
fn ignores_oversized_expression() {
    let long = "1+".repeat(100);
    assert_eq!(classify(&long, NumberSystem::Decimal, false, true), Attempt::Ignore);
}

#[test]
fn negative_plain_literals() {
    assert_eq!(classify("-5", NumberSystem::Decimal, false, false), val(-5, false));
    assert_eq!(classify("-5!", NumberSystem::Decimal, false, true), val(-5, false));
}

#[test]
fn oversized_base36_is_ignored() {
    let long = "z".repeat(64);
    assert_eq!(classify(&long, NumberSystem::Base36, false, false), Attempt::Ignore);
}

#[test]
fn other_systems() {
    let cases: &[(&str, NumberSystem, bool, Attempt)] = &[
        ("ff", NumberSystem::Hex, false, Attempt::Guess(255)),
        ("ff!", NumberSystem::Hex, false, Attempt::Guess(255)),
        ("bad", NumberSystem::Hex, false, Attempt::Guess(2989)),
        ("1f", NumberSystem::Hex, false, val(31, false)),
        ("hello", NumberSystem::Hex, false, Attempt::Ignore),
        ("-0x0", NumberSystem::Hex, false, Attempt::Ignore),
        ("lol", NumberSystem::Letters, false, Attempt::Guess(8_514)),
        ("XIV", NumberSystem::Roman, false, Attempt::Guess(14)),
        ("twenty one is next", NumberSystem::Words, true, Attempt::Guess(21)),
        ("twenty one.", NumberSystem::Words, true, Attempt::Guess(21)),
        ("twenty one hundred", NumberSystem::Words, true, Attempt::Ignore),
        ("twenty one is next", NumberSystem::Words, false, Attempt::Ignore),
        ("abc", NumberSystem::Letters, false, Attempt::Guess(731)),
        ("1 + 1", NumberSystem::Hex, false, Attempt::Ignore),
    ];
    for &(content, system, talking, expected) in cases {
        assert_eq!(classify(content, system, talking, true), expected, "{content}");
    }
}
