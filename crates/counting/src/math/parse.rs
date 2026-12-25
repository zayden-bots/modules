use super::lex::{Const, Func, Lexed, NumForm, Number, Token};
use super::rational::Rational;
use super::{MAX_DEPTH, MathError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Delim {
    Paren,
    Bracket,
    Brace,
    Curly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Expr {
    Num { value: Rational, form: NumForm },
    Pos(Box<Self>),
    Neg(Box<Self>),
    Group { delim: Delim, inner: Box<Self> },
    Binary { op: BinOp, lhs: Box<Self>, rhs: Box<Self> },
    Frac { numer: Box<Self>, denom: Box<Self> },
    Factorial(Box<Self>),
    Call { func: Func, args: Vec<Self> },
    Root { index: Option<Box<Self>>, radicand: Box<Self> },
    Const(Const),
    Log { base: Option<Box<Self>>, arg: Box<Self> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Choose,
}

const fn closer_for(open: Token) -> Token {
    if matches!(open, Token::LBracket) {
        Token::RBracket
    } else if matches!(open, Token::LBrace) {
        Token::RBrace
    } else {
        Token::RParen
    }
}

const fn delim_for(open: Token) -> Delim {
    if matches!(open, Token::LBracket) {
        Delim::Bracket
    } else if matches!(open, Token::LBrace) {
        Delim::Brace
    } else {
        Delim::Paren
    }
}

struct Parser<'a> {
    tokens: &'a [Token],
    numbers: &'a [Number],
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

    fn group(&mut self, close: Token, depth: usize) -> Result<Expr, MathError> {
        let depth = depth + 1;
        if depth > MAX_DEPTH {
            return Err(MathError::TooComplex);
        }
        let inner = self.expr(0, depth)?;
        if self.next() != Some(close) {
            return Err(MathError::Syntax);
        }
        Ok(inner)
    }

    fn brace_arg(&mut self, depth: usize) -> Result<Expr, MathError> {
        if self.next() != Some(Token::LBrace) {
            return Err(MathError::Syntax);
        }
        self.group(Token::RBrace, depth)
    }

    fn call(&mut self, func: Func, depth: usize) -> Result<Expr, MathError> {
        Ok(Expr::Call { func, args: self.args(depth)? })
    }

    fn prefix(
        &mut self,
        func: Func,
        depth: usize,
        bare: bool,
    ) -> Result<Expr, MathError> {
        let inner = depth + 1;
        if inner > MAX_DEPTH {
            return Err(MathError::TooComplex);
        }
        let has_base = func == Func::Log
            && self.tokens.get(self.pos) == Some(&Token::Underscore);
        let base = if has_base {
            self.pos += 1;
            Some(Box::new(self.expr(51, inner)?))
        } else {
            None
        };
        let arg = if matches!(
            self.tokens.get(self.pos),
            Some(Token::LParen | Token::LBracket | Token::LBrace)
        ) {
            let args = self.args(depth)?;
            let Ok([arg]) = <[Expr; 1]>::try_from(args) else {
                return Err(MathError::Arity);
            };
            arg
        } else if bare {
            self.expr(30, inner)?
        } else {
            return Err(MathError::Syntax);
        };
        if func == Func::Log {
            return Ok(Expr::Log { base, arg: Box::new(arg) });
        }
        Ok(Expr::Call { func, args: vec![arg] })
    }

    fn args(&mut self, depth: usize) -> Result<Vec<Expr>, MathError> {
        let Some(open @ (Token::LParen | Token::LBracket | Token::LBrace)) =
            self.next()
        else {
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
        Ok(args)
    }

    fn expr(&mut self, min_bp: u8, depth: usize) -> Result<Expr, MathError> {
        let mut lhs = match self.next().ok_or(MathError::Syntax)? {
            Token::Num(index) => {
                let &Number { value, form } =
                    self.numbers.get(usize::from(index)).ok_or(MathError::Syntax)?;
                Expr::Num { value, form }
            },
            Token::Plus => Expr::Pos(Box::new(self.expr(30, depth)?)),
            Token::Minus => Expr::Neg(Box::new(self.expr(30, depth)?)),
            open @ (Token::LParen | Token::LBracket | Token::LBrace) => {
                Expr::Group {
                    delim: delim_for(open),
                    inner: Box::new(self.group(closer_for(open), depth)?),
                }
            },
            Token::Bar => Expr::Call {
                func: Func::Abs,
                args: vec![self.group(Token::Bar, depth)?],
            },
            Token::LVert => Expr::Call {
                func: Func::Abs,
                args: vec![self.group(Token::RVert, depth)?],
            },
            Token::Frac => {
                let numer = self.brace_arg(depth)?;
                let denom = self.brace_arg(depth)?;
                Expr::Frac { numer: Box::new(numer), denom: Box::new(denom) }
            },
            Token::Binom => Expr::Call {
                func: Func::Binom,
                args: vec![self.brace_arg(depth)?, self.brace_arg(depth)?],
            },
            Token::Root => {
                let index = if self.tokens.get(self.pos) == Some(&Token::LBracket) {
                    self.pos += 1;
                    Some(Box::new(self.group(Token::RBracket, depth)?))
                } else {
                    None
                };
                let radicand = Box::new(self.brace_arg(depth)?);
                Expr::Root { index, radicand }
            },
            Token::Const(c) => Expr::Const(c),
            Token::Command(func) if func.is_prefix() => {
                self.prefix(func, depth, true)?
            },
            Token::Func(func) if func.is_prefix() => {
                self.prefix(func, depth, false)?
            },
            Token::Func(func) | Token::Command(func) => self.call(func, depth)?,
            Token::LCurly => Expr::Group {
                delim: Delim::Curly,
                inner: Box::new(self.group(Token::RCurly, depth)?),
            },
            Token::LFloor => Expr::Call {
                func: Func::Floor,
                args: vec![self.group(Token::RFloor, depth)?],
            },
            Token::LCeil => Expr::Call {
                func: Func::Ceil,
                args: vec![self.group(Token::RCeil, depth)?],
            },
            Token::Underscore
            | Token::Choose
            | Token::RCurly
            | Token::RFloor
            | Token::RCeil
            | Token::Star
            | Token::Slash
            | Token::Percent
            | Token::Caret
            | Token::Bang
            | Token::RParen
            | Token::RBracket
            | Token::RBrace
            | Token::RVert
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
                Token::Choose => (5, 6, Some(BinOp::Choose)),
                Token::Num(_)
                | Token::LParen
                | Token::RParen
                | Token::LBracket
                | Token::RBracket
                | Token::Comma
                | Token::Func(_)
                | Token::Command(_)
                | Token::LBrace
                | Token::RBrace
                | Token::Bar
                | Token::LVert
                | Token::RVert
                | Token::Frac
                | Token::Binom
                | Token::Root
                | Token::Const(_)
                | Token::Underscore
                | Token::LCurly
                | Token::RCurly
                | Token::LFloor
                | Token::RFloor
                | Token::LCeil
                | Token::RCeil => break,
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

pub(super) fn parse(lexed: &Lexed) -> Result<Expr, MathError> {
    let mut parser =
        Parser { tokens: &lexed.tokens, numbers: &lexed.numbers, pos: 0 };
    let expr = parser.expr(0, 0)?;
    if parser.pos < lexed.tokens.len() {
        return Err(MathError::Syntax);
    }
    Ok(expr)
}
