use counting::math::evaluate;
use counting::render::{math_svg, render_math};

fn latex(input: &str) -> Option<String> {
    let evaluated = evaluate(input).ok()?;
    Some(evaluated.expr?.to_latex(evaluated.value))
}

#[test]
fn typesets_expressions() {
    let cases: &[(&str, &str)] = &[
        ("7/2+1/2", r"\frac{7}{2}+\frac{1}{2}=4"),
        (r"\frac{10}{2}", r"\frac{10}{2}=5"),
        (r"\frac12+\frac12", r"\frac{1}{2}+\frac{1}{2}=1"),
        ("0.(3)*3", r"0.\overline{3}\cdot 3=1"),
        (r"0.\overline{3}*3", r"0.\overline{3}\cdot 3=1"),
        ("0.1(6)*6", r"0.1\overline{6}\cdot 6=1"),
        ("1.50*2", r"1.50\cdot 2=3"),
        (".5*4", r".5\cdot 4=2"),
        ("5.0", "5.0=5"),
        ("0x1F", r"\mathrm{0x1f}=31"),
        ("0b101", r"\mathrm{0b101}=5"),
        ("0o17", r"\mathrm{0o17}=15"),
        ("1½*2", r"1\frac{1}{2}\cdot 2=3"),
        ("½*4", r"\frac{1}{2}\cdot 4=2"),
        ("½^2*4", r"\left(\frac{1}{2}\right)^{2}\cdot 4=1"),
        (r"\frac{1}{2}^2*4", r"\left(\frac{1}{2}\right)^{2}\cdot 4=1"),
        (r"\frac{4}{2}!", r"\left(\frac{4}{2}\right)!=2"),
        (r"$\sqrt[3]{27}$", r"\sqrt[3]{27}=3"),
        (r"\sqrt{16}", r"\sqrt{16}=4"),
        ("sqrt(16)", r"\sqrt{16}=4"),
        ("cbrt(27)", r"\sqrt[3]{27}=3"),
        ("(3+4)*2", r"\left(3+4\right)\cdot 2=14"),
        ("[1+2]/3", r"\frac{\left[1+2\right]}{3}=1"),
        ("{2+3}*2", r"\left(2+3\right)\cdot 2=10"),
        ("{5}", r"\left(5\right)=5"),
        (r"\lvert -5 \rvert", r"\left|-5\right|=5"),
        ("abs(-5)", r"\left|-5\right|=5"),
        ("5!", "5!=120"),
        ("min(3,4)", r"\min(3,4)=3"),
        (r"\max(3,4)", r"\max(3,4)=4"),
        ("gcd(12,18)", r"\gcd(12,18)=6"),
        ("lcm(4,6)", r"\operatorname{lcm}(4,6)=12"),
        ("17%5", r"17\;\mathrm{mod}\;5=2"),
        ("17 mod 5", r"17\;\mathrm{mod}\;5=2"),
        ("2^10", "2^{10}=1024"),
        ("2^-1*4", r"2^{-1}\cdot 4=2"),
        (r"2 \times 3", r"2\cdot 3=6"),
        (r"6 \div 2", r"\frac{6}{2}=3"),
        ("+3+2", "+3+2=5"),
        ("5--3", r"5-\left(-3\right)=8"),
        ("-(-5)", r"-\left(-5\right)=5"),
        ("10-15", "10-15=-5"),
        ("10%4+3", r"\left(10\;\mathrm{mod}\;4\right)+3=5"),
        ("3+10%4", r"3+\left(10\;\mathrm{mod}\;4\right)=5"),
        ("3*10%7", r"\left(3\cdot 10\right)\;\mathrm{mod}\;7=2"),
        ("$3!!$", r"\left(3!\right)!=720"),
        (r"\sqrt[\sqrt[3]{8}]{64}", r"\sqrt[{\sqrt[3]{8}}]{64}=8"),
        (r"\sqrt[[2]]{4}", r"\sqrt[{\left[2\right]}]{4}=2"),
        (r"\log_2 256", r"\log_{2}\left(256\right)=8"),
        (r"\lfloor\pi\rfloor", r"\left\lfloor \pi\right\rfloor=3"),
        (r"\sin(\pi/6)*2", r"\sin\left(\frac{\pi}{6}\right)\cdot 2=1"),
        (r"\left\{1\right\}", r"\left\{1\right\}=1"),
        (r"e^{\ln 7}", r"e^{\left(\ln\left(7\right)\right)}=7"),
        ("round(5/2)", r"\operatorname{round}\left(\frac{5}{2}\right)=3"),
        (r"\lceil 7/2\rceil", r"\left\lceil \frac{7}{2}\right\rceil=4"),
        (r"4*\arctan(1)/\pi", r"\frac{4\cdot \arctan\left(1\right)}{\pi}=1"),
        (r"\binom{5}{2}", r"\binom{5}{2}=10"),
        (r"{5 \choose 2}", r"\binom{5}{2}=10"),
        (r"\Gamma(5)", r"\Gamma\left(5\right)=24"),
        (
            "3*arcsec(2)/pi",
            r"\frac{3\cdot \operatorname{arcsec}\left(2\right)}{\pi}=1",
        ),
        (r"-1/\zeta(-1)", r"\frac{-1}{\zeta\left(-1\right)}=12"),
        ("beta(1/2,1)", r"\mathrm{B}\left(\frac{1}{2},1\right)=2"),
    ];
    for (input, expected) in cases {
        let out = latex(input);
        assert_eq!(out.as_deref(), Some(*expected), "{input}");
        assert!(math_svg(expected).is_ok(), "{expected}");
    }
}

#[test]
fn plain_literals_have_no_expr() {
    assert!(evaluate("5").is_ok_and(|e| e.expr.is_none()));
    assert!(evaluate("$5$").is_ok_and(|e| e.expr.is_none()));
}

#[test]
fn renderer_rejects_bad_latex() {
    assert!(math_svg(r"\binomx{").is_err());
}

#[tokio::test]
async fn render_math_returns_png() {
    if zayden_graphics::Renderer::shared().is_err() {
        return;
    }
    let png = render_math(r"\frac{\sqrt{16}}{2}+1.5=3.5").await;
    assert!(png.as_ref().is_ok_and(|b| b.starts_with(&[0x89, b'P', b'N', b'G'])));
    if let (Ok(bytes), Ok(path)) = (png, std::env::var("COUNTING_SAMPLE_PNG")) {
        assert!(std::fs::write(path, bytes).is_ok());
    }
}
