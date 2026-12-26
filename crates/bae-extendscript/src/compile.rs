//! Syntax tree → register bytecode, kept in memory only.
//!
//! Scopes are resolved here: a function's variables live in registers, the
//! ones inner functions capture in a heap environment ([`Kind::Env`]); a
//! script's top-level variables are properties of the global object, as in
//! AE (scripts share them). Functions that use `with` or a direct `eval`
//! keep their variables in an activation object and look names up along
//! the scope chain; so do the functions inside them.
//!
//! `finally` blocks are compiled at each way out of their `try` (falling
//! through, `break`, `continue`, `return`, a throw).
//!
//! [`Kind::Env`]: crate::heap::Kind::Env

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::ast::*;
use crate::heap::{Atom, Atoms, Counted, JsString, Str};
use crate::parser::SyntaxError;

pub type Reg = u16;

/// `Op::Call`'s `this` for a plain call: undefined, without a register.
pub const NO_THIS: Reg = Reg::MAX;

/// Where a variable lives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Reg(Reg),
    /// Environment slot `index`, `depth` environments out.
    Env {
        depth: u16,
        index: u16,
    },
    Global(Atom),
    /// Looked up by name along the scope chain.
    Dynamic(Atom),
}

#[derive(Clone, Copy)]
pub enum Op {
    Undefined(Reg),
    Null(Reg),
    Bool(Reg, bool),
    Number(Reg, f64),
    String(Reg, u32),
    This(Reg),
    Move(Reg, Reg),
    GetEnv(Reg, u16, u16),
    SetEnv(u16, u16, Reg),
    GetGlobal(Reg, Atom),
    SetGlobal(Atom, Reg),
    /// Host code: a global, else the host library's, else a
    /// ReferenceError.
    GetGlobalHost(Reg, Atom),
    /// Host code: a property, else the host library's member of the value
    /// or its prototypes.
    GetPropHost(Reg, Reg, Atom),
    /// A called name: undefined when missing, so the call reports it.
    GetGlobalCallee(Reg, Atom),
    GetNameCallee(Reg, Atom),
    /// `name++` / `name--` on a global, as a statement; the register
    /// gets the number it had.
    IncGlobal(Atom, Reg),
    DecGlobal(Atom, Reg),
    /// `global = a op b` (a compound assignment statement); `a` gets the
    /// result too.
    SetGlobalBinary(BinaryOp, Atom, Reg, Reg),
    GetName(Reg, Atom),
    SetName(Atom, Reg),
    /// `typeof name`: undefined instead of a ReferenceError.
    TypeofName(Reg, Atom),
    /// The same in host code, which also sees the host library.
    TypeofHost(Reg, Atom),
    DeleteName(Reg, Atom),
    GetProp(Reg, Reg, Atom),
    SetProp(Reg, Atom, Reg),
    GetIndex(Reg, Reg, Reg),
    SetIndex(Reg, Reg, Reg),
    DeleteProp(Reg, Reg, Atom),
    DeleteIndex(Reg, Reg, Reg),
    NewObject(Reg),
    /// Defines an own property of an object literal.
    InitProp(Reg, Atom, Reg),
    /// A getter (`false`) or setter (`true`) of an object literal (host
    /// code).
    InitAccessor(Reg, Atom, Reg, bool),
    InitIndex(Reg, u32, Reg),
    /// An array literal of `count` registers from `start` (holes are
    /// [`Op::Hole`] registers).
    NewArray(Reg, Reg, u16),
    Hole(Reg),
    RegExp(Reg, u32),
    Closure(Reg, u32),
    Unary(UnaryOp, Reg, Reg),
    ToNumber(Reg, Reg),
    /// `r = ToNumber(r) ± 1` in place.
    Inc(Reg),
    Dec(Reg),
    Binary(BinaryOp, Reg, Reg, Reg),
    /// `dst = a op n`: an integer operand without a register (see
    /// [`immediate`]).
    BinaryImm(BinaryOp, Reg, Reg, i32),
    Jump(u32),
    JumpIfTrue(Reg, u32),
    JumpIfFalse(Reg, u32),
    /// Jumps when the comparison `a op b` is `when`.
    Branch {
        op: BinaryOp,
        a: Reg,
        b: Reg,
        when: bool,
        target: u32,
    },
    /// [`Op::Branch`] comparing with an integer.
    BranchImm {
        op: BinaryOp,
        a: Reg,
        n: i32,
        when: bool,
        target: u32,
    },
    /// `dst = func.call(this, args[0 .. argc])`.
    Call {
        dst: Reg,
        func: Reg,
        this: Reg,
        args: Reg,
        argc: u16,
    },
    /// A direct `eval(...)`: runs in the caller's scope.
    Eval {
        dst: Reg,
        args: Reg,
        argc: u16,
    },
    New {
        dst: Reg,
        func: Reg,
        args: Reg,
        argc: u16,
    },
    Return(Reg),
    Throw(Reg),
    /// Starts a for-in walk over the enumerable keys of an object.
    Keys(Reg, Reg),
    /// The next key of a walk into the first register, or jump when done.
    NextKey(Reg, Reg, u32),
    /// Saves / restores the scope chain (`with`, catch scopes, handlers).
    SaveScope(Reg),
    RestoreScope(Reg),
    /// Pushes a `with` object onto the scope chain.
    PushWith(Reg),
    /// Pushes a scope object holding one variable (a catch parameter in a
    /// function that looks names up).
    PushVar(Atom, Reg),
    /// Pushes an environment holding one variable (a catch parameter that
    /// functions inside capture).
    PushEnv(Atom, Reg),
    /// Throws "this syntax is not supported yet" with its name.
    Unsupported(u32),
}

/// An exception handler: a throw in `ranges` stores the exception in
/// `reg`, restores the scope saved in `scope` and jumps to `target`.
#[derive(Clone)]
pub struct Handler {
    pub ranges: Vec<(u32, u32)>,
    pub target: u32,
    pub reg: Reg,
    pub scope: Reg,
}

/// A compiled function (or script).
pub struct Code {
    pub name: Option<Atom>,
    pub ops: Vec<Op>,
    /// `(first op, line)`, in op order.
    pub lines: Vec<(u32, u32)>,
    pub strings: Vec<Str>,
    pub regexps: Vec<RegexpLiteral>,
    pub unsupported: Vec<&'static str>,
    pub functions: Vec<Rc<Code>>,
    pub handlers: Vec<Handler>,
    pub registers: u16,
    /// Number literals used as operands, preloaded into their registers.
    pub consts: Vec<(Reg, f64)>,
    /// Where each parameter goes on entry.
    pub params: Vec<Slot>,
    /// Captured variables: an environment of this size is made on entry.
    pub env_names: Rc<[Atom]>,
    /// Variables are properties of an activation object.
    pub dynamic: bool,
    /// Variables declared with `var` (activation or global properties).
    pub vars: Vec<Atom>,
    /// Function declarations made on entry, into their slots.
    pub declared: Vec<(u32, Slot)>,
    /// Where `arguments` goes, when the function uses it.
    pub arguments: Option<Slot>,
    /// A named function expression's own name.
    pub callee: Option<Slot>,
    pub param_count: u16,
    /// Per instruction: where a global it reads or writes was last found
    /// in the global object.
    pub cache: Box<[std::cell::Cell<u32>]>,
    /// Per property read: where the property was found ([`PropCache`]).
    pub props: Box<[std::cell::Cell<PropCache>]>,
    pub line: u32,
    pub is_script: bool,
    /// Eval code: its variables go to the caller's variable object.
    pub is_eval: bool,
    /// Names of the variables kept in registers (for error messages).
    pub locals: Vec<(Reg, Atom)>,
    /// The function's `.jsx` text: the script source and its range.
    pub text: Option<(Arc<str>, std::ops::Range<usize>)>,
    /// Host code ([`Script::host`]).
    pub host: bool,
    /// Entering it only fills registers: no activation, environment,
    /// `arguments` or nested declarations (the VM's fast call).
    pub plain: bool,
    /// Registers `0..local_regs` hold variables (which start undefined); the
    /// ones above, numbers and temporaries, are written before they are read.
    pub local_regs: u16,
    /// The memory it takes.
    pub(crate) counted: Option<Counted>,
}

/// Where a property read found its property: an inherited one in `holder`
/// at `slot`, through the receiver's prototype `proto`, while the shape
/// epoch was `epoch`; or (`proto` = [`PropCache::OWN`]) the receiver's own
/// at `slot`, as objects made alike keep theirs.
#[derive(Clone, Copy)]
pub struct PropCache {
    pub epoch: u32,
    pub proto: u32,
    pub holder: u32,
    pub slot: u32,
}

impl PropCache {
    pub const OWN: u32 = u32::MAX - 1;
    pub const EMPTY: Self = Self {
        epoch: 0,
        proto: u32::MAX,
        holder: 0,
        slot: 0,
    };
}

/// A regular expression literal, compiled the first time it runs.
pub struct RegexpLiteral {
    pub pattern: Str,
    pub flags: Str,
    pub compiled: std::cell::OnceCell<Rc<crate::regexp::Regex>>,
}

impl Op {
    /// The register the op writes, if any.
    pub fn dst(&self) -> Option<Reg> {
        match *self {
            Op::Undefined(r)
            | Op::Null(r)
            | Op::Bool(r, _)
            | Op::Number(r, _)
            | Op::String(r, _)
            | Op::This(r)
            | Op::Move(r, _)
            | Op::GetEnv(r, _, _)
            | Op::GetGlobal(r, _)
            | Op::GetName(r, _)
            | Op::GetGlobalCallee(r, _)
            | Op::GetNameCallee(r, _)
            | Op::GetGlobalHost(r, _)
            | Op::GetPropHost(r, _, _)
            | Op::TypeofName(r, _)
            | Op::TypeofHost(r, _)
            | Op::DeleteName(r, _)
            | Op::GetProp(r, _, _)
            | Op::GetIndex(r, _, _)
            | Op::DeleteProp(r, _, _)
            | Op::DeleteIndex(r, _, _)
            | Op::NewObject(r)
            | Op::NewArray(r, _, _)
            | Op::Hole(r)
            | Op::RegExp(r, _)
            | Op::Closure(r, _)
            | Op::Unary(_, r, _)
            | Op::ToNumber(r, _)
            | Op::Inc(r)
            | Op::Dec(r)
            | Op::Binary(_, r, _, _)
            | Op::BinaryImm(_, r, _, _)
            | Op::Keys(r, _)
            | Op::NextKey(r, _, _)
            | Op::SaveScope(r)
            | Op::IncGlobal(_, r)
            | Op::DecGlobal(_, r)
            | Op::SetGlobalBinary(_, _, r, _) => Some(r),
            Op::Call { dst, .. } | Op::Eval { dst, .. } | Op::New { dst, .. } => Some(dst),
            Op::SetEnv(..)
            | Op::SetGlobal(..)
            | Op::SetName(..)
            | Op::SetProp(..)
            | Op::SetIndex(..)
            | Op::InitProp(..)
            | Op::InitAccessor(..)
            | Op::InitIndex(..)
            | Op::Jump(_)
            | Op::JumpIfTrue(..)
            | Op::JumpIfFalse(..)
            | Op::Branch { .. }
            | Op::BranchImm { .. }
            | Op::Return(_)
            | Op::Throw(_)
            | Op::RestoreScope(_)
            | Op::PushWith(_)
            | Op::PushVar(..)
            | Op::PushEnv(..)
            | Op::Unsupported(_) => None,
        }
    }

    /// Where the op can jump to.
    pub fn target(&self) -> Option<u32> {
        match *self {
            Op::Jump(t)
            | Op::JumpIfTrue(_, t)
            | Op::JumpIfFalse(_, t)
            | Op::NextKey(_, _, t)
            | Op::Branch { target: t, .. }
            | Op::BranchImm { target: t, .. } => Some(t),
            _ => None,
        }
    }
}

impl Code {
    /// The source line of op `pc`.
    pub fn line_at(&self, pc: usize) -> u32 {
        let i = self.lines.partition_point(|(p, _)| *p as usize <= pc);
        if i == 0 {
            self.line
        } else {
            self.lines[i - 1].1
        }
    }
}

// ---------------------------------------------------------------- scope analysis

/// What one function declares and uses.
#[derive(Default)]
struct Info {
    params: Vec<Name>,
    vars: Vec<Name>,
    functions: Vec<(Name, Arc<Function>)>,
    /// Names referenced (read, written, called).
    used: HashSet<Name>,
    uses_arguments: bool,
    /// `with` or a direct `eval` in this function (not nested ones).
    dynamic: bool,
    /// Names nested functions reference that are not their own.
    free_in_nested: HashSet<Name>,
    /// A function nested in this one (at any depth) uses `with` or a
    /// direct `eval`, so it can look up any of these variables by name.
    nested_dynamic: bool,
    /// Number literals used as operands of binary operators.
    numbers: Vec<f64>,
}

/// `b` as the integer operand of `a op b` ([`Op::BinaryImm`],
/// [`Op::BranchImm`]): arithmetic and comparisons with a literal integer.
pub fn immediate(op: BinaryOp, b: &Expr) -> Option<i32> {
    use BinaryOp as B;
    let Expr::Lit(Lit::Number(n)) = b else {
        return None;
    };
    let fits =
        n.fract() == 0.0 && n.abs() <= f64::from(i32::MAX) && !(*n == 0.0 && n.is_sign_negative());
    let arithmetic = matches!(
        op,
        B::Add
            | B::Sub
            | B::Mul
            | B::Div
            | B::Mod
            | B::Lt
            | B::Le
            | B::Gt
            | B::Ge
            | B::Eq
            | B::Ne
            | B::StrictEq
            | B::StrictNe
    );
    (fits && arithmetic).then_some(*n as i32)
}

fn add_number(info: &mut Info, e: &Expr) {
    if let Expr::Lit(Lit::Number(n)) = e
        && !info.numbers.iter().any(|m| m.to_bits() == n.to_bits())
    {
        info.numbers.push(*n);
    }
}

fn add(list: &mut Vec<Name>, n: &Name) {
    if !list.contains(n) {
        list.push(n.clone());
    }
}

/// Collects declarations and uses of a function body (not inside nested
/// functions, whose free names are reported instead).
fn analyze(params: &[Name], body: &[Stmt]) -> Info {
    let mut info = Info {
        params: params.to_vec(),
        ..Default::default()
    };
    for s in body {
        stmt_info(s, &mut info);
    }
    info
}

fn stmt_info(s: &Stmt, info: &mut Info) {
    match &s.kind {
        StmtKind::Empty | StmtKind::Debugger | StmtKind::Break(_) | StmtKind::Continue(_) => {}
        StmtKind::Expr(e) | StmtKind::Throw(e) => expr_info(e, info),
        StmtKind::Var { decls, .. } => {
            for (n, init) in decls {
                add(&mut info.vars, n);
                info.used.insert(n.clone());
                if let Some(e) = init {
                    expr_info(e, info);
                }
            }
        }
        StmtKind::Function(f) => {
            let n = f.name.clone().expect("declared functions have names");
            info.functions.retain(|(m, _)| *m != n);
            info.functions.push((n, f.clone()));
            nested_info(f, info);
        }
        StmtKind::Block(b) => b.iter().for_each(|s| stmt_info(s, info)),
        StmtKind::If {
            test,
            then,
            otherwise,
        } => {
            expr_info(test, info);
            stmt_info(then, info);
            if let Some(o) = otherwise {
                stmt_info(o, info);
            }
        }
        StmtKind::For {
            init,
            test,
            update,
            body,
        } => {
            match init {
                Some(ForInit::Var { decls, .. }) => {
                    for (n, init) in decls {
                        add(&mut info.vars, n);
                        info.used.insert(n.clone());
                        if let Some(e) = init {
                            expr_info(e, info);
                        }
                    }
                }
                Some(ForInit::Expr(e)) => expr_info(e, info),
                None => {}
            }
            for e in [test, update].into_iter().flatten() {
                expr_info(e, info);
            }
            stmt_info(body, info);
        }
        StmtKind::ForIn {
            target,
            object,
            body,
            ..
        } => {
            match target {
                ForInTarget::Var(n, init) => {
                    add(&mut info.vars, n);
                    info.used.insert(n.clone());
                    if let Some(e) = init {
                        expr_info(e, info);
                    }
                }
                ForInTarget::Expr(e) => expr_info(e, info),
            }
            expr_info(object, info);
            stmt_info(body, info);
        }
        StmtKind::While { test, body } | StmtKind::DoWhile { body, test } => {
            expr_info(test, info);
            stmt_info(body, info);
        }
        StmtKind::Switch {
            discriminant,
            cases,
        } => {
            expr_info(discriminant, info);
            for c in cases {
                if let Some(t) = &c.test {
                    expr_info(t, info);
                }
                c.body.iter().for_each(|s| stmt_info(s, info));
            }
        }
        StmtKind::Return(e) => {
            if let Some(e) = e {
                expr_info(e, info);
            }
        }
        StmtKind::Try {
            block,
            catches,
            finally,
        } => {
            block.iter().for_each(|s| stmt_info(s, info));
            for c in catches {
                info.used.insert(c.param.clone());
                if let Some(f) = &c.filter {
                    expr_info(f, info);
                }
                c.body.iter().for_each(|s| stmt_info(s, info));
            }
            if let Some(f) = finally {
                f.iter().for_each(|s| stmt_info(s, info));
            }
        }
        StmtKind::With { object, body } => {
            info.dynamic = true;
            expr_info(object, info);
            stmt_info(body, info);
        }
        StmtKind::Labeled { body, .. } => stmt_info(body, info),
    }
}

fn nested_info(f: &Function, info: &mut Info) {
    // Free names of a nested function (and of the ones inside it).
    let inner = analyze(&f.params, &f.body);
    info.nested_dynamic |= inner.dynamic || inner.nested_dynamic;
    let own: HashSet<&Name> = inner
        .params
        .iter()
        .chain(&inner.vars)
        .chain(inner.functions.iter().map(|(n, _)| n))
        .chain(f.name.iter())
        .collect();
    for n in inner.used.iter().chain(&inner.free_in_nested) {
        if !own.contains(n) && &**n != "arguments" {
            info.free_in_nested.insert(n.clone());
        }
    }
}

fn expr_info(e: &Expr, info: &mut Info) {
    match e {
        Expr::Lit(_) | Expr::This | Expr::RegExp { .. } | Expr::Unsupported(_) => {}
        Expr::Name(n) => {
            if &**n == "arguments" {
                info.uses_arguments = true;
            }
            info.used.insert(n.clone());
        }
        Expr::Array(items) => items.iter().flatten().for_each(|e| expr_info(e, info)),
        Expr::Object(props) => props.iter().for_each(|(_, e)| expr_info(e, info)),
        Expr::Function(f) | Expr::Accessor { function: f, .. } => nested_info(f, info),
        Expr::Member(o, _) => expr_info(o, info),
        Expr::Index(o, i) => {
            expr_info(o, info);
            expr_info(i, info);
        }
        Expr::Call(callee, args) => {
            if matches!(&**callee, Expr::Name(n) if &**n == "eval") {
                info.dynamic = true;
            }
            expr_info(callee, info);
            args.iter().for_each(|e| expr_info(e, info));
        }
        Expr::New(callee, args) => {
            expr_info(callee, info);
            args.iter().for_each(|e| expr_info(e, info));
        }
        Expr::Unary(_, e) | Expr::Update { target: e, .. } => expr_info(e, info),
        Expr::Binary(op, a, b) => {
            add_number(info, a);
            if immediate(*op, b).is_none() {
                add_number(info, b);
            }
            expr_info(a, info);
            expr_info(b, info);
        }
        Expr::Logical(_, a, b) => {
            expr_info(a, info);
            expr_info(b, info);
        }
        Expr::Cond(a, b, c) => {
            expr_info(a, info);
            expr_info(b, info);
            expr_info(c, info);
        }
        Expr::Assign { op, target, value } => {
            if op.is_some() {
                add_number(info, value);
            }
            expr_info(target, info);
            expr_info(value, info);
        }
        Expr::Seq(items) => items.iter().for_each(|e| expr_info(e, info)),
    }
}

// ---------------------------------------------------------------- compiler

/// A function being compiled, as nested functions see it.
struct Scope {
    /// Name → slot (registers and environment slots of this function).
    names: HashMap<Name, Slot>,
    has_env: bool,
    /// Lookups by name from here on (this or an enclosing function is
    /// dynamic).
    dynamic: bool,
    is_script: bool,
}

/// How a `break` or `continue` gets out.
enum Exit {
    Loop {
        labels: Vec<Name>,
        breaks: Vec<usize>,
        continues: Vec<usize>,
    },
    /// A labeled statement that is not a loop (`break` only).
    Label { label: Name, breaks: Vec<usize> },
    Switch {
        labels: Vec<Name>,
        breaks: Vec<usize>,
    },
    /// Leaving runs this `finally` first (it sees the catch parameters
    /// that were in scope at its `try`: the first `n`).
    Finally(Arc<[Stmt]>, usize),
    /// Leaving a `with` or catch scope restores the scope chain.
    Scope(Reg),
    /// A handler region (its ranges pause while a `finally` runs inline).
    Handler(usize),
}

struct FnCompiler<'a> {
    atoms: &'a mut Atoms,
    code: Code,
    /// Enclosing functions, innermost last; this one is the last.
    scopes: &'a [Scope],
    names: HashMap<Name, Slot>,
    /// Block-scoped catch parameters, innermost last. A captured one is
    /// `Slot::Env` with its environment's nesting level as `depth`.
    catch_names: Vec<(Name, Slot)>,
    /// Variables functions inside can reach (see [`Info`]).
    free_in_nested: HashSet<Name>,
    nested_dynamic: bool,
    next_reg: Reg,
    exits: Vec<Exit>,
    /// Handlers being compiled: their open range starts.
    open: Vec<Option<u32>>,
    dynamic: bool,
    is_script: bool,
    has_env: bool,
    pending_labels: Vec<Name>,
    /// Script and eval code: where expression statements leave their
    /// value (the script's result), while it can still matter.
    completion: Option<Reg>,
    /// The `.jsx` source the functions inside are in.
    source: Option<Arc<str>>,
    /// Host code ([`Script::host`]).
    host: bool,
}

type R<T> = Result<T, SyntaxError>;

fn error<T>(line: u32, message: &str) -> R<T> {
    Err(SyntaxError {
        message: message.into(),
        line,
    })
}

/// Runs `compile` where there is room for a tree as deep as `script`.
fn with_room<T>(script: &Script, compile: impl FnOnce() -> T) -> T {
    match script.deep {
        true => crate::with_stack_here(compile),
        false => compile(),
    }
}

/// Compiles a whole script (its variables are global properties).
pub fn compile_script(script: &Script, atoms: &mut Atoms) -> R<Rc<Code>> {
    with_room(script, || {
        let f = Function {
            name: None,
            params: Vec::new(),
            body: script.body.clone(),
            line: script.body.first().map_or(1, |s| s.line),
            text: None,
        };
        compile_function(
            &f,
            atoms,
            &[],
            true,
            false,
            script.source.as_ref(),
            script.host,
        )
    })
}

/// Compiles a script's body as the body of a function (its variables are
/// the function's), to call with a chosen `this`.
pub fn compile_body(script: &Script, atoms: &mut Atoms) -> R<Rc<Code>> {
    with_room(script, || {
        let f = Function {
            name: None,
            params: Vec::new(),
            body: script.body.clone(),
            line: script.body.first().map_or(1, |s| s.line),
            text: None,
        };
        compile_function(
            &f,
            atoms,
            &[],
            false,
            false,
            script.source.as_ref(),
            script.host,
        )
    })
}

/// Compiles eval code running in a caller's scope (looked up by name).
pub fn compile_eval(script: &Script, atoms: &mut Atoms) -> R<Rc<Code>> {
    with_room(script, || {
        let f = Function {
            name: None,
            params: Vec::new(),
            body: script.body.clone(),
            line: script.body.first().map_or(1, |s| s.line),
            text: None,
        };
        compile_function(
            &f,
            atoms,
            &[],
            false,
            true,
            script.source.as_ref(),
            script.host,
        )
    })
}

fn compile_function(
    f: &Function,
    atoms: &mut Atoms,
    outer: &[Scope],
    is_script: bool,
    is_eval: bool,
    source: Option<&Arc<str>>,
    host: bool,
) -> R<Rc<Code>> {
    let info = analyze(&f.params, &f.body);
    let dynamic = info.dynamic || is_eval || outer.last().is_some_and(|s| s.dynamic);
    let mut c = FnCompiler {
        code: Code {
            name: f.name.as_ref().map(|n| atoms.intern_str(n)),
            ops: Vec::new(),
            lines: Vec::new(),
            strings: Vec::new(),
            regexps: Vec::new(),
            unsupported: Vec::new(),
            functions: Vec::new(),
            handlers: Vec::new(),
            registers: 0,
            consts: Vec::new(),
            params: Vec::new(),
            env_names: Rc::from(Vec::new()),
            dynamic: dynamic && !is_script && !is_eval,
            vars: Vec::new(),
            declared: Vec::new(),
            arguments: None,
            callee: None,
            param_count: f.params.len() as u16,
            cache: Box::new([]),
            props: Box::new([]),
            plain: false,
            local_regs: 0,
            line: f.line,
            is_script,
            is_eval,
            locals: Vec::new(),
            text: source.cloned().zip(f.text.clone()),
            host,
            counted: None,
        },
        source: source.cloned(),
        host,
        atoms,
        scopes: outer,
        names: HashMap::new(),
        catch_names: Vec::new(),
        free_in_nested: info.free_in_nested.clone(),
        nested_dynamic: info.nested_dynamic,
        next_reg: 0,
        exits: Vec::new(),
        open: Vec::new(),
        dynamic,
        is_script,
        has_env: false,
        pending_labels: Vec::new(),
        completion: None,
    };
    if is_script || dynamic {
        // Variables are properties: global ones for a script, of the
        // activation object otherwise.
        let mut declared: Vec<Name> = Vec::new();
        for n in info.params.iter().chain(&info.vars) {
            add(&mut declared, n);
        }
        for (n, _) in &info.functions {
            add(&mut declared, n);
        }
        c.code.vars = declared.iter().map(|n| c.atoms.intern_str(n)).collect();
        let slot = |c: &mut FnCompiler<'_>, n: &str| {
            let a = c.atoms.intern_str(n);
            if is_script {
                Slot::Global(a)
            } else {
                Slot::Dynamic(a)
            }
        };
        for p in &info.params {
            let s = slot(&mut c, p);
            c.code.params.push(s);
        }
        if info.uses_arguments && !is_script && !is_eval {
            c.code.arguments = Some(slot(&mut c, "arguments"));
        }
        for (n, func) in &info.functions {
            let index = c.function(func)?;
            let s = slot(&mut c, n);
            c.code.declared.push((index, s));
        }
    } else {
        // Captured: what nested functions use, all parameters when
        // `arguments` aliases them.
        let captured = |n: &Name| info.nested_dynamic || info.free_in_nested.contains(n);
        let mut env: Vec<Atom> = Vec::new();
        let mut place = |c: &mut FnCompiler<'_>, n: &Name, force_env: bool| -> Slot {
            if let Some(s) = c.names.get(n) {
                return *s;
            }
            let s = if captured(n) || force_env {
                env.push(c.atoms.intern_str(n));
                Slot::Env {
                    depth: 0,
                    index: env.len() as u16 - 1,
                }
            } else {
                let r = c.next_reg;
                c.next_reg += 1;
                let a = c.atoms.intern_str(n);
                c.code.locals.push((r, a));
                Slot::Reg(r)
            };
            c.names.insert(n.clone(), s);
            s
        };
        for p in &info.params {
            let s = place(&mut c, p, info.uses_arguments);
            c.code.params.push(s);
        }
        // A repeated parameter name: the last one wins (ES3).
        for (i, p) in info.params.iter().enumerate() {
            if info.params[i + 1..].contains(p) {
                c.code.params[i] = Slot::Reg(u16::MAX);
            }
        }
        if info.uses_arguments
            && !info
                .params
                .iter()
                .chain(&info.vars)
                .any(|n| &**n == "arguments")
        {
            let n: Name = "arguments".into();
            let s = place(&mut c, &n, false);
            c.code.arguments = Some(s);
        }
        for n in &info.vars {
            place(&mut c, n, false);
        }
        let mut declared = Vec::new();
        for (n, _) in &info.functions {
            declared.push(place(&mut c, n, false));
        }
        if let Some(n) = &f.name
            && !c.names.contains_key(n)
            && (info.used.contains(n) || info.free_in_nested.contains(n))
        {
            let s = place(&mut c, n, false);
            c.code.callee = Some(s);
        }
        c.has_env = !env.is_empty();
        c.code.env_names = Rc::from(env);
        for ((_, func), s) in info.functions.iter().zip(declared) {
            let index = c.function(func)?;
            c.code.declared.push((index, s));
        }
    }
    for n in &info.numbers {
        let r = c.next_reg;
        c.next_reg += 1;
        c.code.consts.push((r, *n));
    }
    let body = f.body.clone();
    // Script and eval code end with the value of their last top-level
    // expression statement (a script's result).
    let completion = (is_script || is_eval).then(|| {
        let r = c.temp();
        c.emit(Op::Undefined(r));
        r
    });
    for (i, s) in body.iter().enumerate() {
        // A later top-level expression statement replaces whatever this
        // one leaves.
        let replaced = body[i + 1..]
            .iter()
            .any(|t| matches!(t.kind, StmtKind::Expr(_)));
        c.completion = completion.filter(|_| !replaced);
        c.statement(s)?;
    }
    let r = match completion {
        Some(r) => r,
        None => {
            let r = c.temp();
            c.emit(Op::Undefined(r));
            r
        }
    };
    c.emit(Op::Return(r));
    c.code.registers = c.code.registers.max(c.next_reg).max(1);
    c.code.cache = (0..c.code.ops.len())
        .map(|_| std::cell::Cell::new(u32::MAX))
        .collect();
    c.code.props = (0..c.code.ops.len())
        .map(|_| std::cell::Cell::new(PropCache::EMPTY))
        .collect();
    c.code.local_regs = c.code.locals.iter().map(|(r, _)| r + 1).max().unwrap_or(0);
    let code = &c.code;
    c.code.plain = !code.dynamic
        && !code.is_script
        && !code.is_eval
        && code.env_names.is_empty()
        && code.arguments.is_none()
        && code.declared.is_empty()
        && code.params.iter().all(|s| matches!(s, Slot::Reg(_)))
        && code.callee.is_none_or(|s| matches!(s, Slot::Reg(_)));
    // (Its strings and functions are counted on their own.)
    let source = source.filter(|_| outer.is_empty()).map_or(0, |s| s.len());
    let step = size_of::<Op>() + size_of::<u32>() + size_of::<PropCache>();
    let lines = size_of_val(&c.code.lines[..]);
    let bytes = size_of::<Code>() + c.code.ops.len() * step + lines + source;
    c.code.counted = Some(Counted::new(bytes));
    Ok(Rc::new(c.code))
}

impl FnCompiler<'_> {
    fn emit(&mut self, op: Op) -> usize {
        self.code.ops.push(op);
        self.code.ops.len() - 1
    }

    fn pc(&self) -> u32 {
        self.code.ops.len() as u32
    }

    fn at_line(&mut self, line: u32) {
        if self.code.lines.last().is_none_or(|(_, l)| *l != line) {
            let pc = self.pc();
            if let Some(last) = self.code.lines.last_mut()
                && last.0 == pc
            {
                last.1 = line;
            } else {
                self.code.lines.push((pc, line));
            }
        }
    }

    fn temp(&mut self) -> Reg {
        let r = self.next_reg;
        self.next_reg += 1;
        self.code.registers = self.code.registers.max(self.next_reg);
        r
    }

    /// Temporaries allocated after `mark` are free again.
    fn release(&mut self, mark: Reg) {
        self.code.registers = self.code.registers.max(self.next_reg);
        self.next_reg = mark;
    }

    fn patch(&mut self, at: usize, target: u32) {
        match &mut self.code.ops[at] {
            Op::Jump(t)
            | Op::JumpIfTrue(_, t)
            | Op::JumpIfFalse(_, t)
            | Op::NextKey(_, _, t)
            | Op::Branch { target: t, .. }
            | Op::BranchImm { target: t, .. } => *t = target,
            _ => unreachable!("not a jump"),
        }
    }

    fn string(&mut self, s: &[u16]) -> u32 {
        self.code.strings.push(JsString::new(s.to_vec()));
        self.code.strings.len() as u32 - 1
    }

    fn atom(&mut self, s: &str) -> Atom {
        self.atoms.intern_str(s)
    }

    fn function(&mut self, f: &Arc<Function>) -> R<u32> {
        let mut scopes: Vec<Scope> = Vec::new();
        // The enclosing functions as the nested one sees them: this one
        // last.
        for s in self.scopes {
            scopes.push(Scope {
                names: s.names.clone(),
                has_env: s.has_env,
                dynamic: s.dynamic,
                is_script: s.is_script,
            });
        }
        scopes.push(Scope {
            names: self.names.clone(),
            has_env: self.has_env,
            dynamic: self.dynamic,
            is_script: self.is_script,
        });
        for (n, s) in &self.catch_names {
            if let Slot::Env { .. } = s {
                scopes.push(Scope {
                    names: HashMap::from([(n.clone(), Slot::Env { depth: 0, index: 0 })]),
                    has_env: true,
                    dynamic: false,
                    is_script: false,
                });
            }
        }
        let source = self.source.clone();
        let code = compile_function(
            f,
            self.atoms,
            &scopes,
            false,
            false,
            source.as_ref(),
            self.host,
        )?;
        self.code.functions.push(code);
        Ok(self.code.functions.len() as u32 - 1)
    }

    /// Where `n` is from here.
    fn resolve(&mut self, n: &Name) -> Slot {
        // Captured catch parameters' environments sit inside this
        // function's own.
        let blocks = self.block_envs();
        if let Some((_, s)) = self.catch_names.iter().rev().find(|(m, _)| m == n) {
            return match *s {
                Slot::Env {
                    depth: level,
                    index,
                } => Slot::Env {
                    depth: blocks - 1 - level,
                    index,
                },
                s => s,
            };
        }
        if self.dynamic {
            return Slot::Dynamic(self.atom(n));
        }
        if let Some(s) = self.names.get(n) {
            return match *s {
                Slot::Env { depth, index } => Slot::Env {
                    depth: depth + blocks,
                    index,
                },
                s => s,
            };
        }
        // Enclosing functions: environment slots, counting the
        // environments between.
        let mut depth = u16::from(self.has_env) + blocks;
        for scope in self.scopes.iter().rev() {
            if scope.is_script {
                break;
            }
            if let Some(Slot::Env { index, .. }) = scope.names.get(n) {
                return Slot::Env {
                    depth,
                    index: *index,
                };
            }
            depth += u16::from(scope.has_env);
        }
        Slot::Global(self.atom(n))
    }

    fn block_envs(&self) -> u16 {
        self.catch_names
            .iter()
            .filter(|(_, s)| matches!(s, Slot::Env { .. }))
            .count() as u16
    }

    fn load(&mut self, dst: Reg, slot: Slot) {
        match slot {
            Slot::Reg(r) => {
                if r != dst {
                    self.emit(Op::Move(dst, r));
                }
            }
            Slot::Env { depth, index } => {
                self.emit(Op::GetEnv(dst, depth, index));
            }
            Slot::Global(a) => {
                self.emit(if self.host {
                    Op::GetGlobalHost(dst, a)
                } else {
                    Op::GetGlobal(dst, a)
                });
            }
            Slot::Dynamic(a) => {
                self.emit(Op::GetName(dst, a));
            }
        }
    }

    /// `object.name` into `dst`.
    fn get_prop(&mut self, dst: Reg, object: Reg, a: Atom) {
        self.emit(if self.host {
            Op::GetPropHost(dst, object, a)
        } else {
            Op::GetProp(dst, object, a)
        });
    }

    fn store(&mut self, slot: Slot, src: Reg) {
        match slot {
            Slot::Reg(r) => {
                if r != src {
                    self.emit(Op::Move(r, src));
                }
            }
            Slot::Env { depth, index } => {
                self.emit(Op::SetEnv(depth, index, src));
            }
            Slot::Global(a) => {
                self.emit(Op::SetGlobal(a, src));
            }
            Slot::Dynamic(a) => {
                self.emit(Op::SetName(a, src));
            }
        }
    }

    // ------------------------------------------------------------ statements

    fn statement(&mut self, s: &Stmt) -> R<()> {
        self.at_line(s.line);
        let mark = self.next_reg;
        let labels = std::mem::take(&mut self.pending_labels);
        match &s.kind {
            StmtKind::Empty | StmtKind::Debugger | StmtKind::Function(_) => {}
            StmtKind::Expr(e) => self.effect(e, self.completion)?,
            StmtKind::Var { decls, .. } => self.declarations(decls)?,
            StmtKind::Block(body) => {
                if labels.is_empty() {
                    for s in body {
                        self.statement(s)?;
                    }
                } else {
                    self.labeled_block(labels, |c| {
                        for s in body {
                            c.statement(s)?;
                        }
                        Ok(())
                    })?;
                }
            }
            StmtKind::If {
                test,
                then,
                otherwise,
            } => {
                let skip = self.branch(test, false)?;
                self.statement(then)?;
                match otherwise {
                    Some(o) => {
                        let end = self.emit(Op::Jump(0));
                        self.patch_here(skip);
                        self.statement(o)?;
                        let at = self.pc();
                        self.patch(end, at);
                    }
                    None => self.patch_here(skip),
                }
            }
            // Loops test at the bottom: one jump per iteration.
            StmtKind::While { test, body } => {
                let enter = self.emit(Op::Jump(0));
                let top = self.pc();
                self.loop_body(labels, body)?;
                let cont = self.pc();
                self.patch(enter, cont);
                self.at_line(s.line);
                self.branch_to(test, true, top)?;
                let end = self.pc();
                self.end_loop(end, cont);
            }
            StmtKind::DoWhile { body, test } => {
                let top = self.pc();
                self.exits.push(Exit::Loop {
                    labels,
                    breaks: Vec::new(),
                    continues: Vec::new(),
                });
                self.statement(body)?;
                let cont = self.pc();
                self.at_line(s.line);
                self.branch_to(test, true, top)?;
                let end = self.pc();
                self.end_loop(end, cont);
            }
            StmtKind::For {
                init,
                test,
                update,
                body,
            } => {
                match init {
                    Some(ForInit::Var { decls, .. }) => self.declarations(decls)?,
                    Some(ForInit::Expr(e)) => {
                        let r = self.temp();
                        self.expr(e, r)?;
                        self.release(mark);
                    }
                    None => {}
                }
                let enter = test.is_some().then(|| self.emit(Op::Jump(0)));
                let top = self.pc();
                self.loop_body(labels, body)?;
                let cont = self.pc();
                self.at_line(s.line);
                if let Some(u) = update {
                    self.effect(u, None)?;
                }
                match (test, enter) {
                    (Some(t), Some(enter)) => {
                        let at = self.pc();
                        self.patch(enter, at);
                        self.branch_to(t, true, top)?;
                    }
                    _ => {
                        self.emit(Op::Jump(top));
                    }
                }
                let end = self.pc();
                self.end_loop(end, cont);
            }
            StmtKind::ForIn {
                target,
                object,
                each,
                body,
            } => {
                let obj = self.temp();
                if let ForInTarget::Var(n, Some(init)) = target {
                    let r = self.temp();
                    self.expr(init, r)?;
                    let slot = self.resolve(n);
                    self.store(slot, r);
                }
                self.expr(object, obj)?;
                let keys = self.temp();
                self.emit(Op::Keys(keys, obj));
                let key = self.temp();
                let top = self.pc();
                let next = self.emit(Op::NextKey(key, keys, 0));
                let value = if *each {
                    let v = self.temp();
                    self.emit(Op::GetIndex(v, obj, key));
                    v
                } else {
                    key
                };
                match target {
                    ForInTarget::Var(n, _) => {
                        let slot = self.resolve(n);
                        self.store(slot, value);
                    }
                    ForInTarget::Expr(e) => self.assign_to(e, value, s.line)?,
                }
                self.exits.push(Exit::Loop {
                    labels,
                    breaks: Vec::new(),
                    continues: Vec::new(),
                });
                self.statement(body)?;
                self.emit(Op::Jump(top));
                let end = self.pc();
                self.patch(next, end);
                self.end_loop(end, top);
            }
            StmtKind::Switch {
                discriminant,
                cases,
            } => self.switch(labels, discriminant, cases)?,
            StmtKind::Break(label) => self.jump_out(label.as_ref(), true, s.line)?,
            StmtKind::Continue(label) => self.jump_out(label.as_ref(), false, s.line)?,
            // `return c ? a : b` returns from each branch.
            StmtKind::Return(Some(Expr::Cond(test, a, b))) => {
                let otherwise = self.branch(test, false)?;
                self.return_value(Some(a))?;
                self.patch_here(otherwise);
                self.return_value(Some(b))?;
            }
            StmtKind::Return(value) => self.return_value(value.as_ref())?,
            StmtKind::Throw(value) => {
                let r = self.temp();
                self.expr(value, r)?;
                self.emit(Op::Throw(r));
            }
            StmtKind::Try {
                block,
                catches,
                finally,
            } => self.try_statement(block, catches, finally.as_deref(), s.line)?,
            StmtKind::With { object, body } => {
                let saved = self.temp();
                let o = self.temp();
                self.expr(object, o)?;
                self.emit(Op::SaveScope(saved));
                self.emit(Op::PushWith(o));
                self.exits.push(Exit::Scope(saved));
                self.statement(body)?;
                self.exits.pop();
                self.emit(Op::RestoreScope(saved));
            }
            StmtKind::Labeled { label, body } => {
                let mut labels = labels;
                labels.push(label.clone());
                let is_loop = matches!(
                    body.kind,
                    StmtKind::While { .. }
                        | StmtKind::DoWhile { .. }
                        | StmtKind::For { .. }
                        | StmtKind::ForIn { .. }
                        | StmtKind::Switch { .. }
                        | StmtKind::Labeled { .. }
                        | StmtKind::Block(_)
                );
                if is_loop {
                    self.pending_labels = labels;
                    self.statement(body)?;
                } else {
                    self.labeled_block(labels, |c| c.statement(body))?;
                }
            }
        }
        self.release(mark);
        Ok(())
    }

    fn labeled_block(&mut self, labels: Vec<Name>, body: impl FnOnce(&mut Self) -> R<()>) -> R<()> {
        for label in &labels {
            self.exits.push(Exit::Label {
                label: label.clone(),
                breaks: Vec::new(),
            });
        }
        body(self)?;
        let end = self.pc();
        for _ in &labels {
            if let Some(Exit::Label { breaks, .. }) = self.exits.pop() {
                for b in breaks {
                    self.patch(b, end);
                }
            }
        }
        Ok(())
    }

    fn loop_body(&mut self, labels: Vec<Name>, body: &Stmt) -> R<()> {
        self.exits.push(Exit::Loop {
            labels,
            breaks: Vec::new(),
            continues: Vec::new(),
        });
        self.statement(body)
    }

    /// Jumps taken when `test` is `when`, to be patched.
    fn branch(&mut self, test: &Expr, when: bool) -> R<Vec<usize>> {
        let mark = self.next_reg;
        let sites = match test {
            Expr::Binary(op, a, b)
                if matches!(
                    op,
                    BinaryOp::Lt
                        | BinaryOp::Le
                        | BinaryOp::Gt
                        | BinaryOp::Ge
                        | BinaryOp::Eq
                        | BinaryOp::Ne
                        | BinaryOp::StrictEq
                        | BinaryOp::StrictNe
                ) =>
            {
                if let Some(n) = immediate(*op, b) {
                    let ra = self.operand(a, None)?;
                    return Ok(vec![self.emit(Op::BranchImm {
                        op: *op,
                        a: ra,
                        n,
                        when,
                        target: 0,
                    })]);
                }
                let ra = self.operand(a, Some(b))?;
                let rb = self.operand(b, None)?;
                vec![self.emit(Op::Branch {
                    op: *op,
                    a: ra,
                    b: rb,
                    when,
                    target: 0,
                })]
            }
            Expr::Unary(UnaryOp::Not, e) => self.branch(e, !when)?,
            Expr::Logical(op, a, b) => {
                if (*op == LogicalOp::And) == when {
                    // `a && b` taken when true, `a || b` taken when false:
                    // `a` alone can only rule the jump out.
                    let skip = self.branch(a, !when)?;
                    let sites = self.branch(b, when)?;
                    self.patch_here(skip);
                    sites
                } else {
                    let mut sites = self.branch(a, when)?;
                    sites.extend(self.branch(b, when)?);
                    sites
                }
            }
            _ => {
                let r = self.operand(test, None)?;
                vec![self.emit(if when {
                    Op::JumpIfTrue(r, 0)
                } else {
                    Op::JumpIfFalse(r, 0)
                })]
            }
        };
        self.release(mark);
        Ok(sites)
    }

    fn branch_to(&mut self, test: &Expr, when: bool, target: u32) -> R<()> {
        for site in self.branch(test, when)? {
            self.patch(site, target);
        }
        Ok(())
    }

    fn patch_here(&mut self, sites: Vec<usize>) {
        let at = self.pc();
        for site in sites {
            self.patch(site, at);
        }
    }

    /// Pops the innermost loop, patching its jumps.
    fn end_loop(&mut self, end: u32, cont: u32) {
        if let Some(Exit::Loop {
            breaks, continues, ..
        }) = self.exits.pop()
        {
            for b in breaks {
                self.patch(b, end);
            }
            for c in continues {
                self.patch(c, cont);
            }
        }
    }

    fn declarations(&mut self, decls: &[(Name, Option<Expr>)]) -> R<()> {
        for (n, init) in decls {
            if let Some(e) = init {
                let mark = self.next_reg;
                let slot = self.resolve(n);
                match slot {
                    Slot::Reg(r) => self.expr(e, r)?,
                    _ => {
                        let r = self.temp();
                        self.expr(e, r)?;
                        self.store(slot, r);
                    }
                }
                self.release(mark);
            }
        }
        Ok(())
    }

    /// `break` / `continue`: runs the `finally` blocks and scope restores
    /// on the way, then jumps.
    fn jump_out(&mut self, label: Option<&Name>, brk: bool, line: u32) -> R<()> {
        let target = self.exits.iter().rposition(|e| match (e, label) {
            (Exit::Loop { .. }, None) => true,
            (Exit::Switch { .. }, None) => brk,
            (Exit::Loop { labels, .. }, Some(l)) => labels.contains(l),
            (Exit::Switch { labels, .. }, Some(l)) => brk && labels.contains(l),
            (Exit::Label { label: m, .. }, Some(l)) => brk && m == l,
            _ => false,
        });
        let Some(target) = target else {
            return error(
                line,
                match (label, brk) {
                    (Some(_), _) => "Label not found",
                    (None, true) => "break outside of a loop",
                    (None, false) => "continue outside of a loop",
                },
            );
        };
        self.run_finallies(target + 1)?;
        let j = self.emit(Op::Jump(0));
        match &mut self.exits[target] {
            Exit::Loop {
                breaks, continues, ..
            } => {
                if brk {
                    breaks.push(j)
                } else {
                    continues.push(j)
                }
            }
            Exit::Switch { breaks, .. } | Exit::Label { breaks, .. } => breaks.push(j),
            _ => unreachable!(),
        }
        Ok(())
    }

    /// Compiles the `finally` blocks and scope restores of `exits[from..]`,
    /// innermost first, outside the handler regions they are in.
    /// `return value`. A script's `return` ends it (AE scripts and JSXBIN
    /// wrappers use it).
    fn return_value(&mut self, value: Option<&Expr>) -> R<()> {
        let mark = self.next_reg;
        let r = match value {
            // Without finally code to run first, a local returns from its own
            // register.
            Some(v) if self.exits.is_empty() => self.operand(v, None)?,
            Some(v) => {
                let r = self.temp();
                self.expr(v, r)?;
                r
            }
            None => {
                let r = self.temp();
                self.emit(Op::Undefined(r));
                r
            }
        };
        self.run_finallies(0)?;
        self.emit(Op::Return(r));
        self.release(mark);
        Ok(())
    }

    fn run_finallies(&mut self, from: usize) -> R<()> {
        let mut i = self.exits.len();
        while i > from {
            i -= 1;
            match &self.exits[i] {
                Exit::Finally(body, names) => {
                    let (body, names) = (body.clone(), *names);
                    // The finally code is not protected by the handlers of
                    // the try it belongs to and the ones inside it.
                    let paused = self.pause_handlers(i);
                    let prefix: Vec<Exit> = self.exits[..i].iter().map(clone_exit).collect();
                    let saved = std::mem::replace(&mut self.exits, prefix);
                    let inner_names = self.catch_names.split_off(names);
                    self.finally_body(&body)?;
                    self.catch_names.extend(inner_names);
                    let inner = std::mem::replace(&mut self.exits, saved);
                    self.merge_exits(i, inner);
                    self.resume_handlers(paused);
                }
                Exit::Scope(r) => {
                    let r = *r;
                    self.emit(Op::RestoreScope(r));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Jumps a `finally` copy recorded for exits outside it.
    fn merge_exits(&mut self, upto: usize, inner: Vec<Exit>) {
        for (outer, inner) in self.exits[..upto].iter_mut().zip(inner) {
            match (outer, inner) {
                (
                    Exit::Loop {
                        breaks, continues, ..
                    },
                    Exit::Loop {
                        breaks: b,
                        continues: c,
                        ..
                    },
                ) => {
                    breaks.extend(b);
                    continues.extend(c);
                }
                (Exit::Switch { breaks, .. }, Exit::Switch { breaks: b, .. })
                | (Exit::Label { breaks, .. }, Exit::Label { breaks: b, .. }) => breaks.extend(b),
                _ => {}
            }
        }
    }

    /// Closes the ranges of handlers opened at or inside `exits[from..]`.
    fn pause_handlers(&mut self, from: usize) -> Vec<usize> {
        let pc = self.pc();
        let mut paused = Vec::new();
        for e in &self.exits[from..] {
            if let Exit::Handler(h) = e
                && let Some(start) = self.open[*h].take()
            {
                if start < pc {
                    self.code.handlers[*h].ranges.push((start, pc));
                }
                paused.push(*h);
            }
        }
        paused
    }

    fn resume_handlers(&mut self, paused: Vec<usize>) {
        let pc = self.pc();
        for h in paused {
            self.open[h] = Some(pc);
        }
    }

    fn open_handler(&mut self, reg: Reg, scope: Reg) -> usize {
        self.code.handlers.push(Handler {
            ranges: Vec::new(),
            target: 0,
            reg,
            scope,
        });
        self.open.push(Some(self.pc()));
        let h = self.code.handlers.len() - 1;
        self.exits.push(Exit::Handler(h));
        h
    }

    fn close_handler(&mut self, h: usize) {
        let pc = self.pc();
        if let Some(start) = self.open[h].take()
            && start < pc
        {
            self.code.handlers[h].ranges.push((start, pc));
        }
        let popped = self.exits.pop();
        debug_assert!(matches!(popped, Some(Exit::Handler(x)) if x == h));
    }

    fn try_statement(
        &mut self,
        block: &[Stmt],
        catches: &[Catch],
        finally: Option<&[Stmt]>,
        line: u32,
    ) -> R<()> {
        let scope = self.temp();
        self.emit(Op::SaveScope(scope));
        let exception = self.temp();
        // try { try { B } catch { C } } finally { F }
        let finally_handler = finally.map(|f| {
            self.exits
                .push(Exit::Finally(f.to_vec().into(), self.catch_names.len()));
            self.open_handler(exception, scope)
        });
        let catch_handler = (!catches.is_empty()).then(|| self.open_handler(exception, scope));
        for s in block {
            self.statement(s)?;
        }
        let mut ends = Vec::new();
        if let Some(h) = catch_handler {
            self.close_handler(h);
            ends.push(self.emit(Op::Jump(0)));
            let target = self.pc();
            self.code.handlers[h].target = target;
            self.catches(catches, exception, line)?;
            let at = self.pc();
            for j in ends.drain(..) {
                self.patch(j, at);
            }
        }
        if let (Some(h), Some(body)) = (finally_handler, finally) {
            self.close_handler(h);
            self.exits.pop(); // the Finally
            self.finally_body(body)?;
            let over = self.emit(Op::Jump(0));
            let target = self.pc();
            self.code.handlers[h].target = target;
            self.finally_body(body)?;
            self.emit(Op::Throw(exception));
            let at = self.pc();
            self.patch(over, at);
        }
        Ok(())
    }

    /// A `finally` block leaves the try's result as it was.
    fn finally_body(&mut self, body: &[Stmt]) -> R<()> {
        let completion = self.completion.take();
        for s in body {
            self.statement(s)?;
        }
        self.completion = completion;
        Ok(())
    }

    /// Catch clauses in order; a filter that is false tries the next one;
    /// none matching rethrows.
    fn catches(&mut self, catches: &[Catch], exception: Reg, line: u32) -> R<()> {
        let mut ends = Vec::new();
        for c in catches {
            let mark = self.next_reg;
            let captured =
                !self.dynamic && (self.nested_dynamic || self.free_in_nested.contains(&c.param));
            let (pushed, saved) = if self.dynamic || captured {
                let saved = self.temp();
                self.emit(Op::SaveScope(saved));
                let a = self.atom(&c.param);
                if captured {
                    self.emit(Op::PushEnv(a, exception));
                    let level = self.block_envs();
                    self.catch_names.push((
                        c.param.clone(),
                        Slot::Env {
                            depth: level,
                            index: 0,
                        },
                    ));
                } else {
                    self.emit(Op::PushVar(a, exception));
                }
                self.exits.push(Exit::Scope(saved));
                (true, saved)
            } else {
                let r = self.temp();
                self.emit(Op::Move(r, exception));
                self.catch_names.push((c.param.clone(), Slot::Reg(r)));
                (false, 0)
            };
            let next = match &c.filter {
                Some(f) => {
                    let t = self.temp();
                    self.expr(f, t)?;
                    Some(self.emit(Op::JumpIfFalse(t, 0)))
                }
                None => None,
            };
            for s in &c.body {
                self.statement(s)?;
            }
            if pushed {
                self.exits.pop();
                self.emit(Op::RestoreScope(saved));
            }
            if !self.dynamic {
                self.catch_names.pop();
            }
            ends.push(self.emit(Op::Jump(0)));
            if let Some(n) = next {
                let at = self.pc();
                self.patch(n, at);
                if pushed {
                    self.emit(Op::RestoreScope(saved));
                }
            }
            self.release(mark);
            if c.filter.is_none() {
                break;
            }
        }
        if catches.last().is_some_and(|c| c.filter.is_some()) {
            self.at_line(line);
            self.emit(Op::Throw(exception));
        }
        let at = self.pc();
        for j in ends {
            self.patch(j, at);
        }
        Ok(())
    }

    fn switch(&mut self, labels: Vec<Name>, discriminant: &Expr, cases: &[Case]) -> R<()> {
        let d = self.temp();
        self.expr(discriminant, d)?;
        let mut jumps = Vec::new();
        for c in cases {
            if let Some(t) = &c.test {
                let mark = self.next_reg;
                let v = self.temp();
                self.expr(t, v)?;
                self.emit(Op::Binary(BinaryOp::StrictEq, v, d, v));
                jumps.push(Some(self.emit(Op::JumpIfTrue(v, 0))));
                self.release(mark);
            } else {
                jumps.push(None);
            }
        }
        let to_default = self.emit(Op::Jump(0));
        self.exits.push(Exit::Switch {
            labels,
            breaks: Vec::new(),
        });
        let mut default_at = None;
        for (c, j) in cases.iter().zip(jumps) {
            let at = self.pc();
            match j {
                Some(j) => self.patch(j, at),
                None => default_at = Some(at),
            }
            for s in &c.body {
                self.statement(s)?;
            }
        }
        let end = self.pc();
        self.patch(to_default, default_at.unwrap_or(end));
        if let Some(Exit::Switch { breaks, .. }) = self.exits.pop() {
            for b in breaks {
                self.patch(b, end);
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ expressions

    /// The local register `e` reads, when it is a variable in one.
    fn global(&mut self, e: &Expr) -> Option<Atom> {
        match e {
            Expr::Name(n) => match self.resolve(n) {
                Slot::Global(a) => Some(a),
                _ => None,
            },
            _ => None,
        }
    }

    fn local(&mut self, e: &Expr) -> Option<Reg> {
        match e {
            Expr::Name(n) => match self.resolve(n) {
                Slot::Reg(r) => Some(r),
                _ => None,
            },
            _ => None,
        }
    }

    /// `e`'s value in a register: a local's own, else a new temporary.
    /// `later`: what is evaluated after it, which must not change it.
    fn operand(&mut self, e: &Expr, later: Option<&Expr>) -> R<Reg> {
        if let Expr::Lit(Lit::Number(n)) = e
            && let Some((r, _)) = self
                .code
                .consts
                .iter()
                .find(|(_, m)| m.to_bits() == n.to_bits())
        {
            return Ok(*r);
        }
        if let Some(r) = self.local(e)
            && later.is_none_or(is_pure)
        {
            return Ok(r);
        }
        let r = self.temp();
        self.expr(e, r)?;
        Ok(r)
    }

    /// Runs an expression statement; `result`: where its value goes (a
    /// script's result), when it can still matter.
    fn effect(&mut self, e: &Expr, result: Option<Reg>) -> R<()> {
        let mark = self.next_reg;
        match e {
            Expr::Update {
                increment,
                prefix,
                target,
            } if self.local(target).is_some() => {
                let r = self.local(target).unwrap();
                if let (Some(c), false) = (result, prefix) {
                    self.emit(Op::ToNumber(c, r));
                }
                self.emit(if *increment { Op::Inc(r) } else { Op::Dec(r) });
                if let (Some(c), true) = (result, prefix) {
                    self.emit(Op::Move(c, r));
                }
            }
            Expr::Assign {
                op: Some(op),
                target,
                value,
            } if self.local(target).is_some() => {
                let r = self.local(target).unwrap();
                let v = self.operand(value, None)?;
                self.emit(Op::Binary(*op, r, r, v));
                if let Some(c) = result {
                    self.emit(Op::Move(c, r));
                }
            }
            Expr::Assign {
                op: None,
                target,
                value,
            } if self.local(target).is_some() => {
                let r = self.local(target).unwrap();
                self.expr(value, r)?;
                if let Some(c) = result {
                    self.emit(Op::Move(c, r));
                }
            }
            Expr::Update {
                increment,
                prefix,
                target,
            } if self.global(target).is_some() => {
                let a = self.global(target).unwrap();
                let old = match result {
                    Some(c) => c,
                    None => self.temp(),
                };
                self.emit(if *increment {
                    Op::IncGlobal(a, old)
                } else {
                    Op::DecGlobal(a, old)
                });
                if *prefix && result.is_some() {
                    self.emit(if *increment {
                        Op::Inc(old)
                    } else {
                        Op::Dec(old)
                    });
                }
            }
            Expr::Assign {
                op: Some(op),
                target,
                value,
            } if self.global(target).is_some() => {
                let a = self.global(target).unwrap();
                let old = match result {
                    Some(c) => c,
                    None => self.temp(),
                };
                self.emit(Op::GetGlobal(old, a));
                let v = self.operand(value, None)?;
                self.emit(Op::SetGlobalBinary(*op, a, old, v));
            }
            Expr::Update {
                increment,
                prefix,
                target,
            } => {
                let place = self.place(target)?;
                let v = self.temp();
                self.read_place(&place, v);
                if let (Some(c), false) = (result, prefix) {
                    self.emit(Op::ToNumber(c, v));
                }
                self.emit(if *increment { Op::Inc(v) } else { Op::Dec(v) });
                self.write_place(&place, v);
                if let (Some(c), true) = (result, prefix) {
                    self.emit(Op::Move(c, v));
                }
            }
            Expr::Assign {
                op: Some(op),
                target,
                value,
            } => {
                let place = self.place(target)?;
                let old = self.temp();
                self.read_place(&place, old);
                let v = self.operand(value, None)?;
                self.emit(Op::Binary(*op, old, old, v));
                self.write_place(&place, old);
                if let Some(c) = result {
                    self.emit(Op::Move(c, old));
                }
            }
            other => {
                let r = match result {
                    Some(c) => c,
                    None => self.temp(),
                };
                self.expr(other, r)?;
            }
        }
        self.release(mark);
        Ok(())
    }

    /// Evaluates `e` into `dst`.
    fn expr(&mut self, e: &Expr, dst: Reg) -> R<()> {
        let mark = self.next_reg.max(dst + 1);
        self.next_reg = mark;
        self.expr_inner(e, dst)?;
        self.release(mark);
        Ok(())
    }

    fn expr_inner(&mut self, e: &Expr, dst: Reg) -> R<()> {
        match e {
            Expr::Lit(l) => self.literal(l, dst),
            Expr::Name(n) => {
                let slot = self.resolve(n);
                self.load(dst, slot);
            }
            Expr::This => {
                self.emit(Op::This(dst));
            }
            Expr::Array(items) => {
                let start = self.next_reg;
                for _ in items {
                    self.temp();
                }
                for (i, item) in items.iter().enumerate() {
                    let r = start + i as u16;
                    match item {
                        Some(e) => self.expr(e, r)?,
                        None => {
                            self.emit(Op::Hole(r));
                        }
                    }
                }
                self.emit(Op::NewArray(dst, start, items.len() as u16));
            }
            Expr::Object(props) => {
                let o = self.temp();
                self.emit(Op::NewObject(o));
                let v = self.temp();
                for (key, value) in props {
                    if let Expr::Accessor { setter, function } = value {
                        let i = self.function(function)?;
                        self.emit(Op::Closure(v, i));
                        let a = self.atoms.intern(key);
                        self.emit(Op::InitAccessor(o, a, v, *setter));
                        continue;
                    }
                    self.expr(value, v)?;
                    match crate::heap::array_index(key) {
                        Some(i) => self.emit(Op::InitIndex(o, i, v)),
                        None => {
                            let a = self.atoms.intern(key);
                            self.emit(Op::InitProp(o, a, v))
                        }
                    };
                }
                self.emit(Op::Move(dst, o));
            }
            Expr::Accessor { .. } => unreachable!("the parser keeps accessors in object literals"),
            Expr::RegExp { pattern, flags } => {
                self.code.regexps.push(RegexpLiteral {
                    pattern: JsString::new(pattern.to_vec()),
                    flags: JsString::of(flags),
                    compiled: std::cell::OnceCell::new(),
                });
                let i = self.code.regexps.len() as u32 - 1;
                self.emit(Op::RegExp(dst, i));
            }
            Expr::Function(f) => {
                let i = self.function(f)?;
                self.emit(Op::Closure(dst, i));
            }
            Expr::Member(o, name) => {
                let r = self.temp();
                self.expr(o, r)?;
                let a = self.atom(name);
                self.get_prop(dst, r, a);
            }
            Expr::Index(o, i) => {
                let r = self.temp();
                self.expr(o, r)?;
                let k = self.temp();
                self.expr(i, k)?;
                self.emit(Op::GetIndex(dst, r, k));
            }
            Expr::Call(callee, args) => self.call(callee, args, dst)?,
            Expr::New(callee, args) => {
                let f = self.temp();
                self.expr(callee, f)?;
                let start = self.args(args)?;
                self.emit(Op::New {
                    dst,
                    func: f,
                    args: start,
                    argc: args.len() as u16,
                });
            }
            Expr::Unary(op, operand) => self.unary(*op, operand, dst)?,
            Expr::Update {
                increment,
                prefix,
                target,
            } => {
                let old = self.temp();
                let place = self.place(target)?;
                self.read_place(&place, old);
                self.emit(Op::ToNumber(old, old));
                let one = self.temp();
                self.emit(Op::Number(one, 1.0));
                let new = self.temp();
                let op = if *increment {
                    BinaryOp::Add
                } else {
                    BinaryOp::Sub
                };
                self.emit(Op::Binary(op, new, old, one));
                self.write_place(&place, new);
                self.emit(Op::Move(dst, if *prefix { new } else { old }));
            }
            Expr::Binary(op, a, b) => {
                if let Some(n) = immediate(*op, b) {
                    let ra = self.operand(a, None)?;
                    self.emit(Op::BinaryImm(*op, dst, ra, n));
                } else {
                    let ra = self.operand(a, Some(b))?;
                    let rb = self.operand(b, None)?;
                    self.emit(Op::Binary(*op, dst, ra, rb));
                }
            }
            Expr::Logical(op, a, b) => {
                let t = self.temp();
                self.expr(a, t)?;
                self.emit(Op::Move(dst, t));
                let skip = match op {
                    LogicalOp::And => self.emit(Op::JumpIfFalse(t, 0)),
                    LogicalOp::Or => self.emit(Op::JumpIfTrue(t, 0)),
                };
                self.expr(b, dst)?;
                let at = self.pc();
                self.patch(skip, at);
            }
            Expr::Cond(test, yes, no) => {
                let skip = self.branch(test, false)?;
                self.expr(yes, dst)?;
                let end = self.emit(Op::Jump(0));
                self.patch_here(skip);
                self.expr(no, dst)?;
                let at = self.pc();
                self.patch(end, at);
            }
            Expr::Assign { op, target, value } => match op {
                None => {
                    if let Expr::Name(n) = &**target {
                        let slot = self.resolve(n);
                        let v = self.temp();
                        self.expr(value, v)?;
                        self.store(slot, v);
                        self.emit(Op::Move(dst, v));
                    } else {
                        let place = self.place(target)?;
                        let v = self.temp();
                        self.expr(value, v)?;
                        self.write_place(&place, v);
                        self.emit(Op::Move(dst, v));
                    }
                }
                Some(op) => {
                    let place = self.place(target)?;
                    let old = self.temp();
                    self.read_place(&place, old);
                    let v = self.temp();
                    self.expr(value, v)?;
                    self.emit(Op::Binary(*op, v, old, v));
                    self.write_place(&place, v);
                    self.emit(Op::Move(dst, v));
                }
            },
            Expr::Seq(items) => {
                for (i, e) in items.iter().enumerate() {
                    if i + 1 == items.len() {
                        self.expr(e, dst)?;
                    } else {
                        let t = self.temp();
                        self.expr(e, t)?;
                    }
                }
            }
            Expr::Unsupported(what) => {
                self.code.unsupported.push(what);
                let i = self.code.unsupported.len() as u32 - 1;
                self.emit(Op::Unsupported(i));
            }
        }
        Ok(())
    }

    fn literal(&mut self, l: &Lit, dst: Reg) {
        match l {
            Lit::Undefined => self.emit(Op::Undefined(dst)),
            Lit::Null => self.emit(Op::Null(dst)),
            Lit::Bool(b) => self.emit(Op::Bool(dst, *b)),
            Lit::Number(n) => self.emit(Op::Number(dst, *n)),
            Lit::String(s) => {
                let i = self.string(s);
                self.emit(Op::String(dst, i))
            }
        };
    }

    /// Arguments into consecutive registers; the first one.
    fn args(&mut self, args: &[Expr]) -> R<Reg> {
        let start = self.next_reg;
        for _ in args {
            self.temp();
        }
        for (i, a) in args.iter().enumerate() {
            self.expr(a, start + i as u16)?;
        }
        Ok(start)
    }

    fn call(&mut self, callee: &Expr, args: &[Expr], dst: Reg) -> R<()> {
        let (f, this) = match callee {
            Expr::Name(n) if &**n == "eval" => {
                let start = self.args(args)?;
                self.emit(Op::Eval {
                    dst,
                    args: start,
                    argc: args.len() as u16,
                });
                return Ok(());
            }
            Expr::Member(o, name) => {
                let (f, this) = (self.temp(), self.temp());
                self.expr(o, this)?;
                let a = self.atom(name);
                self.get_prop(f, this, a);
                (f, this)
            }
            Expr::Index(o, i) => {
                let (f, this) = (self.temp(), self.temp());
                self.expr(o, this)?;
                let k = self.temp();
                self.expr(i, k)?;
                self.emit(Op::GetIndex(f, this, k));
                (f, this)
            }
            Expr::Name(n) => match self.resolve(n) {
                // A function in a register is called from there when the
                // arguments cannot assign it (registers are not captured).
                Slot::Reg(r) if args.iter().all(is_pure) => (r, NO_THIS),
                slot => {
                    let f = self.temp();
                    match slot {
                        Slot::Global(a) if self.host => {
                            self.emit(Op::GetGlobalHost(f, a));
                        }
                        Slot::Global(a) => {
                            self.emit(Op::GetGlobalCallee(f, a));
                        }
                        Slot::Dynamic(a) => {
                            self.emit(Op::GetNameCallee(f, a));
                        }
                        slot => self.load(f, slot),
                    }
                    (f, NO_THIS)
                }
            },
            other => {
                let f = self.temp();
                self.expr(other, f)?;
                (f, NO_THIS)
            }
        };
        let start = self.args(args)?;
        self.emit(Op::Call {
            dst,
            func: f,
            this,
            args: start,
            argc: args.len() as u16,
        });
        Ok(())
    }

    fn unary(&mut self, op: UnaryOp, operand: &Expr, dst: Reg) -> R<()> {
        match (op, operand) {
            (UnaryOp::Typeof, Expr::Name(n)) => {
                let slot = self.resolve(n);
                match slot {
                    Slot::Global(a) | Slot::Dynamic(a) => {
                        self.emit(if self.host {
                            Op::TypeofHost(dst, a)
                        } else {
                            Op::TypeofName(dst, a)
                        });
                    }
                    _ => {
                        self.load(dst, slot);
                        self.emit(Op::Unary(UnaryOp::Typeof, dst, dst));
                    }
                }
            }
            (UnaryOp::Delete, Expr::Name(n)) => {
                let slot = self.resolve(n);
                match slot {
                    Slot::Global(a) | Slot::Dynamic(a) => {
                        self.emit(Op::DeleteName(dst, a));
                    }
                    // Declared variables cannot be deleted.
                    _ => {
                        self.emit(Op::Bool(dst, false));
                    }
                }
            }
            (UnaryOp::Delete, Expr::Member(o, name)) => {
                let r = self.temp();
                self.expr(o, r)?;
                let a = self.atom(name);
                self.emit(Op::DeleteProp(dst, r, a));
            }
            (UnaryOp::Delete, Expr::Index(o, i)) => {
                let r = self.temp();
                self.expr(o, r)?;
                let k = self.temp();
                self.expr(i, k)?;
                self.emit(Op::DeleteIndex(dst, r, k));
            }
            (UnaryOp::Delete, other) => {
                let t = self.temp();
                self.expr(other, t)?;
                self.emit(Op::Bool(dst, true));
            }
            (UnaryOp::Void, other) => {
                let t = self.temp();
                self.expr(other, t)?;
                self.emit(Op::Undefined(dst));
            }
            (op, other) => {
                let t = self.temp();
                self.expr(other, t)?;
                self.emit(Op::Unary(op, dst, t));
            }
        }
        Ok(())
    }

    /// An assignment target, its object and key evaluated once.
    fn place(&mut self, target: &Expr) -> R<Place> {
        Ok(match target {
            Expr::Name(n) => Place::Var(self.resolve(n)),
            Expr::Member(o, name) => {
                let r = self.temp();
                self.expr(o, r)?;
                Place::Prop(r, self.atom(name))
            }
            Expr::Index(o, i) => {
                let r = self.temp();
                self.expr(o, r)?;
                let k = self.temp();
                self.expr(i, k)?;
                Place::Index(r, k)
            }
            // `f() = x` is a run-time error in ES3.
            other => {
                let r = self.temp();
                self.expr(other, r)?;
                let i = self.code.unsupported.len() as u32;
                self.code.unsupported.push("invalid assignment target");
                Place::Invalid(i)
            }
        })
    }

    fn read_place(&mut self, place: &Place, dst: Reg) {
        match place {
            Place::Var(slot) => self.load(dst, *slot),
            Place::Prop(o, a) => {
                self.emit(Op::GetProp(dst, *o, *a));
            }
            Place::Index(o, k) => {
                self.emit(Op::GetIndex(dst, *o, *k));
            }
            Place::Invalid(i) => {
                self.emit(Op::Unsupported(*i));
            }
        }
    }

    fn write_place(&mut self, place: &Place, src: Reg) {
        match place {
            Place::Var(slot) => self.store(*slot, src),
            Place::Prop(o, a) => {
                self.emit(Op::SetProp(*o, *a, src));
            }
            Place::Index(o, k) => {
                self.emit(Op::SetIndex(*o, *k, src));
            }
            Place::Invalid(i) => {
                self.emit(Op::Unsupported(*i));
            }
        }
    }

    fn assign_to(&mut self, target: &Expr, value: Reg, _line: u32) -> R<()> {
        let place = self.place(target)?;
        self.write_place(&place, value);
        Ok(())
    }
}

enum Place {
    Var(Slot),
    Prop(Reg, Atom),
    Index(Reg, Reg),
    Invalid(u32),
}

fn clone_exit(e: &Exit) -> Exit {
    match e {
        Exit::Loop { labels, .. } => Exit::Loop {
            labels: labels.clone(),
            breaks: Vec::new(),
            continues: Vec::new(),
        },
        Exit::Label { label, .. } => Exit::Label {
            label: label.clone(),
            breaks: Vec::new(),
        },
        Exit::Switch { labels, .. } => Exit::Switch {
            labels: labels.clone(),
            breaks: Vec::new(),
        },
        Exit::Finally(b, n) => Exit::Finally(b.clone(), *n),
        Exit::Scope(r) => Exit::Scope(*r),
        Exit::Handler(h) => Exit::Handler(*h),
    }
}

/// Whether evaluating `e` cannot change a variable (no calls, assignments
/// or updates).
fn is_pure(e: &Expr) -> bool {
    match e {
        Expr::Lit(_) | Expr::Name(_) | Expr::This | Expr::Function(_) | Expr::RegExp { .. } => true,
        Expr::Member(o, _) => is_pure(o),
        Expr::Index(o, i) => is_pure(o) && is_pure(i),
        Expr::Unary(op, e) => *op != UnaryOp::Delete && is_pure(e),
        Expr::Binary(_, a, b) | Expr::Logical(_, a, b) => is_pure(a) && is_pure(b),
        Expr::Cond(a, b, c) => is_pure(a) && is_pure(b) && is_pure(c),
        Expr::Array(items) => items.iter().flatten().all(is_pure),
        Expr::Object(props) => props.iter().all(|(_, e)| is_pure(e)),
        Expr::Seq(items) => items.iter().all(is_pure),
        _ => false,
    }
}
