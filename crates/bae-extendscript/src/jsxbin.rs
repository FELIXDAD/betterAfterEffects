//! JSXBIN: ExtendScript's compiled scripts (`@JSXBIN@ES@2.0@…`, also 1.0 and 2.1),
//! read straight into the syntax tree ([`read`]). No JavaScript text is ever
//! made from it; the tree stays in memory.
//!
//! How the format is read (node markers, the character encoding of bytes and
//! numbers, runs of zeros, the symbol table) follows jsxbin-to-jsx-converter:
//!
//! > The MIT License (MIT)
//! >
//! > Copyright (c) 2015 autoboosh
//! >
//! > Permission is hereby granted, free of charge, to any person obtaining a copy
//! > of this software and associated documentation files (the "Software"), to deal
//! > in the Software without restriction, including without limitation the rights
//! > to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! > copies of the Software, and to permit persons to whom the Software is
//! > furnished to do so, subject to the following conditions:
//! >
//! > The above copyright notice and this permission notice shall be included in all
//! > copies or substantial portions of the Software.
//! >
//! > THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! > IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! > FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! > AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! > LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! > OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! > SOFTWARE.
//!
//! The format's own nodes ([`Node`]) are lowered into [`crate::ast`]; the
//! QuickJS path of `bae-script` still prints them until it is retired.

use std::collections::HashMap;
use std::sync::Arc;

use crate::ast;

const HEADER: &str = "@JSXBIN@ES@";
/// Nodes nested deeper than this are refused (reading recurses).
const MAX_DEPTH: usize = 1500;
/// Parameters carry this flag in a function's symbol list; the other entries
/// are its local variables.
pub const PARAMETER: u32 = 0x2000_0000;

/// Whether `source` is a JSXBIN script.
pub fn is_jsxbin(source: &str) -> bool {
    trim(source).starts_with(HEADER)
}

fn trim(source: &str) -> &str {
    source.trim_start_matches('\u{feff}').trim_start()
}

/// A JSXBIN script as a syntax tree.
pub fn read(source: &str) -> Result<ast::Script, String> {
    crate::with_stack(|| {
        let (root, deepest) = read_here(source)?;
        Ok(ast::Script {
            body: lower_root(&root),
            directives: Vec::new(),
            source: None,
            file: None,
            host: false,
            deep: deepest > crate::parser::DEEP as usize,
        })
    })
}

/// The format's own tree of a JSXBIN script (for `bae-script`'s printer).
pub fn read_nodes(source: &str) -> Result<Node, String> {
    crate::with_stack(|| read_here(source).map(|(root, _)| root))
}

/// The tree, and how many levels it has.
fn read_here(source: &str) -> Result<(Node, usize), String> {
    let rest = trim(source)
        .strip_prefix(HEADER)
        .ok_or("this is not a JSXBIN script")?;
    let (version, body) = rest.split_once('@').ok_or("the JSXBIN header is damaged")?;
    let v1 = match version {
        "1.0" => true,
        "2.0" | "2.1" => false,
        _ => return Err(format!("JSXBIN version {version} is not supported")),
    };
    let mut r = Reader {
        s: body
            .bytes()
            .filter(|b| !b.is_ascii_whitespace() && *b != b'\\')
            .collect(),
        pos: 0,
        zeros: 0,
        symbols: HashMap::new(),
        v1,
        depth: 0,
        deepest: 0,
    };
    let root = r.node()?.ok_or("the JSXBIN script is empty")?;
    Ok((root, r.deepest))
}

#[derive(Clone)]
#[cfg_attr(test, derive(Debug))]
pub enum Lit {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    /// UTF-16 code units (strings may hold unpaired surrogates).
    Str(Vec<u16>),
}

#[derive(Default)]
#[cfg_attr(test, derive(Debug))]
pub struct LineInfo {
    pub line: u32,
    pub body: Option<Box<Node>>,
    pub labels: Vec<String>,
}

#[derive(Default)]
#[cfg_attr(test, derive(Debug))]
pub struct Signature {
    /// (name, index): parameters have [`PARAMETER`] set.
    pub symbols: Vec<(String, u32)>,
    pub name: String,
    /// 1 for the wrapper function around a whole script.
    pub wrapper: i64,
}

#[cfg_attr(test, derive(Debug))]
pub struct Catch {
    pub name: String,
    pub filter: Option<Node>,
    pub body: Option<Node>,
}

#[cfg_attr(test, derive(Debug))]
pub enum Node {
    /// Call arguments, array elements, case values or a comma expression.
    Args(Vec<Option<Node>>),
    Array(Option<Box<Node>>),
    Index(Box<Node>, Box<Node>),
    Assign {
        target: Box<Node>,
        value: Option<Box<Node>>,
        literal: Option<Lit>,
        compound: bool,
        declare: bool,
    },
    Binary {
        op: String,
        left: Option<Box<Node>>,
        right: Option<Box<Node>>,
        left_lit: Option<Lit>,
        right_lit: Option<Lit>,
    },
    Conditional(Box<Node>, Box<Node>, Box<Node>),
    Debugger(LineInfo),
    DoWhile(LineInfo, Box<Node>),
    Expr(LineInfo, Box<Node>),
    ForIn {
        body: LineInfo,
        var: Box<Node>,
        object: Box<Node>,
        each: bool,
    },
    /// `for (i = start; i < bound; i += step)` in its compact form.
    ForRange {
        body: LineInfo,
        var: Box<Node>,
        start: f64,
        bound: Box<Node>,
        step: f64,
        op: String,
    },
    For {
        body: LineInfo,
        init: Option<Box<Node>>,
        test: Option<Box<Node>>,
        update: Option<Box<Node>>,
    },
    Call {
        callee: Box<Node>,
        args: Option<Box<Node>>,
        new: bool,
    },
    Function {
        body: LineInfo,
        sig: Signature,
    },
    FunctionExpr(Box<Node>),
    Name(String),
    If {
        body: LineInfo,
        test: Box<Node>,
        other: Option<Box<Node>>,
    },
    Increment {
        target: Box<Node>,
        delta: f64,
        postfix: bool,
    },
    Jump {
        line: LineInfo,
        label: String,
        brk: bool,
    },
    Member(Option<Box<Node>>, String),
    Object(Vec<(String, Option<Node>)>),
    RegExp(Vec<u16>, String),
    Return(LineInfo, Option<Box<Node>>),
    Block(LineInfo, Vec<Node>),
    Switch {
        line: LineInfo,
        test: Box<Node>,
        cases: Vec<Option<Node>>,
        bodies: Vec<Option<Node>>,
    },
    This,
    Throw(LineInfo, Box<Node>),
    Try {
        body: LineInfo,
        catches: Vec<Catch>,
        finally: Option<Box<Node>>,
    },
    /// `!x`, `typeof x`, `delete x` …
    Unary(String, Box<Node>),
    Value(Lit),
    While(LineInfo, Option<Box<Node>>),
    With(LineInfo, Box<Node>),
    /// E4X and nodes nobody has identified: they throw when reached.
    Unsupported(&'static str),
}

impl Node {
    /// The line information of a statement node.
    pub fn line(&self) -> Option<&LineInfo> {
        Some(match self {
            Node::Debugger(l)
            | Node::DoWhile(l, _)
            | Node::Expr(l, _)
            | Node::Return(l, _)
            | Node::Block(l, _)
            | Node::Throw(l, _)
            | Node::While(l, _)
            | Node::With(l, _) => l,
            Node::ForIn { body, .. }
            | Node::ForRange { body, .. }
            | Node::For { body, .. }
            | Node::Function { body, .. }
            | Node::If { body, .. }
            | Node::Try { body, .. } => body,
            Node::Jump { line, .. } | Node::Switch { line, .. } => line,
            _ => return None,
        })
    }
}

struct Reader {
    s: Vec<u8>,
    pos: usize,
    /// Zero values still owed by a run marker.
    zeros: u32,
    symbols: HashMap<u32, String>,
    v1: bool,
    depth: usize,
    deepest: usize,
}

type R<T> = Result<T, String>;

fn damaged(at: usize) -> String {
    format!("the JSXBIN data is damaged (at character {at})")
}

impl Reader {
    fn peek(&self) -> R<u8> {
        self.s
            .get(self.pos)
            .copied()
            .ok_or_else(|| "the JSXBIN data ends early".to_owned())
    }

    fn next(&mut self) -> R<u8> {
        let c = self.peek()?;
        self.pos += 1;
        Ok(c)
    }

    /// Whether the next value is a zero from a run (`A` is one zero, `0` and
    /// a count character are several).
    fn zero(&mut self) -> R<bool> {
        if self.zeros == 0 {
            self.zeros = self.run()?;
        }
        if self.zeros > 0 {
            self.zeros -= 1;
            return Ok(true);
        }
        Ok(false)
    }

    fn run(&mut self) -> R<u32> {
        match self.s.get(self.pos) {
            Some(b'A') => {
                self.pos += 1;
                Ok(1)
            }
            Some(b'0') => {
                self.pos += 1;
                let n = i64::from(self.next()?) - 0x3F;
                if n <= 0 {
                    return Err(damaged(self.pos));
                }
                let n = n as u32;
                Ok(if n > 0x1B { n + self.run()? } else { n })
            }
            _ => Ok(0),
        }
    }

    fn byte(&mut self) -> R<u8> {
        if self.zero()? {
            return Ok(0);
        }
        let at = self.pos;
        match self.next()? {
            c @ b'A'..=b'Z' => Ok(c - b'A'),
            c @ b'g'..=b'n' => {
                let low = match self.next()? {
                    d @ b'A'..=b'Z' => d - b'A',
                    d @ b'a'..=b'f' => d - b'a' + 26,
                    _ => return Err(damaged(at)),
                };
                Ok((c - b'g') * 32 + low)
            }
            _ => Err(damaged(at)),
        }
    }

    /// A number or character: (negative, magnitude), `None` for a zero run.
    fn literal(&mut self) -> R<Option<(bool, u32)>> {
        if self.zero()? {
            return Ok(None);
        }
        let negative = self.peek()? == b'y';
        if negative {
            self.pos += 1;
        }
        let value = match self.peek()? {
            b'4' => {
                self.pos += 1;
                let mut b = [0; 4];
                for x in &mut b {
                    *x = self.byte()?;
                }
                u32::from_le_bytes(b)
            }
            b'2' => {
                self.pos += 1;
                let mut b = [0; 2];
                for x in &mut b {
                    *x = self.byte()?;
                }
                u32::from(u16::from_le_bytes(b))
            }
            _ => u32::from(self.byte()?),
        };
        Ok(Some((negative, value)))
    }

    fn number(&mut self) -> R<i64> {
        Ok(match self.literal()? {
            None => 0,
            Some((true, v)) => -i64::from(v),
            Some((false, v)) => i64::from(v),
        })
    }

    fn length(&mut self) -> R<u32> {
        Ok(self.number()?.unsigned_abs().min(u64::from(u32::MAX)) as u32)
    }

    /// A count of items still to read, bounded by what the data can hold.
    fn count(&mut self) -> R<usize> {
        let n = self.length()? as usize;
        if n > (self.s.len() - self.pos + 1) * 64 {
            return Err(damaged(self.pos));
        }
        Ok(n)
    }

    fn units(&mut self) -> R<Vec<u16>> {
        let n = self.count()?;
        let mut out = Vec::with_capacity(n.min(4096));
        for _ in 0..n {
            let code = self.literal()?.map_or(0, |(_, v)| v);
            match u16::try_from(code) {
                Ok(unit) => out.push(unit),
                Err(_) => {
                    let c = char::from_u32(code).ok_or_else(|| damaged(self.pos))?;
                    out.extend(c.encode_utf16(&mut [0; 2]).iter());
                }
            }
        }
        Ok(out)
    }

    fn text(&mut self) -> R<String> {
        Ok(String::from_utf16_lossy(&self.units()?))
    }

    fn bool(&mut self) -> R<bool> {
        let at = self.pos;
        match self.next()? {
            b't' => Ok(true),
            b'f' => Ok(false),
            _ => Err(damaged(at)),
        }
    }

    /// A name: defined here (`z`, the text, its number) or by number.
    fn id(&mut self) -> R<String> {
        if self.peek()? == b'z' {
            self.pos += 1;
            let name = self.text()?;
            let id = self.length()?;
            self.symbols.insert(id, name.clone());
            return Ok(name);
        }
        let id = self.length()?;
        self.symbols
            .get(&id)
            .cloned()
            .ok_or_else(|| damaged(self.pos))
    }

    /// A name and (2.0) a flag.
    fn reference(&mut self) -> R<String> {
        let name = self.id()?;
        if !self.v1 {
            self.bool()?;
        }
        Ok(name)
    }

    fn double(&mut self) -> R<f64> {
        if self.peek()? == b'8' {
            self.pos += 1;
            let mut b = [0; 8];
            for x in &mut b {
                *x = self.byte()?;
            }
            return Ok(f64::from_le_bytes(b));
        }
        Ok(self.number()? as f64)
    }

    fn variant(&mut self) -> R<Option<Lit>> {
        if self.peek()? == b'n' {
            self.pos += 1;
            return Ok(None);
        }
        self.value().map(Some)
    }

    fn value(&mut self) -> R<Lit> {
        let at = self.pos;
        Ok(match self.next()? {
            b'a' => Lit::Undefined,
            b'b' => Lit::Null,
            b'c' => Lit::Bool(self.bool()?),
            b'd' => Lit::Num(self.double()?),
            b'e' => Lit::Str(self.units()?),
            _ => return Err(damaged(at)),
        })
    }

    fn line_info(&mut self) -> R<LineInfo> {
        let line = self.length()?;
        let body = self.node()?.map(Box::new);
        let labels = (0..self.count()?)
            .map(|_| self.id())
            .collect::<R<Vec<_>>>()?;
        Ok(LineInfo { line, body, labels })
    }

    fn signature(&mut self) -> R<Signature> {
        let symbols = (0..self.count()?)
            .map(|_| Ok((self.id()?, self.length()?)))
            .collect::<R<Vec<_>>>()?;
        self.length()?;
        self.length()?;
        self.length()?;
        let name = self.id()?;
        let wrapper = self.number()?;
        Ok(Signature {
            symbols,
            name,
            wrapper,
        })
    }

    fn list(&mut self) -> R<Vec<Option<Node>>> {
        (0..self.count()?).map(|_| self.node()).collect()
    }

    fn boxed(&mut self) -> R<Box<Node>> {
        let at = self.pos;
        self.node()?.map(Box::new).ok_or_else(|| damaged(at))
    }

    fn opt(&mut self) -> R<Option<Box<Node>>> {
        Ok(self.node()?.map(Box::new))
    }

    fn node(&mut self) -> R<Option<Node>> {
        if self.depth >= MAX_DEPTH {
            return Err("the JSXBIN script is nested too deeply".into());
        }
        self.depth += 1;
        self.deepest = self.deepest.max(self.depth);
        let node = self.node_inner();
        self.depth -= 1;
        node
    }

    fn node_inner(&mut self) -> R<Option<Node>> {
        let at = self.pos;
        Ok(Some(match self.next()? {
            b'n' => return Ok(None),
            b'R' => {
                let items = self.list()?;
                self.bool()?;
                Node::Args(items)
            }
            b'A' => Node::Array(self.opt()?),
            b'Q' => {
                self.reference()?;
                let object = self.boxed()?;
                Node::Index(object, self.boxed()?)
            }
            b'S' => {
                let target = Box::new(Node::Name(self.id()?));
                self.length()?;
                let value = self.opt()?;
                let literal = self.variant()?;
                let compound = self.bool()?;
                let declare = self.bool()?;
                Node::Assign {
                    target,
                    value,
                    literal,
                    compound,
                    declare,
                }
            }
            b'B' => {
                let target = self.boxed()?;
                let value = self.opt()?;
                let literal = self.variant()?;
                let compound = self.bool()?;
                Node::Assign {
                    target,
                    value,
                    literal,
                    compound,
                    declare: false,
                }
            }
            b'G' => {
                let target = Box::new(Node::Name(self.id()?));
                self.length()?;
                let value = self.opt()?;
                let literal = self.variant()?;
                self.bool()?;
                self.bool()?;
                Node::Assign {
                    target,
                    value,
                    literal,
                    compound: false,
                    declare: true,
                }
            }
            c @ (b'C' | b'U') => {
                let op = self.id()?;
                let left = self.opt()?;
                let right = self.opt()?;
                let left_lit = self.variant()?;
                let right_lit = self.variant()?;
                let _ = c;
                Node::Binary {
                    op,
                    left,
                    right,
                    left_lit,
                    right_lit,
                }
            }
            b'd' => {
                let test = self.boxed()?;
                let yes = self.boxed()?;
                Node::Conditional(test, yes, self.boxed()?)
            }
            b'H' => Node::Debugger(self.line_info()?),
            b'i' | b'h' => {
                let op = self.id()?;
                Node::Unary(op, self.boxed()?)
            }
            b'I' => {
                let body = self.line_info()?;
                Node::DoWhile(body, self.boxed()?)
            }
            b'J' => {
                let line = self.line_info()?;
                Node::Expr(line, self.boxed()?)
            }
            b'L' => {
                let body = self.line_info()?;
                let var = self.boxed()?;
                let object = self.boxed()?;
                self.length()?;
                self.id()?;
                let each = !self.v1 && self.bool()?;
                Node::ForIn {
                    body,
                    var,
                    object,
                    each,
                }
            }
            b'a' => {
                let body = self.line_info()?;
                let var = self.boxed()?;
                let start = self.double()?;
                let bound = self.boxed()?;
                let step = self.double()?;
                self.length()?;
                let op = self.id()?;
                Node::ForRange {
                    body,
                    var,
                    start,
                    bound,
                    step,
                    op,
                }
            }
            b'K' => {
                let body = self.line_info()?;
                let init = self.opt()?;
                let test = self.opt()?;
                let update = self.opt()?;
                Node::For {
                    body,
                    init,
                    test,
                    update,
                }
            }
            b'E' => {
                let callee = self.boxed()?;
                let args = self.opt()?;
                let new = self.bool()?;
                Node::Call { callee, args, new }
            }
            b'M' => {
                let body = self.line_info()?;
                let sig = self.signature()?;
                self.length()?;
                Node::Function { body, sig }
            }
            b'N' => {
                self.line_info()?;
                Node::FunctionExpr(self.boxed()?)
            }
            b'j' | b'V' => {
                let name = self.reference()?;
                if self.s[at] == b'V' {
                    self.length()?;
                }
                Node::Name(name)
            }
            b'e' => {
                self.reference()?;
                Node::This
            }
            b'O' => {
                let body = self.line_info()?;
                let test = self.boxed()?;
                let other = self.opt()?;
                Node::If { body, test, other }
            }
            b'T' => {
                let target = Box::new(Node::Name(self.id()?));
                self.length()?;
                let delta = self.double()?;
                let postfix = self.bool()?;
                Node::Increment {
                    target,
                    delta,
                    postfix,
                }
            }
            b'P' => {
                let target = self.boxed()?;
                let delta = self.number()? as f64;
                let postfix = self.bool()?;
                Node::Increment {
                    target,
                    delta,
                    postfix,
                }
            }
            b'D' => {
                let line = self.line_info()?;
                let label = self.id()?;
                let brk = self.bool()?;
                Node::Jump { line, label, brk }
            }
            b'X' => {
                let name = self.reference()?;
                Node::Member(self.opt()?, name)
            }
            b'W' => {
                self.id()?;
                let props = (0..self.count()?)
                    .map(|_| Ok((self.id()?, self.node()?)))
                    .collect::<R<Vec<_>>>()?;
                Node::Object(props)
            }
            b'Y' => {
                let pattern = self.units()?;
                Node::RegExp(pattern, self.text()?)
            }
            b'Z' => {
                let line = self.line_info()?;
                Node::Return(line, self.opt()?)
            }
            b'b' => {
                let line = self.line_info()?;
                let mut items = Vec::new();
                for _ in 0..self.count()? {
                    items.extend(self.node()?);
                }
                for _ in 0..self.count()? {
                    items.extend(self.node()?);
                }
                Node::Block(line, items)
            }
            b'c' => {
                let line = self.line_info()?;
                let test = self.boxed()?;
                let cases = self.list()?;
                let bodies = self.list()?;
                Node::Switch {
                    line,
                    test,
                    cases,
                    bodies,
                }
            }
            b'f' => {
                let line = self.line_info()?;
                Node::Throw(line, self.boxed()?)
            }
            b'g' => {
                let body = self.line_info()?;
                let n = self.count()?;
                let finally = self.opt()?;
                let catches = (0..n)
                    .map(|_| {
                        Ok(Catch {
                            name: self.id()?,
                            filter: self.node()?,
                            body: self.node()?,
                        })
                    })
                    .collect::<R<Vec<_>>>()?;
                Node::Try {
                    body,
                    catches,
                    finally,
                }
            }
            b'F' => Node::Value(self.value()?),
            b'l' => {
                let body = self.line_info()?;
                Node::While(body, self.opt()?)
            }
            b'm' => {
                let body = self.line_info()?;
                Node::With(body, self.boxed()?)
            }
            b's' => {
                self.id()?;
                self.node()?;
                Node::Unsupported("this ExtendScript construct is not supported")
            }
            b'k' => {
                self.node()?;
                Node::Unsupported(E4X)
            }
            b'o' => {
                for _ in 0..self.count()? {
                    self.node()?;
                    self.length()?;
                }
                Node::Unsupported(E4X)
            }
            b'p' => {
                self.reference()?;
                self.node()?;
                self.node()?;
                self.node()?;
                self.id()?;
                Node::Unsupported(E4X)
            }
            b'q' => {
                self.reference()?;
                self.node()?;
                self.node()?;
                self.node()?;
                Node::Unsupported(E4X)
            }
            b'r' => {
                self.reference()?;
                self.node()?;
                self.node()?;
                Node::Unsupported(E4X)
            }
            _ => return Err(damaged(at)),
        }))
    }
}

const E4X: &str = "E4X (XML literals and operators) is not supported";
// ---------------------------------------------------------------- lowering

fn name(s: &str) -> ast::Name {
    s.into()
}

fn lit(l: &Lit) -> ast::Lit {
    match l {
        Lit::Undefined => ast::Lit::Undefined,
        Lit::Null => ast::Lit::Null,
        Lit::Bool(b) => ast::Lit::Bool(*b),
        Lit::Num(n) => ast::Lit::Number(*n),
        Lit::Str(units) => ast::Lit::String(units.as_slice().into()),
    }
}

fn undefined() -> ast::Expr {
    ast::Expr::Lit(ast::Lit::Undefined)
}

fn boxed(e: ast::Expr) -> Box<ast::Expr> {
    Box::new(e)
}

/// An operand that is a node or, inline, a literal.
fn operand(node: Option<&Node>, literal: Option<&Lit>) -> ast::Expr {
    match (node, literal) {
        (_, Some(l)) => ast::Expr::Lit(lit(l)),
        (Some(n), None) => expr(n),
        (None, None) => undefined(),
    }
}

fn args(node: Option<&Node>) -> Vec<ast::Expr> {
    match node {
        Some(Node::Args(items)) => items
            .iter()
            .map(|i| i.as_ref().map_or_else(undefined, expr))
            .collect(),
        Some(other) => vec![expr(other)],
        None => Vec::new(),
    }
}

fn expr(node: &Node) -> ast::Expr {
    use ast::Expr as E;
    match node {
        Node::Args(items) => E::Seq(
            items
                .iter()
                .map(|i| i.as_ref().map_or_else(undefined, expr))
                .collect(),
        ),
        Node::Array(items) => E::Array(match items.as_deref() {
            Some(Node::Args(items)) => items.iter().map(|i| i.as_ref().map(expr)).collect(),
            Some(other) => vec![Some(expr(other))],
            None => Vec::new(),
        }),
        Node::Index(object, index) => E::Index(boxed(expr(object)), boxed(expr(index))),
        Node::Assign {
            target,
            value,
            literal,
            compound,
            ..
        } => {
            if *compound
                && let Some(Node::Binary {
                    op,
                    left,
                    right,
                    left_lit,
                    right_lit,
                }) = value.as_deref()
            {
                let value = match literal {
                    Some(l) => E::Lit(lit(l)),
                    None if left.is_some() || left_lit.is_some() => {
                        operand(left.as_deref(), left_lit.as_ref())
                    }
                    None => operand(right.as_deref(), right_lit.as_ref()),
                };
                return E::Assign {
                    op: ast::BinaryOp::from_token(op),
                    target: boxed(expr(target)),
                    value: boxed(value),
                };
            }
            E::Assign {
                op: None,
                target: boxed(expr(target)),
                value: boxed(operand(value.as_deref(), literal.as_ref())),
            }
        }
        Node::Binary {
            op,
            left,
            right,
            left_lit,
            right_lit,
        } => {
            let l = boxed(operand(left.as_deref(), left_lit.as_ref()));
            let r = boxed(operand(right.as_deref(), right_lit.as_ref()));
            match op.as_str() {
                "&&" => E::Logical(ast::LogicalOp::And, l, r),
                "||" => E::Logical(ast::LogicalOp::Or, l, r),
                other => match ast::BinaryOp::from_token(other) {
                    Some(op) => E::Binary(op, l, r),
                    None => E::Unsupported("an unknown JSXBIN operator"),
                },
            }
        }
        Node::Conditional(test, yes, no) => {
            E::Cond(boxed(expr(test)), boxed(expr(yes)), boxed(expr(no)))
        }
        Node::Call {
            callee,
            args: a,
            new,
        } => {
            let callee = boxed(expr(callee));
            let a = args(a.as_deref());
            if *new {
                E::New(callee, a)
            } else {
                E::Call(callee, a)
            }
        }
        Node::FunctionExpr(f) => expr(f),
        Node::Function { body, sig } => E::Function(function(body, sig, false)),
        Node::Name(n) => match n.as_str() {
            "this" => E::This,
            "null" => E::Lit(ast::Lit::Null),
            "true" => E::Lit(ast::Lit::Bool(true)),
            "false" => E::Lit(ast::Lit::Bool(false)),
            _ => E::Name(name(n)),
        },
        Node::This => E::This,
        Node::Increment {
            target,
            delta,
            postfix,
        } => E::Update {
            increment: *delta >= 0.0,
            prefix: !*postfix,
            target: boxed(expr(target)),
        },
        Node::Member(object, n) => match object {
            // `a[0]` can come as a member named "0": an element, as `a["0"]`.
            Some(object) if crate::heap::array_index(&ast::js_str(n)).is_some() => E::Index(
                boxed(expr(object)),
                Box::new(E::Lit(ast::Lit::String(ast::js_str(n)))),
            ),
            Some(object) => E::Member(boxed(expr(object)), name(n)),
            None => E::Name(name(n)),
        },
        Node::Object(props) => E::Object(
            props
                .iter()
                .map(|(key, value)| {
                    (
                        ast::js_str(key),
                        value.as_ref().map_or_else(undefined, expr),
                    )
                })
                .collect(),
        ),
        Node::RegExp(pattern, flags) => E::RegExp {
            pattern: pattern.as_slice().into(),
            flags: flags.clone(),
        },
        Node::Unary(op, operand) => match ast::UnaryOp::from_token(op) {
            Some(op) => E::Unary(op, boxed(expr(operand))),
            None => E::Unsupported("an unknown JSXBIN operator"),
        },
        Node::Value(l) => E::Lit(lit(l)),
        Node::Unsupported(what) => E::Unsupported(what),
        // A statement where an expression belongs: the data is damaged.
        _ => E::Unsupported("a JSXBIN statement inside an expression"),
    }
}

/// The parameters (in order) and the body of a function, its locals
/// declared first (JSXBIN lists them in the signature).
fn function(body: &LineInfo, sig: &Signature, root: bool) -> Arc<ast::Function> {
    let mut params: Vec<&(String, u32)> = sig
        .symbols
        .iter()
        .filter(|(_, i)| i & 0xF000_0000 == PARAMETER)
        .collect();
    params.sort_by_key(|(_, i)| *i);
    Arc::new(ast::Function {
        name: (!sig.name.is_empty()).then(|| name(&sig.name)),
        params: params.iter().map(|(n, _)| name(n)).collect(),
        body: function_body(body, sig, root),
        line: body.line,
        text: None,
    })
}

fn function_body(body: &LineInfo, sig: &Signature, root: bool) -> Vec<ast::Stmt> {
    let params: Vec<&str> = sig
        .symbols
        .iter()
        .filter(|(_, i)| i & 0xF000_0000 == PARAMETER)
        .map(|(n, _)| n.as_str())
        .collect();
    let mut locals: Vec<&str> = Vec::new();
    for (n, index) in &sig.symbols {
        if index & 0xF000_0000 != PARAMETER
            && !n.is_empty()
            && !matches!(n.as_str(), "arguments" | "this")
            && (root || *n != sig.name)
            && !params.contains(&n.as_str())
            && !locals.contains(&n.as_str())
        {
            locals.push(n);
        }
    }
    let mut out = Vec::new();
    if !locals.is_empty() {
        out.push(ast::Stmt {
            line: body.line,
            kind: ast::StmtKind::Var {
                constant: false,
                decls: locals.iter().map(|n| (name(n), None)).collect(),
            },
        });
    }
    match body.body.as_deref() {
        Some(Node::Block(_, items)) => out.extend(statements(items, body.line)),
        Some(other) => out.push(statement(other, body.line)),
        None => {}
    }
    out
}

fn lower_root(root: &Node) -> Vec<ast::Stmt> {
    match root {
        Node::Function { body, sig } => function_body(body, sig, true),
        other => vec![statement(other, 1)],
    }
}

/// Statements in source order (JSXBIN may store them otherwise).
fn statements(items: &[Node], line: u32) -> Vec<ast::Stmt> {
    let mut order: Vec<&Node> = items.iter().collect();
    order.sort_by_key(|n| n.line().map_or(0, |l| l.line));
    order.into_iter().map(|n| statement(n, line)).collect()
}

/// The body of a loop, `if` or `with`.
fn body(node: Option<&Node>, line: u32) -> Box<ast::Stmt> {
    Box::new(match node {
        Some(Node::Block(l, items)) if l.labels.is_empty() => ast::Stmt {
            line: l.line.max(line),
            kind: ast::StmtKind::Block(statements(items, line)),
        },
        Some(other) => statement(other, line),
        None => ast::Stmt {
            line,
            kind: ast::StmtKind::Empty,
        },
    })
}

/// The assignments of `var a = 1, b` (one or a comma list of them).
fn declarations(node: &Node) -> Option<Vec<(ast::Name, Option<ast::Expr>)>> {
    let decl = |n: &Node| match n {
        Node::Assign {
            declare: true,
            compound: false,
            target,
            value,
            literal,
        } => match &**target {
            Node::Name(t) | Node::Member(None, t) => {
                let init = (value.is_some() || literal.is_some())
                    .then(|| operand(value.as_deref(), literal.as_ref()));
                Some((name(t), init))
            }
            _ => None,
        },
        _ => None,
    };
    match node {
        Node::Args(items) if !items.is_empty() => {
            items.iter().map(|i| i.as_ref().and_then(decl)).collect()
        }
        n => decl(n).map(|d| vec![d]),
    }
}

fn statement(node: &Node, line: u32) -> ast::Stmt {
    let info = node.line();
    let line = info.map_or(line, |l| l.line);
    let mut stmt = ast::Stmt {
        line,
        kind: statement_kind(node, line),
    };
    for label in info.map_or(&[][..], |l| &l.labels).iter().rev() {
        stmt = ast::Stmt {
            line,
            kind: ast::StmtKind::Labeled {
                label: name(label),
                body: Box::new(stmt),
            },
        };
    }
    stmt
}

fn statement_kind(node: &Node, line: u32) -> ast::StmtKind {
    use ast::StmtKind as S;
    match node {
        Node::Expr(_, e) => match declarations(e) {
            Some(decls) => S::Var {
                constant: false,
                decls,
            },
            None => S::Expr(expr(e)),
        },
        Node::Block(_, items) => S::Block(statements(items, line)),
        Node::Function { body, sig } => {
            if sig.wrapper == 1 || sig.name.is_empty() {
                // A wrapper (around a whole script) stands for its statements.
                S::Block(function_body(body, sig, false))
            } else {
                S::Function(function(body, sig, false))
            }
        }
        Node::If {
            body: b,
            test,
            other,
        } => S::If {
            test: expr(test),
            then: body(b.body.as_deref(), line),
            otherwise: other.as_deref().map(|o| match o {
                Node::If { .. } => Box::new(statement(o, line)),
                o => body(Some(o), line),
            }),
        },
        Node::While(b, test) => S::While {
            test: test
                .as_deref()
                .map_or(ast::Expr::Lit(ast::Lit::Bool(true)), expr),
            body: body(b.body.as_deref(), line),
        },
        Node::DoWhile(b, test) => S::DoWhile {
            body: body(b.body.as_deref(), line),
            test: expr(test),
        },
        Node::For {
            body: b,
            init,
            test,
            update,
        } => S::For {
            init: init.as_deref().map(|i| match declarations(i) {
                Some(decls) => ast::ForInit::Var {
                    constant: false,
                    decls,
                },
                None => ast::ForInit::Expr(expr(i)),
            }),
            test: test.as_deref().map(expr),
            update: update.as_deref().map(expr),
            body: body(b.body.as_deref(), line),
        },
        Node::ForRange {
            body: b,
            var,
            start,
            bound,
            step,
            op,
        } => {
            let v = || boxed(expr(var));
            S::For {
                init: Some(ast::ForInit::Expr(ast::Expr::Assign {
                    op: None,
                    target: v(),
                    value: boxed(ast::Expr::Lit(ast::Lit::Number(*start))),
                })),
                test: Some(match ast::BinaryOp::from_token(op) {
                    Some(op) => ast::Expr::Binary(op, v(), boxed(expr(bound))),
                    None => ast::Expr::Unsupported("an unknown JSXBIN operator"),
                }),
                update: Some(ast::Expr::Assign {
                    op: Some(ast::BinaryOp::Add),
                    target: v(),
                    value: boxed(ast::Expr::Lit(ast::Lit::Number(*step))),
                }),
                body: body(b.body.as_deref(), line),
            }
        }
        Node::ForIn {
            body: b,
            var,
            object,
            each,
        } => {
            let target = match &**var {
                Node::Assign { target, .. } => &**target,
                other => other,
            };
            S::ForIn {
                target: ast::ForInTarget::Expr(expr(target)),
                object: expr(object),
                each: *each,
                body: body(b.body.as_deref(), line),
            }
        }
        Node::Return(_, value) => S::Return(value.as_deref().map(expr)),
        Node::Throw(_, value) => S::Throw(expr(value)),
        Node::Jump { label, brk, .. } => {
            let label = (!label.is_empty()).then(|| name(label));
            if *brk {
                S::Break(label)
            } else {
                S::Continue(label)
            }
        }
        Node::Debugger(_) => S::Debugger,
        Node::With(b, object) => S::With {
            object: expr(object),
            body: body(b.body.as_deref(), line),
        },
        Node::Switch {
            test,
            cases,
            bodies,
            ..
        } => {
            let mut out = Vec::new();
            for (i, case) in cases.iter().enumerate() {
                let tests: Vec<Option<ast::Expr>> = match case {
                    // `default:` is a case without values (or with empty ones).
                    Some(Node::Args(values)) if values.iter().any(Option::is_some) => {
                        values.iter().flatten().map(|v| Some(expr(v))).collect()
                    }
                    Some(Node::Args(_)) | None => vec![None],
                    Some(value) => vec![Some(expr(value))],
                };
                let stmts = match bodies.get(i).and_then(Option::as_ref) {
                    Some(Node::Block(l, items)) if l.labels.is_empty() => statements(items, line),
                    Some(other) => vec![statement(other, line)],
                    None => Vec::new(),
                };
                let last = tests.len() - 1;
                for (k, test) in tests.into_iter().enumerate() {
                    out.push(ast::Case {
                        test,
                        body: if k == last { stmts.clone() } else { Vec::new() },
                        line,
                    });
                }
            }
            S::Switch {
                discriminant: expr(test),
                cases: out,
            }
        }
        Node::Try {
            body: b,
            catches,
            finally,
        } => {
            let block = |n: Option<&Node>| match n {
                Some(Node::Block(l, items)) if l.labels.is_empty() => statements(items, line),
                Some(other) => vec![statement(other, line)],
                None => Vec::new(),
            };
            S::Try {
                block: block(b.body.as_deref()),
                catches: catches
                    .iter()
                    .map(|c| ast::Catch {
                        param: name(&c.name),
                        filter: c.filter.as_ref().map(expr),
                        body: block(c.body.as_ref()),
                    })
                    .collect(),
                finally: finally.as_deref().map(|f| block(Some(f))),
            }
        }
        other => S::Expr(expr(other)),
    }
}

#[cfg(test)]
mod tests;
