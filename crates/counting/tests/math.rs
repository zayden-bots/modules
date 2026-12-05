use counting::math::{Evaluated, MathError, clean_prefix_len, evaluate};

fn value(input: &str) -> Result<i64, MathError> {
    evaluate(input).map(|e| e.value)
}

#[test]
fn plain_number_is_not_math() {
    assert_eq!(evaluate("5"), Ok(Evaluated { value: 5, used_math: false }));
    assert_eq!(evaluate("0x1F"), Ok(Evaluated { value: 31, used_math: true }));
}

#[test]
fn evaluates_expressions() {
    let cases: &[(&str, i64)] = &[
        ("0x1F", 31),
        ("0b101", 5),
        ("0o17", 15),
        ("2+3*4", 14),
        ("(2+3)*4", 20),
        ("[2+3]*4", 20),
        ("2 x 3", 6),
        ("2X3", 6),
        ("2\u{d7}3", 6),
        ("2\u{b7}3", 6),
        ("8\u{f7}2", 4),
        ("7 mod 3", 1),
        ("7%3", 1),
        ("2^10", 1024),
        ("2**10", 1024),
        ("2^3^2", 512),
        ("-2^2", -4),
        ("5!", 120),
        ("-3!", -6),
        ("2^3!", 64),
        ("sqrt(25)", 5),
        ("SQRT(25)", 5),
        ("cbrt(-27)", -3),
        ("abs(-4)", 4),
        ("min(3,1,2)", 1),
        ("max(3,1,2)", 3),
        ("gcd(12,18)", 6),
        ("lcm(4,6)", 12),
        ("lcm(0,5)", 0),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Ok(expected), "{input}");
    }
}

#[test]
fn reports_errors() {
    let cases: &[(&str, MathError)] = &[
        ("7/2", MathError::NotExact),
        ("1/0", MathError::DivideByZero),
        ("5%0", MathError::DivideByZero),
        ("sqrt(2)", MathError::NotExact),
        ("sqrt(-4)", MathError::Domain),
        ("cbrt(2)", MathError::NotExact),
        ("21!", MathError::Factorial),
        ("(-1)!", MathError::Factorial),
        ("2^64", MathError::Exponent),
        ("2^-1", MathError::Exponent),
        ("9^9^9", MathError::Exponent),
        ("3037000500*3037000500", MathError::Overflow),
        ("9223372036854775807+1", MathError::Overflow),
        ("-9223372036854775807-1-1", MathError::Overflow),
        ("(-9223372036854775807-1)/-1", MathError::Overflow),
        ("abs(-9223372036854775807-1)", MathError::Overflow),
        ("99999999999999999999", MathError::Lex),
        ("05", MathError::Lex),
        ("2(3)", MathError::Syntax),
        ("5+", MathError::Syntax),
        ("(3", MathError::Syntax),
        ("(3]", MathError::Syntax),
        ("sqrt 4", MathError::Syntax),
        ("min()", MathError::Syntax),
        ("gcd(4)", MathError::Arity),
        ("sqrt(4,9)", MathError::Arity),
        ("hello", MathError::Lex),
        ("0x8000000000000000", MathError::Lex),
        ("(-9223372036854775807-1)%-1", MathError::Overflow),
        ("gcd(-9223372036854775807-1,0)", MathError::Overflow),
        ("lcm(-9223372036854775807-1,1)", MathError::Overflow),
        ("\u{661}\u{662}", MathError::Lex),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Err(expected), "{input}");
    }
}

#[test]
fn rejects_bombs() {
    let nested = |n: usize| format!("{}1{}", "(".repeat(n), ")".repeat(n));
    assert_eq!(value(&nested(17)), Err(MathError::TooComplex));
    assert_eq!(value(&nested(16)), Ok(1));
    assert_eq!(value(&"1+".repeat(60).add_one()), Err(MathError::TooComplex));
    let many_tokens = format!("{}1", "1+".repeat(32));
    assert_eq!(value(&many_tokens), Err(MathError::TooComplex));
    assert_eq!(value(&format!("{}1", "-".repeat(60))), Ok(1));
    let nested_calls = format!("{}4{}", "sqrt(".repeat(17), ")".repeat(17));
    assert_eq!(value(&nested_calls), Err(MathError::TooComplex));
}

#[test]
fn rejects_malformed_radix_literals() {
    assert!(evaluate("0b12").is_err());
    assert!(evaluate("0x").is_err());
}

#[test]
fn handles_extreme_roots_and_whitespace() {
    assert_eq!(value("cbrt(-9223372036854775807-1)"), Ok(-2_097_152));
    assert_eq!(value("1\u{a0}+\u{a0}1"), Ok(2));
}

trait AddOne {
    fn add_one(self) -> String;
}

impl AddOne for String {
    fn add_one(mut self) -> String {
        self.push('1');
        self
    }
}

#[test]
fn clean_prefix() {
    assert_eq!(clean_prefix_len("5 hello"), 2);
    assert_eq!(clean_prefix_len("5"), 1);
}
