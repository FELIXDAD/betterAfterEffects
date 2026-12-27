//! `.jsx` source → [`Script`]: ECMAScript 3 with ExtendScript's additions
//! (`for each`, `catch (e if …)`, `const`, function declarations in
//! blocks, preprocessor directives). Automatic semicolons follow ES3.

use std::sync::Arc;

use crate::ast::*;
use crate::lexer::{LexError, Lexer, Tok, Token};

/// A syntax error and the line it is on.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    pub message: String,
    pub line: u32,
}

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (line {})", self.message, self.line)
    }
}

impl From<LexError> for SyntaxError {
    fn from(e: LexError) -> Self {
        Self {
            message: e.message,
            line: e.line,
        }
    }
}

type R<T> = Result<T, SyntaxError>;

/// Parses a whole script.
pub fn parse(src: &str) -> R<Script> {
    crate::with_stack(|| parse_here(src, false))
}

/// Parses BAE's own host code: also getters and setters in object
/// literals.
pub fn parse_host(src: &str) -> R<Script> {
    crate::with_stack(|| parse_here(src, true))
}

fn parse_here(src: &str, host: bool) -> R<Script> {
    let mut p = Parser::new(src)?;
    p.host = host;
    let mut body = Vec::new();
    while p.cur.tok != Tok::Eof {
        body.push(p.statement()?);
    }
    Ok(Script {
        body,
        directives: std::mem::take(&mut p.lx.directives),
        source: Some(Arc::from(src)),
        file: None,
        host,
        deep: p.deepest > DEEP,
    })
}

/// Trees of more levels are taken care of on a large stack.
pub(crate) const DEEP: u32 = 60;

/// Operators in one chain (`a + b + c …`): each is a level of the tree.
const MAX_CHAIN: u32 = 50_000;

/// Nesting deeper than this is a syntax error, not a stack overflow.
const MAX_DEPTH: u32 = 1000;

struct Parser<'s> {
    lx: Lexer<'s>,
    cur: Token,
    depth: u32,
    /// The levels of the deepest part of the tree so far.
    deepest: u32,
    /// Host code ([`parse_host`]).
    host: bool,
}

impl<'s> Parser<'s> {
    fn new(src: &'s str) -> R<Self> {
        let mut lx = Lexer::new(src);
        let cur = lx.next()?;
        Ok(Self {
            lx,
            cur,
            depth: 0,
            deepest: 0,
            host: false,
        })
    }

    fn advance(&mut self) -> R<Token> {
        let next = self.lx.next()?;
        Ok(std::mem::replace(&mut self.cur, next))
    }

    fn error<T>(&self, message: impl Into<String>) -> R<T> {
        Err(SyntaxError {
            message: message.into(),
            line: self.cur.line,
        })
    }

    fn unexpected<T>(&self) -> R<T> {
        match &self.cur.tok {
            Tok::Eof => self.error("Syntax error: unexpected end of script"),
            Tok::Punct(p) => self.error(format!("Syntax error: unexpected \"{p}\"")),
            Tok::Keyword(k) => self.error(format!("Syntax error: unexpected \"{k}\"")),
            Tok::Ident(n) => self.error(format!("Syntax error: unexpected \"{n}\"")),
            Tok::Number(_) | Tok::String(_) => self.error("Syntax error: unexpected value"),
        }
    }

    fn is(&self, p: &str) -> bool {
        matches!(self.cur.tok, Tok::Punct(q) if q == p)
    }

    fn is_kw(&self, k: &str) -> bool {
        matches!(self.cur.tok, Tok::Keyword(q) if q == k)
    }

    fn eat(&mut self, p: &str) -> R<bool> {
        if self.is(p) {
            self.advance()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn eat_kw(&mut self, k: &str) -> R<bool> {
        if self.is_kw(k) {
            self.advance()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn expect(&mut self, p: &str) -> R<()> {
        if self.eat(p)? {
            Ok(())
        } else {
            self.error(format!("Expected: {p}"))
        }
    }

    fn ident(&mut self) -> R<Name> {
        match &self.cur.tok {
            Tok::Ident(n) => {
                let n = n.clone();
                self.advance()?;
                Ok(n)
            }
            _ => self.error("Expected: identifier"),
        }
    }

    /// A property name after `.`: reserved words are allowed.
    fn property_name(&mut self) -> R<Name> {
        match &self.cur.tok {
            Tok::Ident(n) => {
                let n = n.clone();
                self.advance()?;
                Ok(n)
            }
            Tok::Keyword(k) => {
                let n: Name = (*k).into();
                self.advance()?;
                Ok(n)
            }
            _ => self.error("Expected: identifier"),
        }
    }

    /// `;`, or an automatic one before `}`, the end or a line break.
    fn semicolon(&mut self) -> R<()> {
        if self.eat(";")? || self.is("}") || self.cur.tok == Tok::Eof || self.cur.newline_before {
            Ok(())
        } else {
            self.error("Expected: ;")
        }
    }

    fn enter(&mut self) -> R<()> {
        self.depth += 1;
        self.deepest = self.deepest.max(self.depth);
        if self.depth > MAX_DEPTH {
            return self.error("Syntax error: nested too deeply");
        }
        Ok(())
    }

    /// The `links`th operator, call or member of a chain.
    fn link(&mut self, links: &mut u32) -> R<()> {
        *links += 1;
        self.deepest = self.deepest.max(self.depth + *links);
        if *links > MAX_CHAIN {
            return self.error("Syntax error: too long an expression");
        }
        Ok(())
    }

    // ---------------------------------------------------------------- statements

    fn statement(&mut self) -> R<Stmt> {
        self.enter()?;
        let s = self.statement_inner();
        self.depth -= 1;
        s
    }

    fn statement_inner(&mut self) -> R<Stmt> {
        let line = self.cur.line;
        let stmt = |kind| Stmt { line, kind };
        let kind = match &self.cur.tok {
            Tok::Punct("{") => StmtKind::Block(self.block()?),
            Tok::Punct(";") => {
                self.advance()?;
                StmtKind::Empty
            }
            Tok::Keyword("var") | Tok::Keyword("const") => {
                let constant = self.is_kw("const");
                self.advance()?;
                let decls = self.declarations(false)?;
                self.semicolon()?;
                StmtKind::Var { constant, decls }
            }
            Tok::Keyword("function") => {
                let start = self.cur.start;
                self.advance()?;
                let name = self.ident()?;
                StmtKind::Function(self.function(Some(name), line, start)?)
            }
            Tok::Keyword("if") => {
                self.advance()?;
                self.expect("(")?;
                let test = self.expression(false)?;
                self.expect(")")?;
                let then = Box::new(self.statement()?);
                let otherwise = if self.eat_kw("else")? {
                    Some(Box::new(self.statement()?))
                } else {
                    None
                };
                StmtKind::If {
                    test,
                    then,
                    otherwise,
                }
            }
            Tok::Keyword("for") => return self.for_statement(line),
            Tok::Keyword("while") => {
                self.advance()?;
                self.expect("(")?;
                let test = self.expression(false)?;
                self.expect(")")?;
                StmtKind::While {
                    test,
                    body: Box::new(self.statement()?),
                }
            }
            Tok::Keyword("do") => {
                self.advance()?;
                let body = Box::new(self.statement()?);
                if !self.eat_kw("while")? {
                    return self.error("Expected: while");
                }
                self.expect("(")?;
                let test = self.expression(false)?;
                self.expect(")")?;
                // ES3 browsers accept a missing `;` after do-while.
                self.eat(";")?;
                StmtKind::DoWhile { body, test }
            }
            Tok::Keyword("switch") => self.switch()?,
            Tok::Keyword("break") | Tok::Keyword("continue") => {
                let brk = self.is_kw("break");
                self.advance()?;
                let label = match &self.cur.tok {
                    Tok::Ident(n) if !self.cur.newline_before => {
                        let n = n.clone();
                        self.advance()?;
                        Some(n)
                    }
                    _ => None,
                };
                self.semicolon()?;
                if brk {
                    StmtKind::Break(label)
                } else {
                    StmtKind::Continue(label)
                }
            }
            Tok::Keyword("return") => {
                self.advance()?;
                let value = if self.is(";")
                    || self.is("}")
                    || self.cur.tok == Tok::Eof
                    || self.cur.newline_before
                {
                    None
                } else {
                    Some(self.expression(false)?)
                };
                self.semicolon()?;
                StmtKind::Return(value)
            }
            Tok::Keyword("throw") => {
                self.advance()?;
                if self.cur.newline_before {
                    return self.error("Syntax error: line break after throw");
                }
                let value = self.expression(false)?;
                self.semicolon()?;
                StmtKind::Throw(value)
            }
            Tok::Keyword("try") => self.try_statement()?,
            Tok::Keyword("with") => {
                self.advance()?;
                self.expect("(")?;
                let object = self.expression(false)?;
                self.expect(")")?;
                StmtKind::With {
                    object,
                    body: Box::new(self.statement()?),
                }
            }
            Tok::Keyword("debugger") => {
                self.advance()?;
                self.semicolon()?;
                StmtKind::Debugger
            }
            _ => {
                let expr = self.expression(false)?;
                // A label: an identifier and a colon.
                if let Expr::Name(label) = &expr
                    && self.is(":")
                {
                    let label = label.clone();
                    self.advance()?;
                    return Ok(stmt(StmtKind::Labeled {
                        label,
                        body: Box::new(self.statement()?),
                    }));
                }
                self.semicolon()?;
                StmtKind::Expr(expr)
            }
        };
        Ok(stmt(kind))
    }

    fn block(&mut self) -> R<Vec<Stmt>> {
        Ok(self.block_to_end()?.0)
    }

    /// A block and the offset just past its `}`.
    fn block_to_end(&mut self) -> R<(Vec<Stmt>, usize)> {
        self.expect("{")?;
        let mut body = Vec::new();
        while !self.is("}") {
            if self.cur.tok == Tok::Eof {
                return self.error("Expected: }");
            }
            body.push(self.statement()?);
        }
        let end = self.cur.start + 1;
        self.advance()?;
        Ok((body, end))
    }

    fn declarations(&mut self, no_in: bool) -> R<Vec<(Name, Option<Expr>)>> {
        let mut decls = Vec::new();
        loop {
            let name = self.ident()?;
            let init = if self.eat("=")? {
                Some(self.assignment(no_in)?)
            } else {
                None
            };
            decls.push((name, init));
            if !self.eat(",")? {
                return Ok(decls);
            }
        }
    }

    fn for_statement(&mut self, line: u32) -> R<Stmt> {
        self.advance()?;
        let each = matches!(&self.cur.tok, Tok::Ident(n) if &**n == "each");
        if each {
            self.advance()?;
        }
        self.expect("(")?;
        let init = if self.is(";") {
            None
        } else if self.is_kw("var") || self.is_kw("const") {
            let constant = self.is_kw("const");
            self.advance()?;
            let decls = self.declarations(true)?;
            if self.is_kw("in") && decls.len() == 1 {
                self.advance()?;
                let (name, init) = decls.into_iter().next().unwrap();
                return self.for_in(line, ForInTarget::Var(name, init), each);
            }
            Some(ForInit::Var { constant, decls })
        } else {
            let expr = self.expression(true)?;
            if self.eat_kw("in")? {
                return self.for_in(line, ForInTarget::Expr(expr), each);
            }
            Some(ForInit::Expr(expr))
        };
        if each {
            return self.error("Expected: in");
        }
        self.expect(";")?;
        let test = if self.is(";") {
            None
        } else {
            Some(self.expression(false)?)
        };
        self.expect(";")?;
        let update = if self.is(")") {
            None
        } else {
            Some(self.expression(false)?)
        };
        self.expect(")")?;
        let body = Box::new(self.statement()?);
        Ok(Stmt {
            line,
            kind: StmtKind::For {
                init,
                test,
                update,
                body,
            },
        })
    }

    fn for_in(&mut self, line: u32, target: ForInTarget, each: bool) -> R<Stmt> {
        let object = self.expression(false)?;
        self.expect(")")?;
        let body = Box::new(self.statement()?);
        Ok(Stmt {
            line,
            kind: StmtKind::ForIn {
                target,
                object,
                each,
                body,
            },
        })
    }

    fn switch(&mut self) -> R<StmtKind> {
        self.advance()?;
        self.expect("(")?;
        let discriminant = self.expression(false)?;
        self.expect(")")?;
        self.expect("{")?;
        let mut cases = Vec::new();
        let mut default = false;
        while !self.eat("}")? {
            let line = self.cur.line;
            let test = if self.eat_kw("case")? {
                Some(self.expression(false)?)
            } else if self.eat_kw("default")? {
                if default {
                    return self.error("Syntax error: more than one default");
                }
                default = true;
                None
            } else {
                return self.unexpected();
            };
            self.expect(":")?;
            let mut body = Vec::new();
            while !self.is("}") && !self.is_kw("case") && !self.is_kw("default") {
                if self.cur.tok == Tok::Eof {
                    return self.error("Expected: }");
                }
                body.push(self.statement()?);
            }
            cases.push(Case { test, body, line });
        }
        Ok(StmtKind::Switch {
            discriminant,
            cases,
        })
    }

    fn try_statement(&mut self) -> R<StmtKind> {
        self.advance()?;
        let block = self.block()?;
        let mut catches = Vec::new();
        while self.eat_kw("catch")? {
            self.expect("(")?;
            let param = self.ident()?;
            let filter = if self.eat_kw("if")? {
                Some(self.expression(false)?)
            } else {
                None
            };
            self.expect(")")?;
            let body = self.block()?;
            catches.push(Catch {
                param,
                filter,
                body,
            });
        }
        let finally = if self.eat_kw("finally")? {
            Some(self.block()?)
        } else {
            None
        };
        if catches.is_empty() && finally.is_none() {
            return self.error("Expected: catch");
        }
        Ok(StmtKind::Try {
            block,
            catches,
            finally,
        })
    }

    /// Parameters and body after the name; `line` is the `function` keyword's.
    /// A function's parameters and body; `start`: where its `function`
    /// keyword is.
    fn function(&mut self, name: Option<Name>, line: u32, start: usize) -> R<Arc<Function>> {
        self.expect("(")?;
        let mut params = Vec::new();
        if !self.is(")") {
            loop {
                params.push(self.ident()?);
                if !self.eat(",")? {
                    break;
                }
            }
        }
        self.expect(")")?;
        let (body, end) = self.block_to_end()?;
        Ok(Arc::new(Function {
            name,
            params,
            body,
            line,
            text: Some(start..end),
        }))
    }

    // ---------------------------------------------------------------- expressions

    /// Comma expression. `no_in`: in a `for` head, `in` ends it.
    fn expression(&mut self, no_in: bool) -> R<Expr> {
        let first = self.assignment(no_in)?;
        if !self.is(",") {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.eat(",")? {
            items.push(self.assignment(no_in)?);
        }
        Ok(Expr::Seq(items))
    }

    fn assignment(&mut self, no_in: bool) -> R<Expr> {
        self.enter()?;
        let e = self.assignment_inner(no_in);
        self.depth -= 1;
        e
    }

    fn assignment_inner(&mut self, no_in: bool) -> R<Expr> {
        let target = self.conditional(no_in)?;
        let op = match &self.cur.tok {
            Tok::Punct("=") => None,
            Tok::Punct(p)
                if p.len() >= 2
                    && p.ends_with('=')
                    && !matches!(*p, "==" | "!=" | "<=" | ">=" | "===" | "!==") =>
            {
                Some(BinaryOp::from_token(&p[..p.len() - 1]).expect("compound operator"))
            }
            _ => return Ok(target),
        };
        if !matches!(
            target,
            Expr::Name(_) | Expr::Member(..) | Expr::Index(..) | Expr::Call(..)
        ) {
            return self.error("Syntax error: bad assignment target");
        }
        self.advance()?;
        let value = self.assignment(no_in)?;
        Ok(Expr::Assign {
            op,
            target: Box::new(target),
            value: Box::new(value),
        })
    }

    fn conditional(&mut self, no_in: bool) -> R<Expr> {
        let test = self.binary(0, no_in)?;
        if !self.eat("?")? {
            return Ok(test);
        }
        let then = self.assignment(false)?;
        self.expect(":")?;
        let otherwise = self.assignment(no_in)?;
        Ok(Expr::Cond(
            Box::new(test),
            Box::new(then),
            Box::new(otherwise),
        ))
    }

    /// The binary operator at the cursor and its precedence (higher binds
    /// tighter).
    fn binary_op(&self, no_in: bool) -> Option<(u8, &'static str)> {
        let tok: &'static str = match &self.cur.tok {
            Tok::Punct(p) => p,
            Tok::Keyword("instanceof") => "instanceof",
            Tok::Keyword("in") if !no_in => "in",
            _ => return None,
        };
        let prec = match tok {
            "||" => 1,
            "&&" => 2,
            "|" => 3,
            "^" => 4,
            "&" => 5,
            "==" | "!=" | "===" | "!==" => 6,
            "<" | ">" | "<=" | ">=" | "instanceof" | "in" => 7,
            "<<" | ">>" | ">>>" => 8,
            "+" | "-" => 9,
            "*" | "/" | "%" => 10,
            _ => return None,
        };
        Some((prec, tok))
    }

    /// Operators binding tighter than `min`, left-associative.
    fn binary(&mut self, min: u8, no_in: bool) -> R<Expr> {
        let mut left = self.unary()?;
        let mut links = 0;
        while let Some((prec, op)) = self.binary_op(no_in) {
            if prec <= min {
                break;
            }
            self.link(&mut links)?;
            self.advance()?;
            let right = self.binary(prec, no_in)?;
            left = match op {
                "&&" => Expr::Logical(LogicalOp::And, Box::new(left), Box::new(right)),
                "||" => Expr::Logical(LogicalOp::Or, Box::new(left), Box::new(right)),
                _ => Expr::Binary(
                    BinaryOp::from_token(op).expect("binary operator"),
                    Box::new(left),
                    Box::new(right),
                ),
            };
        }
        Ok(left)
    }

    fn unary(&mut self) -> R<Expr> {
        self.enter()?;
        let e = self.unary_inner();
        self.depth -= 1;
        e
    }

    fn unary_inner(&mut self) -> R<Expr> {
        let op = match &self.cur.tok {
            Tok::Punct(p @ ("++" | "--")) => {
                let increment = *p == "++";
                self.advance()?;
                let target = self.unary()?;
                return self.update(increment, true, target);
            }
            Tok::Punct(p @ ("-" | "+" | "!" | "~")) => UnaryOp::from_token(p),
            Tok::Keyword(k @ ("typeof" | "void" | "delete")) => UnaryOp::from_token(k),
            _ => None,
        };
        if let Some(op) = op {
            self.advance()?;
            let operand = self.unary()?;
            return Ok(Expr::Unary(op, Box::new(operand)));
        }
        let expr = self.call_or_member()?;
        // Postfix ++/-- only on the same line.
        if !self.cur.newline_before && (self.is("++") || self.is("--")) {
            let increment = self.is("++");
            self.advance()?;
            return self.update(increment, false, expr);
        }
        Ok(expr)
    }

    fn update(&self, increment: bool, prefix: bool, target: Expr) -> R<Expr> {
        if !matches!(
            target,
            Expr::Name(_) | Expr::Member(..) | Expr::Index(..) | Expr::Call(..)
        ) {
            return self.error("Syntax error: bad increment target");
        }
        Ok(Expr::Update {
            increment,
            prefix,
            target: Box::new(target),
        })
    }

    fn arguments(&mut self) -> R<Vec<Expr>> {
        self.expect("(")?;
        let mut args = Vec::new();
        while !self.is(")") {
            args.push(self.assignment(false)?);
            if !self.eat(",")? {
                break;
            }
        }
        self.expect(")")?;
        Ok(args)
    }

    /// `new`, member access, calls.
    fn call_or_member(&mut self) -> R<Expr> {
        let mut expr = if self.eat_kw("new")? {
            let callee = self.new_callee()?;
            let args = if self.is("(") {
                self.arguments()?
            } else {
                Vec::new()
            };
            Expr::New(Box::new(callee), args)
        } else {
            self.primary()?
        };
        let mut links = 0;
        loop {
            self.link(&mut links)?;
            if self.eat(".")? {
                let name = self.property_name()?;
                expr = Expr::Member(Box::new(expr), name);
            } else if self.eat("[")? {
                let index = self.expression(false)?;
                self.expect("]")?;
                expr = Expr::Index(Box::new(expr), Box::new(index));
            } else if self.is("(") {
                let args = self.arguments()?;
                expr = Expr::Call(Box::new(expr), args);
            } else {
                return Ok(expr);
            }
        }
    }

    /// The callee of `new`: members, but no calls (`new a.b(c)` calls `a.b`).
    fn new_callee(&mut self) -> R<Expr> {
        self.enter()?;
        let mut expr = if self.eat_kw("new")? {
            let callee = self.new_callee()?;
            let args = if self.is("(") {
                self.arguments()?
            } else {
                Vec::new()
            };
            Expr::New(Box::new(callee), args)
        } else {
            self.primary()?
        };
        let mut links = 0;
        loop {
            self.link(&mut links)?;
            if self.eat(".")? {
                let name = self.property_name()?;
                expr = Expr::Member(Box::new(expr), name);
            } else if self.eat("[")? {
                let index = self.expression(false)?;
                self.expect("]")?;
                expr = Expr::Index(Box::new(expr), Box::new(index));
            } else {
                break;
            }
        }
        self.depth -= 1;
        Ok(expr)
    }

    fn primary(&mut self) -> R<Expr> {
        let token = self.cur.clone();
        match token.tok {
            Tok::Ident(n) => {
                self.advance()?;
                Ok(Expr::Name(n))
            }
            Tok::Number(n) => {
                self.advance()?;
                Ok(Expr::Lit(Lit::Number(n)))
            }
            Tok::String(s) => {
                self.advance()?;
                Ok(Expr::Lit(Lit::String(s)))
            }
            Tok::Keyword("this") => {
                self.advance()?;
                Ok(Expr::This)
            }
            Tok::Keyword("null") => {
                self.advance()?;
                Ok(Expr::Lit(Lit::Null))
            }
            Tok::Keyword("true") | Tok::Keyword("false") => {
                self.advance()?;
                Ok(Expr::Lit(Lit::Bool(token.tok == Tok::Keyword("true"))))
            }
            Tok::Keyword("function") => {
                self.advance()?;
                let name = match &self.cur.tok {
                    Tok::Ident(n) => {
                        let n = n.clone();
                        self.advance()?;
                        Some(n)
                    }
                    _ => None,
                };
                Ok(Expr::Function(self.function(
                    name,
                    token.line,
                    token.start,
                )?))
            }
            Tok::Punct("(") => {
                self.advance()?;
                let e = self.expression(false)?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Punct("[") => self.array(),
            Tok::Punct("{") => self.object(),
            Tok::Punct(p @ ("/" | "/=")) => {
                // The lexer stands right after the `/`: read the pattern
                // from there, then the token after it.
                let (pattern, flags) = self.lx.regexp(p == "/=")?;
                self.cur = self.lx.next()?;
                Ok(Expr::RegExp { pattern, flags })
            }
            Tok::Punct("<") => self.error("XML literals are not supported yet"),
            _ => self.unexpected(),
        }
    }

    fn array(&mut self) -> R<Expr> {
        self.advance()?;
        let mut items = Vec::new();
        loop {
            if self.eat("]")? {
                return Ok(Expr::Array(items));
            }
            if self.is(",") {
                self.advance()?;
                items.push(None);
                continue;
            }
            items.push(Some(self.assignment(false)?));
            if !self.is("]") {
                self.expect(",")?;
            }
        }
    }

    fn object(&mut self) -> R<Expr> {
        self.advance()?;
        let mut props = Vec::new();
        loop {
            if self.eat("}")? {
                return Ok(Expr::Object(props));
            }
            let key: JsStr = match &self.cur.tok {
                Tok::Ident(n) => js_str(n),
                Tok::Keyword(k) => js_str(k),
                Tok::String(s) => s.clone(),
                Tok::Number(n) => js_str(&number_key(*n)),
                _ => return self.error("Expected: property name"),
            };
            let token = self.advance()?;
            let accessor = matches!(&token.tok, Tok::Ident(n) if self.host && (&**n == "get" || &**n == "set"))
                && !self.is(":");
            if accessor {
                let name: JsStr = match &self.cur.tok {
                    Tok::Ident(n) => js_str(n),
                    Tok::Keyword(k) => js_str(k),
                    Tok::String(s) => s.clone(),
                    Tok::Number(n) => js_str(&number_key(*n)),
                    _ => return self.error("Expected: property name"),
                };
                self.advance()?;
                let function = self.function(None, token.line, token.start)?;
                let setter = matches!(&token.tok, Tok::Ident(n) if &**n == "set");
                props.push((name, Expr::Accessor { setter, function }));
            } else {
                self.expect(":")?;
                props.push((key, self.assignment(false)?));
            }
            if !self.is("}") {
                self.expect(",")?;
            }
        }
    }
}

/// A numeric property name as a string key (`1.0` → `"1"`).
fn number_key(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    }
}

#[cfg(test)]
mod tests;
