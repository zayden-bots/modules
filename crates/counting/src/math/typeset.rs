use super::lex::{Const, Func, NumForm};
use super::parse::{BinOp, Delim, Expr};

fn wrapped(out: &mut String, expr: &Expr) {
    out.push_str("\\left(");
    write(out, expr);
    out.push_str("\\right)");
}

const fn is_signed(expr: &Expr) -> bool {
    matches!(expr, Expr::Pos(_) | Expr::Neg(_))
}

const fn needs_wrap(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Frac { .. }
            | Expr::Binary { .. }
            | Expr::Pos(_)
            | Expr::Neg(_)
            | Expr::Num { form: NumForm::Vulgar { .. }, .. }
    )
}

fn write_whole(out: &mut String, whole: Option<i64>) {
    if let Some(whole) = whole {
        out.push_str(&whole.to_string());
    }
}

fn write_form(out: &mut String, form: NumForm) {
    match form {
        NumForm::Int(n) => out.push_str(&n.to_string()),
        NumForm::Radix { radix, value } => {
            let text = match radix {
                16 => format!("\\mathrm{{0x{value:x}}}"),
                2 => format!("\\mathrm{{0b{value:b}}}"),
                _ => format!("\\mathrm{{0o{value:o}}}"),
            };
            out.push_str(&text);
        },
        NumForm::Decimal { whole, digits } => {
            write_whole(out, whole);
            out.push('.');
            if digits.short > 0 {
                let width = usize::from(digits.short);
                let text = format!("{:0>width$}", digits.fraction);
                out.push_str(&text);
            }
            if digits.long > 0 {
                let width = usize::from(digits.long);
                let text = format!("\\overline{{{:0>width$}}}", digits.repeat);
                out.push_str(&text);
            }
        },
        NumForm::Vulgar { whole, numer, denom } => {
            write_whole(out, whole);
            let text = format!("\\frac{{{numer}}}{{{denom}}}");
            out.push_str(&text);
        },
    }
}

fn write_args(out: &mut String, args: &[Expr]) {
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write(out, arg);
    }
}

fn write_binom(out: &mut String, n: &Expr, k: &Expr) {
    out.push_str("\\binom{");
    write(out, n);
    out.push_str("}{");
    write(out, k);
    out.push('}');
}

fn write_call(out: &mut String, func: Func, args: &[Expr]) {
    if let (Func::Binom, [n, k]) = (func, args) {
        return write_binom(out, n, k);
    }
    let (open, close) = match func {
        Func::Sqrt => ("\\sqrt{", "}"),
        Func::Cbrt => ("\\sqrt[3]{", "}"),
        Func::Abs => ("\\left|", "\\right|"),
        Func::Min => ("\\min(", ")"),
        Func::Max => ("\\max(", ")"),
        Func::Gcd => ("\\gcd(", ")"),
        Func::Lcm => ("\\operatorname{lcm}(", ")"),
        Func::Floor => ("\\left\\lfloor ", "\\right\\rfloor"),
        Func::Ceil => ("\\left\\lceil ", "\\right\\rceil"),
        Func::Round => ("\\operatorname{round}\\left(", "\\right)"),
        Func::Log => ("\\log\\left(", "\\right)"),
        Func::Ln => ("\\ln\\left(", "\\right)"),
        Func::Exp => ("\\exp\\left(", "\\right)"),
        Func::Sin => ("\\sin\\left(", "\\right)"),
        Func::Cos => ("\\cos\\left(", "\\right)"),
        Func::Tan => ("\\tan\\left(", "\\right)"),
        Func::Asin => ("\\arcsin\\left(", "\\right)"),
        Func::Acos => ("\\arccos\\left(", "\\right)"),
        Func::Atan => ("\\arctan\\left(", "\\right)"),
        Func::Sinh => ("\\sinh\\left(", "\\right)"),
        Func::Cosh => ("\\cosh\\left(", "\\right)"),
        Func::Tanh => ("\\tanh\\left(", "\\right)"),
        Func::Sec => ("\\sec\\left(", "\\right)"),
        Func::Csc => ("\\csc\\left(", "\\right)"),
        Func::Cot => ("\\cot\\left(", "\\right)"),
        Func::Coth => ("\\coth\\left(", "\\right)"),
        Func::Gamma => ("\\Gamma\\left(", "\\right)"),
        Func::Zeta => ("\\zeta\\left(", "\\right)"),
        Func::Beta => ("\\mathrm{B}\\left(", "\\right)"),
        Func::Asec => ("\\operatorname{arcsec}\\left(", "\\right)"),
        Func::Acsc => ("\\operatorname{arccsc}\\left(", "\\right)"),
        Func::Acot => ("\\operatorname{arccot}\\left(", "\\right)"),
        Func::Asinh => ("\\operatorname{arsinh}\\left(", "\\right)"),
        Func::Acosh => ("\\operatorname{arcosh}\\left(", "\\right)"),
        Func::Atanh => ("\\operatorname{artanh}\\left(", "\\right)"),
        Func::Sech => ("\\operatorname{sech}\\left(", "\\right)"),
        Func::Csch => ("\\operatorname{csch}\\left(", "\\right)"),
        Func::Asech => ("\\operatorname{arsech}\\left(", "\\right)"),
        Func::Acsch => ("\\operatorname{arcsch}\\left(", "\\right)"),
        Func::Acoth => ("\\operatorname{arcoth}\\left(", "\\right)"),
        Func::LambertW => ("\\operatorname{W}\\left(", "\\right)"),
        Func::Binom => ("\\operatorname{binom}\\left(", "\\right)"),
    };
    out.push_str(open);
    write_args(out, args);
    out.push_str(close);
}

fn write_frac(out: &mut String, numer: &Expr, denom: &Expr) {
    out.push_str("\\frac{");
    write(out, numer);
    out.push_str("}{");
    write(out, denom);
    out.push('}');
}

fn write_operand(out: &mut String, expr: &Expr, wrap: bool) {
    if wrap {
        wrapped(out, expr);
    } else {
        write(out, expr);
    }
}

const fn is_rem(expr: &Expr) -> bool {
    matches!(expr, Expr::Binary { op: BinOp::Rem, .. })
}

fn write_binary(out: &mut String, op: BinOp, lhs: &Expr, rhs: &Expr) {
    let sep = match op {
        BinOp::Div => return write_frac(out, lhs, rhs),
        BinOp::Choose => return write_binom(out, lhs, rhs),
        BinOp::Pow => {
            write_operand(out, lhs, needs_wrap(lhs));
            out.push_str("^{");
            write(out, rhs);
            out.push('}');
            return;
        },
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "\\cdot ",
        BinOp::Rem => "\\;\\mathrm{mod}\\;",
    };
    let mul_into_rem = matches!(op, BinOp::Rem)
        && matches!(lhs, Expr::Binary { op: BinOp::Mul, .. });
    write_operand(out, lhs, is_rem(lhs) || mul_into_rem);
    out.push_str(sep);
    write_operand(out, rhs, is_signed(rhs) || is_rem(rhs));
}

fn write_signed(out: &mut String, sign: char, inner: &Expr) {
    out.push(sign);
    write_operand(out, inner, is_signed(inner));
}

fn write_group(out: &mut String, delim: Delim, inner: &Expr) {
    if delim == Delim::Brace
        && matches!(inner, Expr::Binary { op: BinOp::Choose, .. })
    {
        return write(out, inner);
    }
    let (open, close) = match delim {
        Delim::Bracket => ("\\left[", "\\right]"),
        Delim::Curly => ("\\left\\{", "\\right\\}"),
        Delim::Paren | Delim::Brace => ("\\left(", "\\right)"),
    };
    out.push_str(open);
    write(out, inner);
    out.push_str(close);
}

fn write_root(out: &mut String, index: Option<&Expr>, radicand: &Expr) {
    out.push_str("\\sqrt");
    if let Some(index) = index {
        let plain = matches!(index, Expr::Num { form: NumForm::Int(_), .. });
        out.push_str(if plain { "[" } else { "[{" });
        write(out, index);
        out.push_str(if plain { "]" } else { "}]" });
    }
    out.push('{');
    write(out, radicand);
    out.push('}');
}

fn write_log(out: &mut String, base: Option<&Expr>, arg: &Expr) {
    out.push_str("\\log");
    if let Some(base) = base {
        out.push_str("_{");
        if let Expr::Group { delim: Delim::Brace, inner } = base {
            write(out, inner);
        } else {
            write(out, base);
        }
        out.push('}');
    }
    wrapped(out, arg);
}

fn write(out: &mut String, expr: &Expr) {
    match expr {
        Expr::Const(Const::Pi) => out.push_str("\\pi"),
        Expr::Const(Const::E) => out.push('e'),
        Expr::Log { base, arg } => write_log(out, base.as_deref(), arg),
        Expr::Num { form, .. } => write_form(out, *form),
        Expr::Pos(inner) => write_signed(out, '+', inner),
        Expr::Neg(inner) => write_signed(out, '-', inner),
        Expr::Group { delim, inner } => write_group(out, *delim, inner),
        Expr::Binary { op, lhs, rhs } => write_binary(out, *op, lhs, rhs),
        Expr::Frac { numer, denom } => write_frac(out, numer, denom),
        Expr::Factorial(inner) => {
            let wrap = needs_wrap(inner) || matches!(**inner, Expr::Factorial(_));
            write_operand(out, inner, wrap);
            out.push('!');
        },
        Expr::Call { func, args } => write_call(out, *func, args),
        Expr::Root { index, radicand } => {
            write_root(out, index.as_deref(), radicand);
        },
    }
}

pub(super) fn typeset(expr: &Expr, value: i64) -> String {
    let mut out = String::new();
    write(&mut out, expr);
    out.push('=');
    out.push_str(&value.to_string());
    out
}
