use counting::math::{MathError, clean_prefix_len, evaluate};

fn value(input: &str) -> Result<i64, MathError> {
    evaluate(input).map(|e| e.value)
}

#[test]
fn plain_number_is_not_math() {
    let shape = |input| evaluate(input).map(|e| (e.value, e.used_math()));
    assert_eq!(shape("5"), Ok((5, false)));
    assert_eq!(shape("0x1F"), Ok((31, true)));
    assert_eq!(shape("5.0"), Ok((5, true)));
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
        ("(-9223372036854775807-1)%-1", 0),
        ("7/2+1/2", 4),
        ("1.5*2", 3),
        ("0.25*8", 2),
        (".5*4", 2),
        ("0.(3)*3", 1),
        ("1.2(34)*495", 611),
        ("2^-1*4", 2),
        ("8^(1/3)", 2),
        ("4^(3/2)", 8),
        ("(-8)^(1/3)", -2),
        ("sqrt(9/4)*2", 3),
        ("cbrt(27/8)*2", 3),
        ("\u{bd}+\u{bd}", 1),
        ("1\u{bd}*2", 3),
        ("7.5%2*2", 3),
        ("-7%3", -1),
        ("7%-3", 1),
        ("abs(-1/2)*2", 1),
        ("min(1/2,1/3)*6", 2),
        ("21!/20!", 21),
        ("33!/32!", 33),
        ("0^0", 1),
        ("5.0", 5),
        ("2^126/2^125", 2),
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
        ("21!", MathError::Overflow),
        ("(-1)!", MathError::Factorial),
        ("2^64", MathError::Overflow),
        ("2^-1", MathError::NotExact),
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
        ("gcd(-9223372036854775807-1,0)", MathError::Overflow),
        ("lcm(-9223372036854775807-1,1)", MathError::Overflow),
        ("\u{661}\u{662}", MathError::Lex),
        ("1/3", MathError::NotExact),
        ("gcd(1/2,1)", MathError::NotExact),
        ("(1/2)!", MathError::Factorial),
        ("34!", MathError::Factorial),
        ("0^-1", MathError::DivideByZero),
        ("(-4)^(1/2)", MathError::Domain),
        ("2^(1/2)", MathError::NotExact),
        ("2^128", MathError::Exponent),
        ("2^127", MathError::Overflow),
        ("2^(1/128)", MathError::Exponent),
        ("5.", MathError::Lex),
        ("1.5.2", MathError::Syntax),
        ("05.5", MathError::Lex),
        ("0.1234567890123456789", MathError::Lex),
        ("1.(", MathError::Lex),
        ("1.5\u{bd}", MathError::Lex),
        (".5\u{bd}", MathError::Lex),
        ("0x1\u{bd}", MathError::Lex),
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
    let many_tokens = format!("{}1", "1+".repeat(48));
    assert_eq!(value(&many_tokens), Err(MathError::TooComplex));
    assert_eq!(value(&format!("{}1", "1+".repeat(47))), Ok(48));
    let braced = |n: usize| format!("{}1{}", "{".repeat(n), "}".repeat(n));
    assert_eq!(value(&braced(17)), Err(MathError::TooComplex));
    assert_eq!(value(&braced(16)), Ok(1));
    assert_eq!(value(&format!("{}1", "1+".repeat(100))), Err(MathError::TooComplex));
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
    assert_eq!(clean_prefix_len(r"\frac{8}{2} \foo"), 12);
    assert_eq!(clean_prefix_len("$5$ nice"), 4);
    assert_eq!(clean_prefix_len("$5 nice"), 0);
    assert_eq!(clean_prefix_len(r"$\foo$ 5"), 0);
    assert_eq!(clean_prefix_len("  $5$  "), 7);
    assert_eq!(clean_prefix_len("5 ||lol||"), 2);
    assert_eq!(clean_prefix_len("5 {ish}"), 2);
    assert_eq!(clean_prefix_len(r"5 \:D"), 2);
    assert_eq!(clean_prefix_len("5hello"), 0);
}

#[test]
fn evaluates_latex() {
    let cases: &[(&str, i64)] = &[
        (r"\frac{8}{2}", 4),
        (r"$\sqrt[3]{27}$", 3),
        (r"\left(3+4\right)\cdot 2", 14),
        (r"2^{10}", 1024),
        (r"\frac12+\frac12", 1),
        (r"0.\overline{3}\times 3", 1),
        (r"$$2+2$$", 4),
        (r"\(2+2\)", 4),
        (r"\[2+2\]", 4),
        (r"  $ 2+2 $   ", 4),
        (r"\dfrac{9}{3}", 3),
        (r"\tfrac{9}{3}", 3),
        (r"\frac 1 2*4", 2),
        (r"\frac1{2}*4", 2),
        (r"\frac{1}2*4", 2),
        (r"\frac{\frac12}{\frac14}", 2),
        (r"\frac{8}{2}^2", 16),
        (r"\sqrt{16}", 4),
        (r"\sqrt[3]{-27}", -3),
        (r"\sqrt[1]{5}", 5),
        (r"\sqrt{\frac{9}{4}}*2", 3),
        ("sqrt[9]", 3),
        ("sqrt{9}", 3),
        (r"6\div 2", 3),
        (r"2\times3", 6),
        ("|-3|", 3),
        (r"\lvert -3 \rvert", 3),
        (r"\left|-3\right|", 3),
        (r"\left\lvert -3 \right\rvert", 3),
        ("| |-2|-|-5| |", 3),
        (r"\min(3,1)", 1),
        (r"\max(3,1)", 3),
        (r"\gcd(12,18)", 6),
        (r"\operatorname{lcm}(4,6)", 12),
        (r"2\,+\;2\:+\!2\quad+2", 8),
        (r"2\qquad+\ 2", 4),
        (r"2\*3", 6),
        (r"2\*\*3", 8),
        (r"2\**3", 8),
        (r"2*\*3", 8),
        (r"1.2\overline{34}*495", 611),
        (r".\overline{3}*3", 1),
        (".(3)*3", 1),
        (r"\frac{1}{2}\cdot\frac{4}{1}", 2),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Ok(expected), "{input}");
    }
    assert_eq!(evaluate("$5$").map(|e| (e.value, e.used_math())), Ok((5, false)));
    assert_eq!(evaluate("{5}").map(|e| e.used_math()), Ok(true));
    let long = format!("{}0", r"\frac{1}{1}+".repeat(10));
    assert_eq!(long.len(), 121);
    assert_eq!(value(&long), Ok(10));
}

#[test]
fn evaluates_functions() {
    let cases: &[(&str, i64)] = &[
        (r"\left(\log_2 256\right)\cdot 5 + 1", 41),
        (r"$\log_{10} 1000$", 3),
        ("log(100)", 2),
        ("log_4(8) * 2", 3),
        (r"\log_{1/2} 8", -3),
        ("ln(e^5)", 5),
        (r"e^{\ln 7}", 7),
        ("exp(ln(3))", 3),
        (r"\ln 2 + \ln 3 - \ln 6", 0),
        (r"\ln 8 / \ln 2", 3),
        (r"2\cdot\sin(\pi/6)", 1),
        (r"\cos\pi", -1),
        ("tan(pi/4)", 1),
        (r"\sin(\pi)", 0),
        (r"6*\arcsin(1/2)/\pi", 1),
        (r"4*\arctan(1)/\pi", 1),
        (r"4*\cosh(\ln 2)", 5),
        (r"\sinh(0)", 0),
        (r"3*\arccos(1/2)/\pi", 1),
        ("\u{3c0}/pi", 1),
        (r"\mathrm{e}/e", 1),
        (r"\operatorname{floor}(7/2)", 3),
        (r"\lfloor \pi \rfloor", 3),
        ("floor(e^3)", 20),
        ("floor(e^-1)", 0),
        ("ceil(7/2)", 4),
        ("round(5/2)", 3),
        ("round(-5/2)", -3),
        (r"\left\lceil 2\cdot\pi \right\rceil", 7),
        (r"\left\{3+4\right\}\cdot 2", 14),
        (r"\left\{5\right\}", 5),
        ("e-e", 0),
        ("pi^0", 1),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Ok(expected), "{input}");
    }
}

#[test]
fn reports_function_errors() {
    let cases: &[(&str, MathError)] = &[
        ("sin(1)", MathError::Irrational),
        ("pi+1", MathError::Irrational),
        ("log_2(3)", MathError::Irrational),
        ("e*pi", MathError::Irrational),
        ("pi", MathError::Irrational),
        ("-e", MathError::Irrational),
        ("log(0)", MathError::Domain),
        ("ln(-1)", MathError::Domain),
        ("log_1(5)", MathError::Domain),
        ("log 10", MathError::Syntax),
        ("sin pi", MathError::Syntax),
        ("tan(pi/2)", MathError::Domain),
        ("arcsin(2)", MathError::Domain),
        (r"\log_2", MathError::Syntax),
        ("2_3", MathError::Syntax),
        ("sin(2,3)", MathError::Arity),
        ("floor(1,2)", MathError::Arity),
        (r"\_", MathError::Lex),
        (r"\mathrm{x}", MathError::Lex),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Err(expected), "{input}");
    }
}

#[test]
fn evaluates_reciprocal_trig() {
    let cases: &[(&str, i64)] = &[
        (r"\sec(\pi/3)", 2),
        (r"\csc(\pi/6)", 2),
        ("cot(pi/4)", 1),
        ("cot(pi/2)", 0),
        ("3*arcsec(2)/pi", 1),
        ("4*arccot(-1)/pi", -1),
        ("2*arccot(0)/pi", 1),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Ok(expected), "{input}");
    }
    assert_eq!(value("cot(0)"), Err(MathError::Domain));
    assert_eq!(value("sec(pi/2)"), Err(MathError::Domain));
    assert_eq!(value("arcsec(1/2)"), Err(MathError::Domain));
}

#[test]
fn evaluates_inverse_and_reciprocal_hyperbolic() {
    let cases: &[(&str, i64)] = &[
        (r"e^{arsinh(3/4)}", 2),
        ("exp(arcosh(5/4))", 2),
        ("exp(artanh(3/5))", 2),
        ("arcsinh(0)", 0),
        (r"5*\operatorname{sech}(\ln 2)", 4),
        (r"coth(\ln 3)*4", 5),
        ("exp(arcoth(5/3))", 2),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Ok(expected), "{input}");
    }
    assert_eq!(value("arcosh(0)"), Err(MathError::Domain));
    assert_eq!(value("artanh(1)"), Err(MathError::Domain));
    assert_eq!(value("artanh(1/3)"), Err(MathError::Irrational));
    assert_eq!(value("csch(0)"), Err(MathError::Domain));
}

#[test]
fn evaluates_binomials() {
    let cases: &[(&str, i64)] = &[
        (r"\binom{5}{2}", 10),
        (r"\binom52", 10),
        (r"{5 \choose 2}", 10),
        ("binom(10,3)", 120),
        ("10 choose 2 + 1", 120),
        ("binom(-1, 3)", -1),
        ("binom(1/2, 2)*8", -1),
        ("binom(3, 5)", 0),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Ok(expected), "{input}");
    }
    assert_eq!(value("binom(10^18, 5*10^17)"), Err(MathError::Overflow));
    assert!(matches!(value("binom(-1, 10^18)"), Ok(1) | Err(MathError::Overflow)));
    assert_eq!(value("binom(5, 1/2)"), Err(MathError::NotExact));
    assert_eq!(value("2 choose"), Err(MathError::Syntax));
}

#[test]
fn evaluates_gamma_beta_zeta() {
    let cases: &[(&str, i64)] = &[
        (r"\Gamma(5)", 24),
        (r"\Gamma(1/2)^2/\pi", 1),
        (r"\Gamma(3/2)^2*4/pi", 1),
        ("beta(1/2,1/2)/pi", 1),
        ("beta(1/2,1)", 2),
        ("1/beta(2,3)", 12),
        (r"-1/\zeta(-1)", 12),
        ("zeta(0)*-2", 1),
        ("zeta(-2)", 0),
        ("6*zeta(2)/pi^2", 1),
        ("90*zeta(4)/pi^4", 1),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Ok(expected), "{input}");
    }
    assert_eq!(value("gamma(0)"), Err(MathError::Domain));
    assert_eq!(value("gamma(1/3)"), Err(MathError::Irrational));
    assert_eq!(value("zeta(1)"), Err(MathError::Domain));
    assert_eq!(value("zeta(3)"), Err(MathError::Irrational));
    assert_eq!(value("beta(1,2,3)"), Err(MathError::Arity));
    assert_eq!(value(r"\gamma(2)"), Err(MathError::Lex));
}

#[test]
fn evaluates_lambert_w() {
    let cases: &[(&str, i64)] = &[
        ("lambertw(e)", 1),
        ("lambertw(2*e^2)", 2),
        ("lambertw(-1/e)", -1),
        ("lambertw(0)", 0),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Ok(expected), "{input}");
    }
    assert_eq!(value("lambertw(-1)"), Err(MathError::Domain));
    assert_eq!(value("lambertw(-pi^100)"), Err(MathError::Irrational));
    assert_eq!(value("lambertw(-e^{-200})"), Err(MathError::Irrational));
    assert_eq!(value("asech(1/e)"), Err(MathError::Irrational));
    assert_eq!(value("gamma(40)"), Err(MathError::Overflow));
    assert_eq!(value(r"\operatorname{W}(e)"), Ok(1));
    assert_eq!(value("lambertw(1)"), Err(MathError::Irrational));
}

#[test]
fn evaluates_monomials() {
    assert_eq!(value("floor(1/e)"), Ok(0));
    assert_eq!(value("floor(pi^2)"), Ok(9));
    assert_eq!(value("-e+e"), Ok(0));
    assert_eq!(value("2e"), Err(MathError::Syntax));
}

#[test]
fn rejects_function_bombs() {
    let nested_ln = format!("{}2", r"\ln ".repeat(17));
    assert_eq!(value(&nested_ln), Err(MathError::TooComplex));
    let nested_sin = format!("{}1{}", "sin(".repeat(17), ")".repeat(17));
    assert_eq!(value(&nested_sin), Err(MathError::TooComplex));
    let nested_sin = format!("{}0{}", "sin(".repeat(16), ")".repeat(16));
    assert_eq!(value(&nested_sin), Ok(0));
    let nested_ln = format!("{}1", r"\ln ".repeat(16));
    assert_eq!(value(&nested_ln), Err(MathError::Domain));
    assert_eq!(value("e^{9999999999}"), Err(MathError::Irrational));
    assert!(value("floor(e^{200})").is_err());
    assert!(value("e^{2^62}^{4}").is_err());
}

#[test]
fn reports_latex_errors() {
    let cases: &[(&str, MathError)] = &[
        (r"\foo", MathError::Lex),
        ("||-2|-|-5||", MathError::Lex),
        ("||5", MathError::Lex),
        (r"\Frac{1}{2}", MathError::Lex),
        (r"\frac{1}", MathError::Syntax),
        (r"\frac{1}{0}", MathError::DivideByZero),
        (r"\frac123", MathError::Syntax),
        (r"\frac{1}{2}", MathError::NotExact),
        (r"\sqrt4", MathError::Syntax),
        (r"\sqrt{2}", MathError::NotExact),
        (r"\sqrt{-4}", MathError::Domain),
        (r"\sqrt[0]{4}", MathError::Exponent),
        (r"\sqrt[128]{4}", MathError::Exponent),
        (r"\sqrt[-2]{4}", MathError::Exponent),
        (r"\sqrt[1/2]{4}", MathError::NotExact),
        (r"\sqrt[3]", MathError::Syntax),
        ("$5", MathError::Lex),
        ("$5$6", MathError::Lex),
        ("$5$ 6", MathError::Lex),
        (r"\(5", MathError::Lex),
        ("5$", MathError::Lex),
        (r"\left5", MathError::Lex),
        ("|3", MathError::Syntax),
        (r"\lvert 3|", MathError::Syntax),
        ("3|", MathError::Syntax),
        ("{3", MathError::Syntax),
        ("{3)", MathError::Syntax),
        ("}", MathError::Syntax),
        (r"\operatorname{foo}(1)", MathError::Lex),
        (r"\operatorname{lcm}", MathError::Syntax),
        (r"\operatorname lcm(1,2)", MathError::Lex),
        (r"\overline{3}", MathError::Lex),
        (r"0.\overline{}", MathError::Lex),
        (r"0.\overline{3", MathError::Lex),
        (r"2\_3", MathError::Lex),
        (r"2\~3", MathError::Lex),
        (r"2\\3", MathError::Lex),
        ("2\\", MathError::Lex),
    ];
    for &(input, expected) in cases {
        assert_eq!(value(input), Err(expected), "{input}");
    }
}
