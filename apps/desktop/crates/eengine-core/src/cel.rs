//! The CEL subset of engine 1: lexer and parser to an AST (spec A5.4).
//! Precedence, loosest first: `?:`, `??`, `||`, `&&`, comparisons and
//! `in`, `+ -`, `* / %`, unary `! -`, postfix `.f`, `.f(…)`, `[i]`.

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::dec::Dec;

pub const MAX_LENGTH: usize = 4000;
pub const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum Lit {
    Null,
    Bool(bool),
    Int(i64),
    Dec(Dec),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Coalesce,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Lit(Lit),
    Ident(String),
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    /// `f(args)` (target None) or `t.f(args)`.
    Call(Option<Box<Expr>>, String, Vec<Expr>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    List(Vec<Expr>),
    Map(Vec<(String, Expr)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub code: &'static str,
    pub at: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Int(i64),
    Dec(Dec),
    Str(String),
    Ident(String),
    Sym(&'static str),
    End,
}

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, ParseError> {
    let err = |at| ParseError { code: "syntax", at };
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    const SYMS: &[&str] = &["??", "==", "!=", "<=", ">=", "&&", "||", "(", ")", "[", "]", "{", "}", ",", ".", ":", "?", "!", "<", ">", "+", "-", "*", "/", "%"];
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if c.is_ascii_digit() {
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let is_dec = i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit();
            if is_dec {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                let d = Dec::parse(&src[start..i]).map_err(|e| ParseError { code: if e == crate::dec::DecError::Overflow { "overflow" } else { "syntax" }, at: start })?;
                out.push((Tok::Dec(d), start));
            } else {
                let text = &src[start..i];
                if text.len() > 1 && text.starts_with('0') {
                    return Err(err(start));
                }
                let n: i64 = text.parse().map_err(|_| ParseError { code: "overflow", at: start })?;
                out.push((Tok::Int(n), start));
            }
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push((Tok::Ident(src[start..i].to_string()), start));
            continue;
        }
        if c == b'"' || c == b'\'' {
            let q = c;
            i += 1;
            let mut s = String::new();
            loop {
                if i >= b.len() {
                    return Err(err(start));
                }
                let ch = src[i..].chars().next().ok_or(err(i))?;
                if ch as u32 == q as u32 {
                    i += 1;
                    break;
                }
                if ch == '\\' {
                    let e = *b.get(i + 1).ok_or(err(i))?;
                    s.push(match e {
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'\\' => '\\',
                        b'"' => '"',
                        b'\'' => '\'',
                        _ => return Err(err(i)),
                    });
                    i += 2;
                    continue;
                }
                s.push(ch);
                i += ch.len_utf8();
            }
            out.push((Tok::Str(s), start));
            continue;
        }
        let rest = &src[i..];
        match SYMS.iter().find(|s| rest.starts_with(**s)) {
            Some(s) => {
                out.push((Tok::Sym(s), start));
                i += s.len();
            }
            None => return Err(err(start)),
        }
    }
    out.push((Tok::End, src.len()));
    Ok(out)
}

struct Parser {
    toks: Vec<(Tok, usize)>,
    pos: usize,
    depth: usize,
}

pub fn parse(src: &str) -> Result<Expr, ParseError> {
    if src.chars().count() > MAX_LENGTH {
        return Err(ParseError { code: "exprTooLong", at: 0 });
    }
    let mut p = Parser { toks: lex(src)?, pos: 0, depth: 0 };
    let e = p.expr()?;
    match p.peek() {
        Tok::End => Ok(e),
        _ => Err(p.err()),
    }
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].0
    }
    fn err(&self) -> ParseError {
        ParseError { code: "syntax", at: self.toks[self.pos].1 }
    }
    fn sym(&mut self, s: &str) -> bool {
        if matches!(self.peek(), Tok::Sym(x) if *x == s) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<(), ParseError> {
        if self.sym(s) {
            Ok(())
        } else {
            Err(self.err())
        }
    }
    fn enter(&mut self) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(ParseError { code: "exprTooDeep", at: self.toks[self.pos].1 });
        }
        Ok(())
    }

    fn expr(&mut self) -> Result<Expr, ParseError> {
        self.enter()?;
        let c = self.coalesce()?;
        let r = if self.sym("?") {
            let a = self.expr()?;
            self.expect(":")?;
            let b = self.expr()?;
            Expr::Cond(Box::new(c), Box::new(a), Box::new(b))
        } else {
            c
        };
        self.depth -= 1;
        Ok(r)
    }
    fn coalesce(&mut self) -> Result<Expr, ParseError> {
        let mut l = self.or()?;
        while self.sym("??") {
            let r = self.or()?;
            l = Expr::Bin(BinOp::Coalesce, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn or(&mut self) -> Result<Expr, ParseError> {
        let mut l = self.and()?;
        while self.sym("||") {
            let r = self.and()?;
            l = Expr::Bin(BinOp::Or, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn and(&mut self) -> Result<Expr, ParseError> {
        let mut l = self.rel()?;
        while self.sym("&&") {
            let r = self.rel()?;
            l = Expr::Bin(BinOp::And, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn rel(&mut self) -> Result<Expr, ParseError> {
        let l = self.add()?;
        let op = match self.peek() {
            Tok::Sym("==") => BinOp::Eq,
            Tok::Sym("!=") => BinOp::Ne,
            Tok::Sym("<") => BinOp::Lt,
            Tok::Sym("<=") => BinOp::Le,
            Tok::Sym(">") => BinOp::Gt,
            Tok::Sym(">=") => BinOp::Ge,
            Tok::Ident(s) if s == "in" => BinOp::In,
            _ => return Ok(l),
        };
        self.pos += 1;
        let r = self.add()?;
        Ok(Expr::Bin(op, Box::new(l), Box::new(r)))
    }
    fn add(&mut self) -> Result<Expr, ParseError> {
        let mut l = self.mul()?;
        loop {
            let op = if self.sym("+") {
                BinOp::Add
            } else if self.sym("-") {
                BinOp::Sub
            } else {
                return Ok(l);
            };
            let r = self.mul()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
    }
    fn mul(&mut self) -> Result<Expr, ParseError> {
        let mut l = self.unary()?;
        loop {
            let op = if self.sym("*") {
                BinOp::Mul
            } else if self.sym("/") {
                BinOp::Div
            } else if self.sym("%") {
                BinOp::Mod
            } else {
                return Ok(l);
            };
            let r = self.unary()?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
    }
    fn unary(&mut self) -> Result<Expr, ParseError> {
        self.enter()?;
        let r = if self.sym("!") {
            Expr::Not(Box::new(self.unary()?))
        } else if self.sym("-") {
            // a negative literal stays a literal (so i64::MIN parses)
            match self.peek().clone() {
                Tok::Int(n) => {
                    self.pos += 1;
                    self.postfix(Expr::Lit(Lit::Int(-n)))?
                }
                Tok::Dec(d) => {
                    self.pos += 1;
                    self.postfix(Expr::Lit(Lit::Dec(d.neg())))?
                }
                _ => Expr::Neg(Box::new(self.unary()?)),
            }
        } else {
            let p = self.primary()?;
            self.postfix(p)?
        };
        self.depth -= 1;
        Ok(r)
    }
    fn args(&mut self) -> Result<Vec<Expr>, ParseError> {
        let mut out = Vec::new();
        if self.sym(")") {
            return Ok(out);
        }
        loop {
            out.push(self.expr()?);
            if self.sym(")") {
                return Ok(out);
            }
            self.expect(",")?;
        }
    }
    fn postfix(&mut self, mut e: Expr) -> Result<Expr, ParseError> {
        loop {
            if self.sym(".") {
                let name = match self.peek().clone() {
                    Tok::Ident(n) => n,
                    _ => return Err(self.err()),
                };
                self.pos += 1;
                if self.sym("(") {
                    let a = self.args()?;
                    e = Expr::Call(Some(Box::new(e)), name, a);
                } else {
                    e = Expr::Field(Box::new(e), name);
                }
            } else if self.sym("[") {
                let i = self.expr()?;
                self.expect("]")?;
                e = Expr::Index(Box::new(e), Box::new(i));
            } else {
                return Ok(e);
            }
        }
    }
    fn primary(&mut self) -> Result<Expr, ParseError> {
        let t = self.peek().clone();
        self.pos += 1;
        Ok(match t {
            Tok::Int(n) => Expr::Lit(Lit::Int(n)),
            Tok::Dec(d) => Expr::Lit(Lit::Dec(d)),
            Tok::Str(s) => Expr::Lit(Lit::Text(s)),
            Tok::Ident(n) => match n.as_str() {
                "true" => Expr::Lit(Lit::Bool(true)),
                "false" => Expr::Lit(Lit::Bool(false)),
                "null" => Expr::Lit(Lit::Null),
                _ => {
                    if self.sym("(") {
                        Expr::Call(None, n, self.args()?)
                    } else {
                        Expr::Ident(n)
                    }
                }
            },
            Tok::Sym("(") => {
                let e = self.expr()?;
                self.expect(")")?;
                e
            }
            Tok::Sym("[") => {
                let mut items = Vec::new();
                if !self.sym("]") {
                    loop {
                        items.push(self.expr()?);
                        if self.sym("]") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                Expr::List(items)
            }
            Tok::Sym("{") => {
                let mut items = Vec::new();
                if !self.sym("}") {
                    loop {
                        let key = match self.peek().clone() {
                            Tok::Ident(k) | Tok::Str(k) => k,
                            _ => return Err(self.err()),
                        };
                        self.pos += 1;
                        self.expect(":")?;
                        items.push((key, self.expr()?));
                        if self.sym("}") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                Expr::Map(items)
            }
            _ => {
                self.pos -= 1;
                return Err(self.err());
            }
        })
    }
}

/// The AST node count (the static cost unit).
pub fn node_count(e: &Expr) -> u64 {
    1 + match e {
        Expr::Lit(_) | Expr::Ident(_) => 0,
        Expr::Field(a, _) | Expr::Not(a) | Expr::Neg(a) => node_count(a),
        Expr::Index(a, b) | Expr::Bin(_, a, b) => node_count(a) + node_count(b),
        Expr::Call(t, _, args) => t.as_ref().map_or(0, |t| node_count(t)) + args.iter().map(node_count).sum::<u64>(),
        Expr::Cond(a, b, c) => node_count(a) + node_count(b) + node_count(c),
        Expr::List(items) => items.iter().map(node_count).sum(),
        Expr::Map(items) => items.iter().map(|(_, e)| node_count(e)).sum(),
    }
}
