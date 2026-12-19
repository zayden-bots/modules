use counting::attempt::{Attempt, classify};
use counting::math::MathError;
use counting::system::NumberSystem;

#[derive(Debug, PartialEq, Eq)]
enum Want {
    Ignore,
    Value(i64, bool),
    Either(i64, i64),
    Guess(i64),
    Error(MathError),
}

fn want(attempt: Attempt) -> Want {
    match attempt {
        Attempt::Ignore => Want::Ignore,
        Attempt::Value(e) => Want::Value(e.value, e.used_math()),
        Attempt::Either { literal, factorial } => {
            Want::Either(literal, factorial.value)
        },
        Attempt::Guess(v) => Want::Guess(v),
        Attempt::Error(e) => Want::Error(e),
    }
}

const fn val(value: i64, used_math: bool) -> Want {
    Want::Value(value, used_math)
}

#[test]
fn classifies_messages() {
    let cases: &[(&str, bool, bool, Want)] = &[
        ("hello", false, true, Want::Ignore),
        ("5", false, true, val(5, false)),
        ("  5  ", false, true, val(5, false)),
        ("5 hello", false, true, Want::Ignore),
        ("5 hello", true, true, val(5, false)),
        ("2 x 3 nice", true, true, val(6, true)),
        ("5hello", true, true, Want::Ignore),
        ("hi 5", true, true, Want::Ignore),
        ("1,000", false, true, Want::Ignore),
        ("7/2", false, true, Want::Error(MathError::NotExact)),
        ("5 +", false, true, Want::Error(MathError::Syntax)),
        ("5 + wow", true, true, val(5, false)),
        ("1 000", true, true, Want::Ignore),
        ("1 000", false, true, Want::Ignore),
        ("5 99999999999999999999", true, true, Want::Ignore),
        ("5 \u{e9}", true, true, val(5, false)),
        ("5\u{1f389}", true, true, Want::Ignore),
        ("5 min", true, true, val(5, false)),
        ("10 min left", true, true, val(10, false)),
        ("5 min", false, true, Want::Error(MathError::Syntax)),
        ("5!", false, true, Want::Either(5, 120)),
        ("3!", true, true, Want::Either(3, 6)),
        ("2!", false, true, val(2, false)),
        ("3! lol", true, true, Want::Either(3, 6)),
        ("5!!!", true, true, val(5, false)),
        ("5!", false, false, val(5, false)),
        ("(3)!", false, true, val(6, true)),
        ("3!+1", false, true, val(7, true)),
        ("**5**", false, true, val(5, false)),
        ("*5*", false, true, val(5, false)),
        ("||12||", false, false, val(12, false)),
        ("**", false, true, Want::Ignore),
        ("21! lol", true, true, val(21, false)),
        ("2+2", false, false, Want::Ignore),
        ("4", false, false, val(4, false)),
        ("4 yay", true, false, val(4, false)),
        ("04", false, false, Want::Ignore),
        ("0", false, false, val(0, false)),
        ("3.5+0.5", false, true, val(4, true)),
        ("1.5*2 nice", true, true, val(3, true)),
        ("7/2+1/2", false, true, val(4, true)),
        ("5 e", false, true, Want::Error(MathError::Syntax)),
        ("5 e", true, true, val(5, false)),
        (r"\log_2 256", false, true, val(8, true)),
        ("log 10 minutes left", true, true, Want::Ignore),
        ("7 - e", true, true, val(7, false)),
    ];
    for (content, talking, math, expected) in cases {
        assert_eq!(
            want(classify(content, NumberSystem::Decimal, *talking, *math)),
            *expected,
            "{content}"
        );
    }
}

#[test]
fn classifies_latex() {
    let cases: &[(&str, bool, bool, Want)] = &[
        (r"$\sqrt[3]{27}$", false, true, val(3, true)),
        (r"\frac{8}{2}", false, true, val(4, true)),
        (r"$\frac{8}{2}$ nice", true, true, val(4, true)),
        (r"\frac{8}{2} nice", true, true, val(4, true)),
        (r"$\frac{8}{2}$ nice", false, true, Want::Ignore),
        ("5 ||lol||", true, true, val(5, false)),
        ("5 |nice|", true, true, val(5, false)),
        ("5 {ish}", true, true, val(5, false)),
        (r"5 \:D", true, true, val(5, false)),
        ("||-6|| hehe", true, true, Want::Ignore),
        ("||-5||+10", false, true, Want::Ignore),
        ("$5 is cheap", true, true, Want::Ignore),
        ("$5$", false, true, val(5, false)),
        (r"\frac{7}{2}", false, true, Want::Error(MathError::NotExact)),
        (r"\foo 5", false, true, Want::Ignore),
        (r"5 \foo", true, true, val(5, false)),
        (r"2 \* 3", false, true, val(6, true)),
        (r"`$2^{10}$`", false, true, val(1024, true)),
        (r"\frac{8}{2}", false, false, Want::Ignore),
    ];
    for (content, talking, math, expected) in cases {
        assert_eq!(
            want(classify(content, NumberSystem::Decimal, *talking, *math)),
            *expected,
            "{content}"
        );
    }
    let long = format!("{}0", r"\frac{1}{1}+".repeat(10));
    assert_eq!(
        want(classify(&long, NumberSystem::Decimal, false, true)),
        val(10, true)
    );
}

#[test]
fn long_trailing_text_is_ignored_when_talking() {
    let content = format!("5 {}", "a".repeat(3000));
    assert_eq!(
        want(classify(&content, NumberSystem::Decimal, true, true)),
        val(5, false)
    );
}

#[test]
fn ignores_oversized_expression() {
    let long = "1+".repeat(100);
    assert_eq!(
        want(classify(&long, NumberSystem::Decimal, false, true)),
        Want::Ignore
    );
}

#[test]
fn negative_plain_literals() {
    assert_eq!(
        want(classify("-5", NumberSystem::Decimal, false, false)),
        val(-5, false)
    );
    assert_eq!(
        want(classify("-5!", NumberSystem::Decimal, false, true)),
        Want::Either(-5, -120)
    );
}

#[test]
fn oversized_base36_is_ignored() {
    let long = "z".repeat(64);
    assert_eq!(
        want(classify(&long, NumberSystem::Base36, false, false)),
        Want::Ignore
    );
}

#[test]
fn other_systems() {
    let cases: &[(&str, NumberSystem, bool, Want)] = &[
        ("ff", NumberSystem::Hex, false, Want::Guess(255)),
        ("ff!", NumberSystem::Hex, false, Want::Guess(255)),
        ("bad", NumberSystem::Hex, false, Want::Guess(2989)),
        ("1f", NumberSystem::Hex, false, val(31, false)),
        ("hello", NumberSystem::Hex, false, Want::Ignore),
        ("-0x0", NumberSystem::Hex, false, Want::Ignore),
        ("lol", NumberSystem::Letters, false, Want::Guess(8_514)),
        ("XIV", NumberSystem::Roman, false, Want::Guess(14)),
        ("twenty one is next", NumberSystem::Words, true, Want::Guess(21)),
        ("twenty one.", NumberSystem::Words, true, Want::Guess(21)),
        ("twenty one hundred", NumberSystem::Words, true, Want::Ignore),
        ("twenty one is next", NumberSystem::Words, false, Want::Ignore),
        ("abc", NumberSystem::Letters, false, Want::Guess(731)),
        ("1 + 1", NumberSystem::Hex, false, Want::Ignore),
    ];
    for (content, system, talking, expected) in cases {
        assert_eq!(
            want(classify(content, *system, *talking, true)),
            *expected,
            "{content}"
        );
    }
}

#[test]
fn tenths_and_time_and_base64() {
    let tenths = |content: &str, talking, math| {
        want(classify(content, NumberSystem::Tenths, talking, math))
    };
    assert_eq!(tenths("0.1+0.2", false, true), val(3, true));
    assert_eq!(tenths("1.5", false, true), val(15, false));
    assert_ne!(tenths("1.55", false, true), val(15, false));
    assert_ne!(tenths("1.55", false, true), val(16, false));
    assert_eq!(tenths("1.5", false, false), val(15, false));
    assert_eq!(tenths("1.5 nice", true, true), val(15, false));
    assert_eq!(
        want(classify("12:30", NumberSystem::Time, false, true)),
        val(750, false)
    );
    assert_eq!(
        want(classify("MTMzNw==", NumberSystem::Base64, false, true)),
        val(1337, false)
    );
}
