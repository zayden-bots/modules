use super::lex::{Func, Token};
use super::rational::Rational;
use super::{MAX_DEPTH, MathError};

pub(super) enum Expr {
    Num(Rational),
    Neg(Box<Self>),
    Binary { op: BinOp, lhs: Box<Self>, rhs: Box<Self> },
    Factorial(Box<Self>),
    Call { func: Func, args: Vec<Self> },
}

#[derive(Clone, Copy)]
pub(super) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
}

const fn closer_for(open: Token) -> Token {
    if matches!(open, Token::LParen) { Token::RParen } else { Token::RBracket }
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl Parser<'_> {
    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).copied();
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn call(&mut self, func: Func, depth: usize) -> Result<Expr, MathError> {
        let Some(open @ (Token::LParen | Token::LBracket)) = self.next() else {
            return Err(MathError::Syntax);
        };
        let depth = depth + 1;
        if depth > MAX_DEPTH {
            return Err(MathError::TooComplex);
        }
        let closer = closer_for(open);
        let mut args = Vec::new();
        loop {
            args.push(self.expr(0, depth)?);
            match self.next() {
                Some(Token::Comma) => {},
                Some(t) if t == closer => break,
                _ => return Err(MathError::Syntax),
            }
        }
        Ok(Expr::Call { func, args })
    }

    fn expr(&mut self, min_bp: u8, depth: usize) -> Result<Expr, MathError> {
        let mut lhs = match self.next().ok_or(MathError::Syntax)? {
            Token::Num { value, .. } => Expr::Num(value),
            Token::Plus => self.expr(30, depth)?,
            Token::Minus => Expr::Neg(Box::new(self.expr(30, depth)?)),
            open @ (Token::LParen | Token::LBracket) => {
                let depth = depth + 1;
                if depth > MAX_DEPTH {
                    return Err(MathError::TooComplex);
                }
                let inner = self.expr(0, depth)?;
                if self.next() != Some(closer_for(open)) {
                    return Err(MathError::Syntax);
                }
                inner
            },
            Token::Func(func) => self.call(func, depth)?,
            Token::Star
            | Token::Slash
            | Token::Percent
            | Token::Caret
            | Token::Bang
            | Token::RParen
            | Token::RBracket
            | Token::Comma => return Err(MathError::Syntax),
        };

        while let Some(&op) = self.tokens.get(self.pos) {
            let (lbp, rbp, binary): (u8, u8, Option<BinOp>) = match op {
                Token::Bang => (50, 0, None),
                Token::Caret => (41, 40, Some(BinOp::Pow)),
                Token::Star => (20, 21, Some(BinOp::Mul)),
                Token::Slash => (20, 21, Some(BinOp::Div)),
                Token::Percent => (20, 21, Some(BinOp::Rem)),
                Token::Plus => (10, 11, Some(BinOp::Add)),
                Token::Minus => (10, 11, Some(BinOp::Sub)),
                Token::Num { .. }
                | Token::LParen
                | Token::RParen
                | Token::LBracket
                | Token::RBracket
                | Token::Comma
                | Token::Func(_) => break,
            };
            if lbp < min_bp {
                break;
            }
            self.pos += 1;
            let Some(op) = binary else {
                lhs = Expr::Factorial(Box::new(lhs));
                continue;
            };
            let rhs = self.expr(rbp, depth)?;
            lhs = Expr::Binary { op, lhs: Box::new(lhs), rhs: Box::new(rhs) };
        }
        Ok(lhs)
    }
}

pub(super) fn parse(tokens: &[Token]) -> Result<Expr, MathError> {
    let mut parser = Parser { tokens, pos: 0 };
    let expr = parser.expr(0, 0)?;
    if parser.pos < tokens.len() {
        return Err(MathError::Syntax);
    }
    Ok(expr)
}
