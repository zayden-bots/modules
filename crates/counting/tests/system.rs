use counting::system::NumberSystem;

const WORDS_MAX: &str = "nine quintillion two hundred twenty-three quadrillion three hundred seventy-two trillion thirty-six billion eight hundred fifty-four million seven hundred seventy-five thousand eight hundred seven";

const fn positional() -> [NumberSystem; 5] {
    [
        NumberSystem::Decimal,
        NumberSystem::Binary,
        NumberSystem::Octal,
        NumberSystem::Hex,
        NumberSystem::Base36,
    ]
}

#[test]
fn positive_round_trip() {
    for system in NumberSystem::ALL {
        for n in 1..=10_000 {
            if system.represents(n) {
                assert_eq!(
                    system.parse(&system.format(n)),
                    Some(n),
                    "{system:?} {n}"
                );
            }
        }
    }
}

#[test]
fn non_positive_round_trip() {
    let systems = positional().into_iter().chain([NumberSystem::Words]);
    for system in systems {
        for n in -10_000..=0 {
            assert_eq!(system.parse(&system.format(n)), Some(n), "{system:?} {n}");
        }
    }
}

#[test]
fn extremes_round_trip() {
    for system in positional() {
        assert_eq!(system.parse(&system.format(i64::MAX)), Some(i64::MAX));
        assert_eq!(system.parse(&system.format(i64::MIN)), Some(i64::MIN));
    }
    for system in [NumberSystem::Letters, NumberSystem::Words] {
        assert_eq!(system.parse(&system.format(i64::MAX)), Some(i64::MAX));
    }
}

#[test]
fn db_names_round_trip() {
    for system in NumberSystem::ALL {
        assert_eq!(NumberSystem::from_db(system.as_db()), Some(system));
    }
    assert_eq!(NumberSystem::from_db("nope"), None);
}

#[test]
fn roman() {
    let roman = NumberSystem::Roman;
    assert!(!roman.represents(0));
    assert!(!roman.represents(4000));
    for bad in ["IIII", "VX", "IC", "MMMM", ""] {
        assert_eq!(roman.parse(bad), None, "{bad}");
    }
    assert_eq!(roman.parse("mcmxciv"), Some(1994));
    assert_eq!(roman.format(3999), "MMMCMXCIX");
}

#[test]
fn letters() {
    let letters = NumberSystem::Letters;
    let cases = [
        ("a", 1),
        ("z", 26),
        ("aa", 27),
        ("az", 52),
        ("ba", 53),
        ("zz", 702),
        ("aaa", 703),
    ];
    for (text, n) in cases {
        assert_eq!(letters.parse(text), Some(n), "{text}");
        assert_eq!(letters.format(n), text);
    }
    assert_eq!(letters.parse("a1"), None);
}

#[test]
fn words_accept() {
    let words = NumberSystem::Words;
    let cases = [
        ("one hundred and twenty-three", 123),
        ("One Hundred Twenty Three", 123),
        ("one hundred twenty-three", 123),
        ("zero", 0),
        ("minus five", -5),
        ("negative five", -5),
        (WORDS_MAX, i64::MAX),
    ];
    for (text, n) in cases {
        assert_eq!(words.parse(text), Some(n), "{text}");
    }
    assert_eq!(words.format(1_000_001), "one million one");
    assert_eq!(words.format(7_000), "seven thousand");
    assert_eq!(words.format(-15), "minus fifteen");
}

#[test]
fn words_reject() {
    let words = NumberSystem::Words;
    let cases = [
        "twelve hundred",
        "one thousand thousand",
        "five one",
        "and five",
        "hundred",
        "one hundred and",
        "zero zero",
        "minus zero",
        "eleventy",
    ];
    for text in cases {
        assert_eq!(words.parse(text), None, "{text}");
    }
}

#[test]
fn positional_rules() {
    assert_eq!(NumberSystem::Hex.parse("FF"), Some(255));
    assert_eq!(NumberSystem::Hex.parse("0xff"), Some(255));
    assert_eq!(NumberSystem::Hex.parse("0XFF"), Some(255));
    for bad in ["0ff", "00", "-0", " ff"] {
        assert_eq!(NumberSystem::Hex.parse(bad), None, "{bad}");
    }
    assert_eq!(NumberSystem::Binary.parse("0b101"), Some(5));
    assert_eq!(NumberSystem::Octal.parse("0o17"), Some(15));
    assert_eq!(NumberSystem::Base36.parse("zz"), Some(1295));
    assert_eq!(NumberSystem::Decimal.parse("012"), None);
    assert_eq!(NumberSystem::Decimal.parse("-12"), Some(-12));
}
