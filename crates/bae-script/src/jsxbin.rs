//! JSXBIN: ExtendScript's compiled scripts (`@JSXBIN@ES@2.0@…`, also 1.0 and 2.1),
//! turned back into JavaScript in memory so the QuickJS engine runs them like
//! `.jsx` files (until `bae-extendscript` runs them from its syntax tree).
//! The JavaScript only ever goes to the engine: it is not written to disk,
//! logged or shown. The format is read by `bae_extendscript::jsxbin`.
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
//! The JavaScript is written for the engine rather than for reading: operands
//! are parenthesized wherever precedence needs it, every function declares its
//! locals, and statements keep their source lines, so error lines match After
//! Effects'.

pub use bae_extendscript::jsxbin::is_jsxbin;
use bae_extendscript::jsxbin::{LineInfo, Lit, Node, PARAMETER, Signature};
use bae_model::ColdSort as _;

/// Nodes nested deeper than this are refused (the printer recurses).
const MAX_DEPTH: usize = 1500;
/// Reserved (not committed) stack of the printing thread.
const DECODE_STACK: usize = 256 << 20;

type R<T> = Result<T, String>;

/// The JavaScript of a JSXBIN script.
pub fn decode(source: &str) -> Result<String, String> {
    // Reading and printing recurse once per nesting level: a thread of their
    // own gives them room whichever thread runs the script.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("jsxbin".into())
            .stack_size(DECODE_STACK)
            .spawn_scoped(scope, || decode_here(source))
            .map_err(|e| e.to_string())?
            .join()
            .map_err(|_| "the JSXBIN script could not be read".to_owned())?
    })
}

fn decode_here(source: &str) -> Result<String, String> {
    let root = bae_extendscript::jsxbin::read_nodes(source)?;
    let mut p = Printer::default();
    match &root {
        Node::Function { body, sig, .. } => p.function_body(body, sig, true)?,
        other => p.statement(other)?,
    }
    Ok(p.out)
}

/// `source` with each `eval("@JSXBIN@…")` call's string replaced by its
/// JavaScript (scripts that wrap their JSXBIN this way), or `None` when it has
/// none.
pub fn expand_embedded(source: &str) -> Option<String> {
    if !source.contains("@JSXBIN@") {
        return None;
    }
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    let mut changed = false;
    while let Some(at) = rest.find("eval") {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let word_start = !before
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.');
        let call = from["eval".len()..].trim_start();
        let replaced = word_start
            .then(|| call.strip_prefix('('))
            .flatten()
            .and_then(|args| {
                let args = args.trim_start();
                let (text, len) = js_string(args)?;
                let after = args[len..].trim_start();
                let after = after.strip_prefix(')')?;
                is_jsxbin(&text).then_some(())?;
                let js = decode(&text).ok()?;
                Some((format!("eval({})", js_literal(&js)), after))
            });
        match replaced {
            Some((call, after)) => {
                out.push_str(&call);
                rest = after;
                changed = true;
            }
            None => {
                out.push_str("eval");
                rest = &from["eval".len()..];
            }
        }
    }
    out.push_str(rest);
    changed.then_some(out)
}

/// The value of the JavaScript string literal at the start of `s` and its
/// length in bytes.
fn js_string(s: &str) -> Option<(String, usize)> {
    let quote = s.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let mut out = String::new();
    let mut chars = s.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            c if c == quote => return Some((out, i + 1)),
            '\\' => match chars.next()?.1 {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'v' => out.push('\u{b}'),
                '0' => out.push('\0'),
                // Line continuations (JSXBIN is often split with "\" + newline).
                '\n' | '\u{2028}' | '\u{2029}' => {}
                '\r' => {
                    if s[i + 2..].starts_with('\n') {
                        chars.next();
                    }
                }
                'x' => {
                    let hex: String = (0..2).filter_map(|_| chars.next().map(|c| c.1)).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                'u' => {
                    let hex: String = (0..4).filter_map(|_| chars.next().map(|c| c.1)).collect();
                    out.push(
                        char::from_u32(u32::from_str_radix(&hex, 16).ok()?).unwrap_or('\u{fffd}'),
                    );
                }
                other => out.push(other),
            },
            '\n' | '\r' => return None,
            c => out.push(c),
        }
    }
    None
}

/// Precedence levels, higher binds tighter.
mod prec {
    pub const COMMA: u8 = 1;
    pub const ASSIGN: u8 = 3;
    pub const CONDITIONAL: u8 = 4;
    pub const OR: u8 = 5;
    pub const UNARY: u8 = 16;
    pub const POSTFIX: u8 = 17;
    pub const CALL: u8 = 19;
    pub const PRIMARY: u8 = 20;
}

fn binary_prec(op: &str) -> Option<u8> {
    Some(match op {
        "*" | "/" | "%" => 14,
        "+" | "-" => 13,
        "<<" | ">>" | ">>>" => 12,
        "<" | ">" | "<=" | ">=" | "instanceof" | "in" => 11,
        "==" | "!=" | "===" | "!==" => 10,
        "&" => 9,
        "^" => 8,
        "|" => 7,
        "&&" => 6,
        "||" => prec::OR,
        _ => return None,
    })
}

fn lit_prec(lit: &Lit) -> u8 {
    match lit {
        Lit::Undefined => prec::UNARY,
        Lit::Num(n) if n.is_sign_negative() => prec::UNARY,
        _ => prec::PRIMARY,
    }
}

fn node_prec(node: &Node) -> u8 {
    match node {
        Node::Args(_) => prec::COMMA,
        Node::Assign { .. } => prec::ASSIGN,
        Node::Conditional(..) => prec::CONDITIONAL,
        Node::Binary {
            op,
            left,
            right,
            left_lit,
            right_lit,
        } => {
            let one_sided =
                (left.is_none() && left_lit.is_none()) || (right.is_none() && right_lit.is_none());
            if one_sided {
                // Only meaningful inside a compound assignment.
                prec::PRIMARY
            } else {
                binary_prec(op).unwrap_or(0)
            }
        }
        Node::Unary(..) => prec::UNARY,
        Node::Increment { postfix: true, .. } => prec::POSTFIX,
        Node::Increment { postfix: false, .. } => prec::UNARY,
        Node::Call { .. } | Node::Member(..) | Node::Index(..) | Node::Unsupported(_) => prec::CALL,
        Node::Value(lit) => lit_prec(lit),
        _ => prec::PRIMARY,
    }
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

const RESERVED: &[&str] = &[
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "new",
    "null",
    "return",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "let",
    "static",
    "implements",
    "interface",
    "package",
    "private",
    "protected",
    "public",
    "await",
];

/// A variable, function or label name as JavaScript accepts it. Compiled
/// scripts may use any text as a name (obfuscators do): those names get a
/// spelling of their own, the same everywhere in the script.
fn ident(name: &str) -> std::borrow::Cow<'_, str> {
    if is_identifier(name) && !RESERVED.contains(&name) {
        return name.into();
    }
    let mut out = String::from("$jsxbin_");
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else {
            out.push_str(&format!("${:x}$", u32::from(c)));
        }
    }
    out.into()
}

/// A JavaScript string literal (ASCII only, so any code unit survives).
fn js_literal_units(units: &[u16]) -> String {
    let mut out = String::with_capacity(units.len() + 2);
    out.push('"');
    for &u in units {
        match u {
            0x22 => out.push_str("\\\""),
            0x5C => out.push_str("\\\\"),
            0x0A => out.push_str("\\n"),
            0x0D => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x20..=0x7E => out.push(char::from(u as u8)),
            _ => out.push_str(&format!("\\u{u:04x}")),
        }
    }
    out.push('"');
    out
}

fn js_literal(s: &str) -> String {
    js_literal_units(&s.encode_utf16().collect::<Vec<_>>())
}

fn number(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if n == 0.0 && n.is_sign_negative() {
        "-0".into()
    } else {
        format!("{n}")
    }
}

#[derive(Default)]
struct Printer {
    out: String,
    /// The line `out` ends on (0-based, as JSXBIN counts).
    line: u32,
    depth: usize,
    /// Temporaries for `for each` loops.
    temps: u32,
}

impl Printer {
    fn w(&mut self, s: &str) {
        self.out.push_str(s);
    }

    /// Moves to `line` so statements keep their source line.
    fn at(&mut self, line: u32) {
        while self.line < line {
            self.out.push('\n');
            self.line += 1;
        }
    }

    fn enter(&mut self) -> R<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the JSXBIN script is nested too deeply".into());
        }
        Ok(())
    }

    fn lit(&mut self, lit: &Lit) {
        match lit {
            Lit::Undefined => self.w("void 0"),
            Lit::Null => self.w("null"),
            Lit::Bool(b) => self.w(if *b { "true" } else { "false" }),
            Lit::Num(n) => {
                let s = number(*n);
                self.w(&s);
            }
            Lit::Str(units) => {
                let s = js_literal_units(units);
                self.w(&s);
            }
        }
    }

    /// `node`, parenthesized when it binds looser than `min`.
    fn expr(&mut self, node: &Node, min: u8) -> R<()> {
        self.enter()?;
        let wrap = node_prec(node) < min;
        if wrap {
            self.w("(");
        }
        self.expr_inner(node)?;
        if wrap {
            self.w(")");
        }
        self.depth -= 1;
        Ok(())
    }

    fn operand(&mut self, node: Option<&Node>, lit: Option<&Lit>, min: u8) -> R<()> {
        match (node, lit) {
            (Some(n), _) => self.expr(n, min),
            (None, Some(l)) => {
                let wrap = lit_prec(l) < min;
                if wrap {
                    self.w("(");
                }
                self.lit(l);
                if wrap {
                    self.w(")");
                }
                Ok(())
            }
            (None, None) => Err("a JSXBIN operand is missing".into()),
        }
    }

    /// The object of `.name`, `[i]` or a call.
    fn object(&mut self, node: &Node) -> R<()> {
        if matches!(node, Node::Value(Lit::Num(_))) {
            self.w("(");
            self.expr(node, 0)?;
            self.w(")");
            return Ok(());
        }
        self.expr(node, prec::CALL)
    }

    fn args(&mut self, args: Option<&Node>) -> R<()> {
        self.w("(");
        match args {
            Some(Node::Args(items)) => {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    match item {
                        Some(n) => self.expr(n, prec::ASSIGN)?,
                        None => self.w("void 0"),
                    }
                }
            }
            Some(other) => self.expr(other, prec::ASSIGN)?,
            None => {}
        }
        self.w(")");
        Ok(())
    }

    fn expr_inner(&mut self, node: &Node) -> R<()> {
        match node {
            Node::Args(items) => {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    match item {
                        Some(n) => self.expr(n, prec::ASSIGN)?,
                        None => self.w("void 0"),
                    }
                }
            }
            Node::Array(items) => {
                self.w("[");
                match items.as_deref() {
                    Some(Node::Args(items)) => {
                        for (i, item) in items.iter().enumerate() {
                            if i > 0 {
                                self.w(", ");
                            }
                            if let Some(n) = item {
                                self.expr(n, prec::ASSIGN)?;
                            }
                        }
                        // A trailing hole needs its own comma.
                        if items.last().is_some_and(Option::is_none) {
                            self.w(",");
                        }
                    }
                    Some(other) => self.expr(other, prec::ASSIGN)?,
                    None => {}
                }
                self.w("]");
            }
            Node::Index(object, index) => {
                self.object(object)?;
                self.w("[");
                self.expr(index, 0)?;
                self.w("]");
            }
            Node::Assign {
                target,
                value,
                literal,
                compound,
                ..
            } => {
                self.expr(target, prec::CALL)?;
                if *compound {
                    let Some(Node::Binary {
                        op,
                        left,
                        right,
                        left_lit,
                        right_lit,
                    }) = value.as_deref()
                    else {
                        return Err("a JSXBIN compound assignment is damaged".into());
                    };
                    self.w(&format!(" {op}= "));
                    match literal {
                        Some(l) => self.operand(None, Some(l), prec::ASSIGN)?,
                        None => {
                            let (n, l) = if left.is_some() || left_lit.is_some() {
                                (left.as_deref(), left_lit.as_ref())
                            } else {
                                (right.as_deref(), right_lit.as_ref())
                            };
                            self.operand(n, l, prec::ASSIGN)?;
                        }
                    }
                } else {
                    self.w(" = ");
                    self.operand(value.as_deref(), literal.as_ref(), prec::ASSIGN)?;
                }
            }
            Node::Binary {
                op,
                left,
                right,
                left_lit,
                right_lit,
            } => {
                let p = binary_prec(op).unwrap_or(prec::PRIMARY);
                self.operand(left.as_deref(), left_lit.as_ref(), p)?;
                self.w(&format!(" {op} "));
                self.operand(right.as_deref(), right_lit.as_ref(), p + 1)?;
            }
            Node::Conditional(test, yes, no) => {
                self.expr(test, prec::OR)?;
                self.w(" ? ");
                self.expr(yes, prec::ASSIGN)?;
                self.w(" : ");
                self.expr(no, prec::ASSIGN)?;
            }
            Node::Call { callee, args, new } => {
                if *new {
                    self.w("new ");
                    if has_call(callee) {
                        self.w("(");
                        self.expr(callee, 0)?;
                        self.w(")");
                    } else {
                        self.object(callee)?;
                    }
                } else {
                    self.object(callee)?;
                }
                self.args(args.as_deref())?;
            }
            Node::FunctionExpr(f) => match &**f {
                Node::Function { body, sig } => self.function(body, sig)?,
                other => self.expr(other, 0)?,
            },
            Node::Function { body, sig } => self.function(body, sig)?,
            Node::Name(name) => match name.as_str() {
                "this" | "null" | "true" | "false" => self.w(name),
                _ => self.w(&ident(name)),
            },
            Node::This => self.w("this"),
            Node::Increment {
                target,
                delta,
                postfix,
            } => {
                let op = if *delta < 0.0 { "--" } else { "++" };
                if !*postfix {
                    self.w(op);
                }
                self.expr(target, prec::CALL)?;
                if *postfix {
                    self.w(op);
                }
            }
            Node::Member(object, name) => {
                if let Some(object) = object {
                    self.object(object)?;
                    if is_identifier(name) {
                        self.w(".");
                        self.w(name);
                    } else {
                        let s = js_literal(name);
                        self.w(&format!("[{s}]"));
                    }
                } else {
                    self.w(&ident(name));
                }
            }
            Node::Object(props) => {
                self.w("{");
                for (i, (key, value)) in props.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    if is_identifier(key) {
                        self.w(key);
                    } else {
                        let s = js_literal(key);
                        self.w(&s);
                    }
                    self.w(": ");
                    match value {
                        Some(v) => self.expr(v, prec::ASSIGN)?,
                        None => self.w("void 0"),
                    }
                }
                self.w("}");
            }
            Node::RegExp(pattern, flags) => {
                self.w("/");
                if pattern.is_empty() {
                    self.w("(?:)");
                }
                for &u in pattern {
                    match u {
                        0x0A => self.w("\\n"),
                        0x0D => self.w("\\r"),
                        0x20..=0x7E => self.out.push(char::from(u as u8)),
                        _ => self.w(&format!("\\u{u:04x}")),
                    }
                }
                self.w("/");
                self.w(flags);
            }
            Node::Unary(op, operand) => {
                self.w(op);
                if op.chars().all(char::is_alphabetic) {
                    self.w(" ");
                }
                let at = self.out.len();
                self.expr(operand, prec::UNARY)?;
                // `- -x`, `+ +x` and `- --x` must not run together.
                let next = self.out[at..].chars().next();
                if matches!((op.as_str(), next), ("-", Some('-')) | ("+", Some('+'))) {
                    self.out.insert(at, ' ');
                }
            }
            Node::Value(lit) => self.lit(lit),
            Node::Unsupported(what) => {
                let s = js_literal(what);
                self.w(&format!(
                    "(function () {{ throw new SyntaxError({s}); }})()"
                ));
            }
            statement => {
                return Err(format!(
                    "a JSXBIN statement appears inside an expression ({})",
                    kind(statement)
                ));
            }
        }
        Ok(())
    }

    fn function(&mut self, body: &LineInfo, sig: &Signature) -> R<()> {
        self.w("function ");
        if !sig.name.is_empty() {
            self.w(&ident(&sig.name));
        }
        self.w("(");
        let mut params: Vec<&(String, u32)> = sig
            .symbols
            .iter()
            .filter(|(_, i)| i & 0xF000_0000 == PARAMETER)
            .collect();
        params.cold_sort_by_key(|(_, i)| *i);
        for (i, (name, _)) in params.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.w(&ident(name));
        }
        self.w(") {");
        self.function_body(body, sig, false)?;
        self.w("}");
        Ok(())
    }

    /// Local declarations and statements of a function (or the whole script).
    fn function_body(&mut self, body: &LineInfo, sig: &Signature, root: bool) -> R<()> {
        let params: Vec<&str> = sig
            .symbols
            .iter()
            .filter(|(_, i)| i & 0xF000_0000 == PARAMETER)
            .map(|(n, _)| n.as_str())
            .collect();
        let mut locals: Vec<&str> = Vec::new();
        for (name, index) in &sig.symbols {
            if index & 0xF000_0000 != PARAMETER
                && !name.is_empty()
                && !matches!(name.as_str(), "arguments" | "this")
                && (root || *name != sig.name)
                && !params.contains(&name.as_str())
                && !locals.contains(&name.as_str())
            {
                locals.push(name);
            }
        }
        if !locals.is_empty() {
            let names: Vec<_> = locals.iter().map(|n| ident(n)).collect();
            self.w(&format!("var {}; ", names.join(", ")));
        }
        match body.body.as_deref() {
            Some(Node::Block(_, items)) => self.statements(items),
            Some(other) => self.statement(other),
            None => Ok(()),
        }
    }

    fn statements(&mut self, items: &[Node]) -> R<()> {
        let mut order: Vec<&Node> = items.iter().collect();
        order.cold_sort_by_key(|n| n.line().map_or(0, |l| l.line));
        for item in order {
            self.statement(item)?;
        }
        Ok(())
    }

    /// `{ … }` around the body of a loop, `if` or `with`.
    fn block(&mut self, body: Option<&Node>) -> R<()> {
        self.w("{");
        match body {
            Some(Node::Block(line, items)) if line.labels.is_empty() => self.statements(items)?,
            Some(other) => self.statement(other)?,
            None => {}
        }
        self.w("}");
        Ok(())
    }

    fn labels(&mut self, line: &LineInfo) {
        self.at(line.line);
        for label in &line.labels {
            self.w(&ident(label));
            self.w(": ");
        }
    }

    /// An expression statement: parenthesized when it would start like a
    /// block or a function declaration.
    fn expression_statement(&mut self, node: &Node) -> R<()> {
        if let Some(decls) = declarations(node) {
            self.w("var ");
            self.declarations(&decls)?;
            self.w(";");
            return Ok(());
        }
        let at = self.out.len();
        self.expr(node, 0)?;
        let text = &self.out[at..];
        if text.starts_with('{') || text.starts_with("function") {
            self.out.insert(at, '(');
            self.w(")");
        }
        self.w(";");
        Ok(())
    }

    fn declarations(&mut self, decls: &[&Node]) -> R<()> {
        for (i, d) in decls.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match d {
                Node::Assign {
                    target,
                    value: None,
                    literal: None,
                    ..
                } => self.expr(target, prec::CALL)?,
                other => self.expr(other, prec::ASSIGN)?,
            }
        }
        Ok(())
    }

    fn for_init(&mut self, init: &Node) -> R<()> {
        if let Some(decls) = declarations(init) {
            self.w("var ");
            return self.declarations(&decls);
        }
        self.expr(init, 0)
    }

    fn statement(&mut self, node: &Node) -> R<()> {
        self.enter()?;
        if let Some(line) = node.line() {
            self.labels(line);
        }
        match node {
            Node::Expr(_, expr) => self.expression_statement(expr)?,
            Node::Block(_, items) => {
                self.w("{");
                self.statements(items)?;
                self.w("}");
            }
            Node::Function { body, sig } => {
                if sig.wrapper == 1 {
                    // A wrapper (around a whole script) stands for its statements.
                    self.function_body(body, sig, false)?;
                } else if sig.name.is_empty() {
                    self.w("{");
                    self.function_body(body, sig, false)?;
                    self.w("}");
                } else {
                    self.function(body, sig)?;
                }
            }
            Node::If { body, test, other } => {
                self.w("if (");
                self.expr(test, 0)?;
                self.w(") ");
                self.block(body.body.as_deref())?;
                if let Some(other) = other {
                    self.w(" else ");
                    match &**other {
                        Node::If { .. } => self.statement(other)?,
                        other => self.block(Some(other))?,
                    }
                }
            }
            Node::While(body, test) => {
                self.w("while (");
                match test {
                    Some(t) => self.expr(t, 0)?,
                    None => self.w("true"),
                }
                self.w(") ");
                self.block(body.body.as_deref())?;
            }
            Node::DoWhile(body, test) => {
                self.w("do ");
                self.block(body.body.as_deref())?;
                self.w(" while (");
                self.expr(test, 0)?;
                self.w(");");
            }
            Node::For {
                body,
                init,
                test,
                update,
            } => {
                self.w("for (");
                if let Some(init) = init {
                    self.for_init(init)?;
                }
                self.w("; ");
                if let Some(test) = test {
                    self.expr(test, 0)?;
                }
                self.w("; ");
                if let Some(update) = update {
                    self.expr(update, 0)?;
                }
                self.w(") ");
                self.block(body.body.as_deref())?;
            }
            Node::ForRange {
                body,
                var,
                start,
                bound,
                step,
                op,
            } => {
                self.w("for (");
                self.expr(var, prec::CALL)?;
                self.w(" = ");
                self.lit(&Lit::Num(*start));
                self.w("; ");
                self.expr(var, prec::CALL)?;
                let p = binary_prec(op).ok_or_else(|| format!("unknown JSXBIN operator {op}"))?;
                self.w(&format!(" {op} "));
                self.expr(bound, p + 1)?;
                self.w("; ");
                self.expr(var, prec::CALL)?;
                self.w(" += ");
                self.operand(None, Some(&Lit::Num(*step)), prec::ASSIGN)?;
                self.w(") ");
                self.block(body.body.as_deref())?;
            }
            Node::ForIn {
                body,
                var,
                object,
                each,
            } => {
                let target = match &**var {
                    Node::Assign { target, .. } => &**target,
                    other => other,
                };
                if *each {
                    // `for each (v in o)`: the values, through the keys.
                    self.temps += 1;
                    let (o, k) = (
                        format!("$jsxbinObject{}", self.temps),
                        format!("$jsxbinKey{}", self.temps),
                    );
                    self.w(&format!("for (var {k} in ({o} = ("));
                    self.expr(object, 0)?;
                    self.w("))) {");
                    self.expr(target, prec::CALL)?;
                    self.w(&format!(" = {o}[{k}];"));
                    match body.body.as_deref() {
                        Some(Node::Block(line, items)) if line.labels.is_empty() => {
                            self.statements(items)?
                        }
                        Some(other) => self.statement(other)?,
                        None => {}
                    }
                    self.w("}");
                    // Declared after the loop: `var` is hoisted, and a label
                    // must stay right before its loop.
                    self.w(&format!(" var {o};"));
                } else {
                    self.w("for (");
                    self.expr(target, prec::CALL)?;
                    self.w(" in ");
                    self.expr(object, 0)?;
                    self.w(") ");
                    self.block(body.body.as_deref())?;
                }
            }
            Node::Return(_, value) => {
                self.w("return");
                if let Some(v) = value {
                    self.w(" ");
                    self.expr(v, 0)?;
                }
                self.w(";");
            }
            Node::Throw(_, value) => {
                self.w("throw ");
                self.expr(value, 0)?;
                self.w(";");
            }
            Node::Jump { label, brk, .. } => {
                self.w(if *brk { "break" } else { "continue" });
                if !label.is_empty() {
                    self.w(" ");
                    self.w(&ident(label));
                }
                self.w(";");
            }
            Node::Debugger(_) => self.w("debugger;"),
            Node::With(body, object) => {
                self.w("with (");
                self.expr(object, 0)?;
                self.w(") ");
                self.block(body.body.as_deref())?;
            }
            Node::Switch {
                test,
                cases,
                bodies,
                ..
            } => {
                self.w("switch (");
                self.expr(test, 0)?;
                self.w(") {");
                for (i, case) in cases.iter().enumerate() {
                    match case {
                        // `default:` is a case without values (or with an empty one).
                        Some(Node::Args(values)) if values.iter().any(Option::is_some) => {
                            for value in values.iter().flatten() {
                                self.w("case ");
                                self.expr(value, 0)?;
                                self.w(": ");
                            }
                        }
                        Some(Node::Args(_)) | None => self.w("default: "),
                        Some(value) => {
                            self.w("case ");
                            self.expr(value, 0)?;
                            self.w(": ");
                        }
                    }
                    match bodies.get(i).and_then(Option::as_ref) {
                        Some(Node::Block(line, items)) if line.labels.is_empty() => {
                            self.statements(items)?
                        }
                        Some(other) => self.statement(other)?,
                        None => {}
                    }
                }
                self.w("}");
            }
            Node::Try {
                body,
                catches,
                finally,
            } => {
                self.w("try ");
                self.block(body.body.as_deref())?;
                if let Some(first) = catches.first() {
                    let name = ident(&first.name).into_owned();
                    self.w(&format!(" catch ({name}) {{"));
                    let mut open = 0;
                    for (i, c) in catches.iter().enumerate() {
                        if c.name != first.name {
                            self.w(&format!("var {} = {name}; ", ident(&c.name)));
                        }
                        if let Some(filter) = &c.filter {
                            self.w("if (");
                            self.expr(filter, 0)?;
                            self.w(") ");
                            self.block(c.body.as_ref())?;
                            self.w(" else {");
                            open += 1;
                        } else {
                            if let Some(b) = &c.body {
                                match b {
                                    Node::Block(line, items) if line.labels.is_empty() => {
                                        self.statements(items)?
                                    }
                                    other => self.statement(other)?,
                                }
                            }
                            break;
                        }
                        if i + 1 == catches.len() {
                            self.w(&format!("throw {name};"));
                        }
                    }
                    for _ in 0..open {
                        self.w("}");
                    }
                    self.w("}");
                }
                if let Some(f) = finally {
                    self.w(" finally ");
                    self.block(Some(f))?;
                }
            }
            other => {
                self.expression_statement(other)?;
            }
        }
        self.depth -= 1;
        Ok(())
    }
}

/// The assignments of `var a = 1, b` (a declaration or a comma list of them).
fn declarations(node: &Node) -> Option<Vec<&Node>> {
    let is_decl = |n: &Node| {
        matches!(
            n,
            Node::Assign {
                declare: true,
                compound: false,
                target,
                ..
            } if matches!(**target, Node::Name(_))
        )
    };
    match node {
        n if is_decl(n) => Some(vec![n]),
        Node::Args(items) if !items.is_empty() => items
            .iter()
            .map(|i| i.as_ref().filter(|n| is_decl(n)))
            .collect(),
        _ => None,
    }
}

/// Whether a `new` callee has a call in its member chain (`new (f().g)()`).
fn has_call(node: &Node) -> bool {
    match node {
        Node::Call { .. } => true,
        Node::Member(Some(object), _) | Node::Index(object, _) => has_call(object),
        _ => false,
    }
}

fn kind(node: &Node) -> &'static str {
    match node {
        Node::Debugger(_) => "debugger",
        Node::DoWhile(..) => "do",
        Node::Expr(..) => "expression",
        Node::ForIn { .. } | Node::ForRange { .. } | Node::For { .. } => "for",
        Node::If { .. } => "if",
        Node::Jump { .. } => "break",
        Node::Return(..) => "return",
        Node::Block(..) => "block",
        Node::Switch { .. } => "switch",
        Node::Throw(..) => "throw",
        Node::Try { .. } => "try",
        Node::While(..) => "while",
        Node::With(..) => "with",
        _ => "expression",
    }
}

#[cfg(test)]
mod tests;
