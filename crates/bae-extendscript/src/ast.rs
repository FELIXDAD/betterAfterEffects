//! The syntax tree both readers produce: the `.jsx` parser and the JSXBIN
//! reader. Everything after (scopes, compilation, execution) works on it
//! alone, so a script runs the same whichever form it came in.
//!
//! Strings are UTF-16 code units, as ExtendScript keeps them (unpaired
//! surrogates included). Statements carry their source line for error
//! messages; JSXBIN keeps the lines of the source it was compiled from.
//!
//! `Debug` exists only in tests: a decoded JSXBIN never reaches a log or a
//! message.

use std::sync::Arc;

/// A string of UTF-16 code units.
pub type JsStr = Arc<[u16]>;

/// An identifier.
pub type Name = Arc<str>;

/// A whole script: its statements and the preprocessor directives
/// (`#include`, `#targetengine` …) in source order.
#[derive(Clone, Default, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Script {
    pub body: Vec<Stmt>,
    pub directives: Vec<Directive>,
    /// The `.jsx` text (its functions' `toString`); none for JSXBIN.
    pub source: Option<Arc<str>>,
    /// The file it is in (`$.fileName`); none for eval code.
    pub file: Option<Arc<str>>,
    /// BAE's own host code: its lookups also reach the host library.
    pub host: bool,
    /// Nested deeply, or with a long chain of operators: compiling, copying
    /// and freeing it needs a large stack (`with_stack`).
    pub deep: bool,
}

impl Drop for Script {
    fn drop(&mut self) {
        if self.deep {
            let body = std::mem::take(&mut self.body);
            crate::with_stack(move || drop(body));
        }
    }
}

/// A preprocessor directive: `#name argument` or `//@name argument`.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Directive {
    pub name: String,
    /// The argument, without the quotes when it was quoted.
    pub argument: String,
    pub line: u32,
}

/// A function: a declaration, an expression or a script's body.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Function {
    pub name: Option<Name>,
    pub params: Vec<Name>,
    pub body: Vec<Stmt>,
    /// The line of the `function` keyword.
    pub line: u32,
    /// Where the function's text is in the script's `source` (bytes).
    pub text: Option<std::ops::Range<usize>>,
}

#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Stmt {
    pub line: u32,
    pub kind: StmtKind,
}

#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum StmtKind {
    Empty,
    Expr(Expr),
    /// `var` or `const` declarations.
    Var {
        constant: bool,
        decls: Vec<(Name, Option<Expr>)>,
    },
    Function(Arc<Function>),
    Block(Vec<Stmt>),
    If {
        test: Expr,
        then: Box<Stmt>,
        otherwise: Option<Box<Stmt>>,
    },
    For {
        init: Option<ForInit>,
        test: Option<Expr>,
        update: Option<Expr>,
        body: Box<Stmt>,
    },
    /// `for (target in object)`; `each`: `for each`, the values instead of
    /// the keys.
    ForIn {
        target: ForInTarget,
        object: Expr,
        each: bool,
        body: Box<Stmt>,
    },
    While {
        test: Expr,
        body: Box<Stmt>,
    },
    DoWhile {
        body: Box<Stmt>,
        test: Expr,
    },
    Switch {
        discriminant: Expr,
        cases: Vec<Case>,
    },
    Break(Option<Name>),
    Continue(Option<Name>),
    Return(Option<Expr>),
    Throw(Expr),
    Try {
        block: Vec<Stmt>,
        /// Several only with conditional catches (`catch (e if …)`).
        catches: Vec<Catch>,
        finally: Option<Vec<Stmt>>,
    },
    With {
        object: Expr,
        body: Box<Stmt>,
    },
    Labeled {
        label: Name,
        body: Box<Stmt>,
    },
    Debugger,
}

#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum ForInit {
    Var {
        constant: bool,
        decls: Vec<(Name, Option<Expr>)>,
    },
    Expr(Expr),
}

#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum ForInTarget {
    /// `for (var x in …)`, with the initializer ES3 allows.
    Var(Name, Option<Expr>),
    /// `for (x in …)`, `for (o.p in …)` …
    Expr(Expr),
}

#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Case {
    /// `None` for `default`.
    pub test: Option<Expr>,
    pub body: Vec<Stmt>,
    pub line: u32,
}

#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Catch {
    pub param: Name,
    /// `catch (e if condition)`.
    pub filter: Option<Expr>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Lit {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(JsStr),
}

#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Expr {
    Lit(Lit),
    Name(Name),
    This,
    /// Holes are `None` (`[1,,3]`).
    Array(Vec<Option<Expr>>),
    /// Keys are property names as strings (numbers in their canonical form).
    Object(Vec<(JsStr, Expr)>),
    /// A getter or setter as an object literal's property value (only in
    /// BAE's own host code: AE has no such syntax).
    Accessor {
        setter: bool,
        function: Arc<Function>,
    },
    RegExp {
        pattern: JsStr,
        flags: String,
    },
    Function(Arc<Function>),
    Member(Box<Expr>, Name),
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    New(Box<Expr>, Vec<Expr>),
    Unary(UnaryOp, Box<Expr>),
    /// `++` / `--` on a name, member or index.
    Update {
        increment: bool,
        prefix: bool,
        target: Box<Expr>,
    },
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Logical(LogicalOp, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `target = value`, or `target op= value` with `op`.
    Assign {
        op: Option<BinaryOp>,
        target: Box<Expr>,
        value: Box<Expr>,
    },
    /// The comma operator.
    Seq(Vec<Expr>),
    /// Syntax read but not run yet (E4X); running it throws, naming it.
    Unsupported(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum UnaryOp {
    Neg,
    Plus,
    Not,
    BitNot,
    Typeof,
    Void,
    Delete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Shl,
    Shr,
    UShr,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    Instanceof,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum LogicalOp {
    And,
    Or,
}

impl BinaryOp {
    /// The operator of `token` (`"+"`, `"instanceof"` …).
    pub fn from_token(token: &str) -> Option<Self> {
        use BinaryOp::*;
        Some(match token {
            "+" => Add,
            "-" => Sub,
            "*" => Mul,
            "/" => Div,
            "%" => Mod,
            "<<" => Shl,
            ">>" => Shr,
            ">>>" => UShr,
            "&" => BitAnd,
            "|" => BitOr,
            "^" => BitXor,
            "==" => Eq,
            "!=" => Ne,
            "===" => StrictEq,
            "!==" => StrictNe,
            "<" => Lt,
            "<=" => Le,
            ">" => Gt,
            ">=" => Ge,
            "in" => In,
            "instanceof" => Instanceof,
            _ => return None,
        })
    }
}

impl UnaryOp {
    /// The operator of `token` (`"!"`, `"typeof"` …).
    pub fn from_token(token: &str) -> Option<Self> {
        use UnaryOp::*;
        Some(match token {
            "-" => Neg,
            "+" => Plus,
            "!" => Not,
            "~" => BitNot,
            "typeof" => Typeof,
            "void" => Void,
            "delete" => Delete,
            _ => return None,
        })
    }
}

/// `s` as UTF-16.
pub fn js_str(s: &str) -> JsStr {
    s.encode_utf16().collect()
}
