//! Expressions evaluated in Rust without entering JavaScript. The source is
//! compiled once when its comp compiles, for the JavaScript AE users write
//! most (AE's 621 presets: 2 lines at the median, no functions or loops):
//!
//! - `var` declarations, assignments (`=`, `+=` …), `if` / `else`,
//!   `switch`, blocks;
//! - numbers, strings, `true` / `false`, array literals, indexing;
//! - `+ - * / %` with AE's vector semantics, comparisons, `&&`, `||`, `!`,
//!   `?:`;
//! - `time`, `value`, `index`, `thisLayer`, `thisComp`, `thisProperty`, the
//!   layer's transform shortcuts (`position` …), `thisComp.layer(…)`,
//!   `.transform.…`, `effect(…)(…)`, `.value`, `.valueAtTime(t)`, a layer's
//!   `inPoint` / `outPoint` / `startTime` / `width` / `height`, the
//!   property's `numKeys` and `key(n)`, `.wiggle(…)` on a property,
//!   `toComp` / `fromComp` and the other space conversions, shape layers'
//!   `content(…)` items and their properties;
//! - `Math.*`, `linear` / `ease` / `easeIn` / `easeOut`, `clamp`, `length`,
//!   `add` / `sub` / `mul` / `div`, `degreesToRadians` / `radiansToDegrees`,
//!   `random` / `gaussRandom` / `seedRandom`, and `wiggle` and the
//!   `loopIn` / `loopOut` family on the property itself;
//! - text: strings and concatenation, numbers as JavaScript writes them,
//!   `toFixed`, `toString`, `String(…)`, `length` and the common string
//!   methods (UTF-16 indices), `text.sourceText` of any layer, results on
//!   Source Text, `text.animator(…)` with its `property` and
//!   `selector(…)` groups; in Expression Selectors `textIndex`, `textTotal`
//!   and `selectorValue`.
//!
//! Only syntax both of AE's expression engines read (ES3: no `let`, arrow
//! functions, templates …) compiles, so a legacy ExtendScript project gets
//! the same results. The results equal the JavaScript prelude's (the same
//! vector arithmetic, noise and seeds); anything else, and any evaluation
//! that would end in an error or depends on JavaScript's conversions (a
//! string and a number, an object compared), returns `None` and runs in
//! QuickJS, which reports it as before.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bae_model::PrimPath;
use smallvec::{SmallVec, smallvec};

/// A number's or vector's components (AE vectors have up to four).
pub(crate) type Nums = SmallVec<[f64; 4]>;

/// A compiled expression.
#[derive(Clone, Debug)]
pub(crate) struct Fast {
    code: Arc<Code>,
    slots: usize,
    /// Slots captured by functions (cells from the start; `true`: a `let`).
    cells: Vec<(usize, bool)>,
    /// Reads anything but its own property (other layers, effects, the
    /// layer's transform): evaluated on the expression stack, like JS.
    reads_others: bool,
}

/// What an expression does. It may be nested deeply, or a long chain: it is
/// neither copied nor compared, and freed where there is room for that.
#[derive(Debug)]
struct Code {
    source: Box<str>,
    stmts: Vec<Stmt>,
    /// Function declarations: their slots and code.
    hoisted: Vec<(usize, Arc<FuncDef>)>,
}

impl PartialEq for Fast {
    fn eq(&self, other: &Self) -> bool {
        self.code.source == other.code.source
    }
}

impl Drop for Code {
    fn drop(&mut self) {
        let code = (
            std::mem::take(&mut self.stmts),
            std::mem::take(&mut self.hoisted),
        );
        super::depth::with_room(&self.source, move || drop(code));
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Stmt {
    /// `var a = …, b;` (no completion value).
    Var(Vec<(usize, Option<Expr>)>),
    /// The script's value is the last expression statement executed.
    Expr(Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    /// A block and its captured `let`s (new cells each time it runs).
    Block(Vec<Stmt>, Vec<usize>),
    /// The cases' tests (`None`: `default`) and statements, and the `let`s
    /// of its block (`true`: captured), in their dead zone until declared.
    Switch(Expr, Vec<(Option<Expr>, Vec<Stmt>)>, Vec<(usize, bool)>),
    Break,
    /// `throw`: JavaScript throws it (the evaluation falls back there).
    Throw,
    Continue,
    /// An expression whose value is not the script's (a `for` head).
    Eval(Expr),
    /// `for` / `while` (`test_first`) / `do … while`.
    Loop {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        update: Option<Expr>,
        body: Vec<Stmt>,
        test_first: bool,
        /// The head's captured `let`s: each turn gets its own copy.
        per_turn: Vec<usize>,
    },
    Return(Option<Expr>),
}

/// How a block of statements ended.
#[derive(Clone, Copy, PartialEq)]
enum Flow {
    Normal,
    Break,
    Continue,
    /// A `return`; the value is in `Run::ret`.
    Return,
}

/// A variable: a slot of the running function, or one of the cells its
/// closure captured.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Var {
    Local(usize),
    Up(usize),
}

/// Where a closure's captured cell comes from when it is made: the making
/// function's slot or one of its own captured cells.
#[derive(Clone, Copy, Debug, PartialEq)]
enum UpSrc {
    Local(usize),
    Up(usize),
}

/// A compiled function.
#[derive(Debug, PartialEq)]
pub(crate) struct FuncDef {
    /// Parameters take the first slots.
    params: usize,
    slots: usize,
    /// Slots captured by inner functions (cells from the start; `true`: a
    /// `let`, in its temporal dead zone until declared).
    cells: Vec<(usize, bool)>,
    ups: Vec<UpSrc>,
    hoisted: Vec<(usize, Arc<FuncDef>)>,
    body: Vec<Stmt>,
    /// The slot of `arguments`, when the function reads it.
    arguments: Option<usize>,
    /// A named function expression's own name.
    own_name: Option<usize>,
    /// `...rest`'s slot.
    rest: Option<usize>,
}

/// A function value: its code and the cells it captured.
pub(crate) struct Closure {
    def: Arc<FuncDef>,
    ups: Rc<[Shared]>,
}

impl PartialEq for Closure {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl std::fmt::Debug for Closure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("function")
    }
}

/// An array the script changes in place.
#[derive(Clone)]
pub(crate) struct List(Rc<RefCell<Vec<V>>>);

impl PartialEq for List {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for List {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("array")
    }
}

/// An object made by the script (shared, as in JavaScript).
#[derive(Clone)]
pub(crate) struct Obj(Rc<RefCell<Fields>>);

/// An object's fields, in the order they were added.
type Fields = Vec<(Arc<str>, V)>;

/// `Object.prototype`'s members: a script reading one gets JS's own value.
const OBJECT_PROTOTYPE: &[&str] = &[
    "constructor",
    "toString",
    "toLocaleString",
    "valueOf",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "__proto__",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
];

impl Obj {
    /// A field (`undefined` when missing).
    fn get(&self, key: &str) -> Option<V> {
        match self.0.borrow().iter().find(|(k, _)| **k == *key) {
            Some((_, v)) => Some(v.clone()),
            None if OBJECT_PROTOTYPE.contains(&key) => None,
            None => Some(V::Undef),
        }
    }

    fn set(&self, key: &str, v: V) -> Option<()> {
        if key == "__proto__" {
            return None;
        }
        let mut fields = self.0.borrow_mut();
        match fields.iter_mut().find(|(k, _)| **k == *key) {
            Some((_, old)) => *old = v,
            None => fields.push((Arc::from(key), v)),
        }
        Some(())
    }
}

impl PartialEq for Obj {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Obj {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("object")
    }
}

/// A key as JavaScript makes it from a value.
fn key_of(v: &V) -> Option<Arc<str>> {
    match v {
        V::S(s) => Some(s.clone()),
        V::N(n) => Some(Arc::from(number_to_string(*n))),
        _ => None,
    }
}

/// A captured variable's cell.
#[derive(Clone)]
pub(crate) struct Shared(Rc<RefCell<V>>);

impl Shared {
    fn new(v: V) -> Self {
        Shared(Rc::new(RefCell::new(v)))
    }

    /// Its value; `None` in a `let`'s temporal dead zone (JS throws).
    fn get(&self) -> Option<V> {
        match &*self.0.borrow() {
            V::Hole => None,
            v => Some(v.clone()),
        }
    }

    fn set(&self, v: V) {
        *self.0.borrow_mut() = v;
    }
}

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cell")
    }
}

/// How much stack compiled calls may use (from the thread's outermost
/// compiled evaluation) before the evaluation goes to QuickJS, which has its
/// own limit (`JS_STACK`): about 80 calls deep (unoptimized builds take ten
/// times the stack per call). Expressions may run on a 1 MiB stack.
const STACK_BUDGET: usize = 256 << 10;

/// The same for what is nested in one statement, or is a long chain.
const DEEP_BUDGET: usize = 512 << 10;

thread_local! {
    /// The stack address of the thread's outermost compiled evaluation (0:
    /// none running); nested evaluations share its budget.
    static STACK_TOP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Marks the outermost compiled evaluation's stack address while it runs.
struct StackTop(bool);

impl StackTop {
    fn enter(here: usize) -> (Self, usize) {
        let top = STACK_TOP.get();
        if top == 0 {
            STACK_TOP.set(here);
            (StackTop(true), here)
        } else {
            (StackTop(false), top)
        }
    }
}

impl Drop for StackTop {
    fn drop(&mut self) {
        if self.0 {
            STACK_TOP.set(0);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Num(f64),
    Str(Arc<str>),
    Bool(bool),
    Local(usize),
    /// A captured variable of the running closure.
    Up(usize),
    Assign(Var, Box<Expr>),
    /// `++` / `--` of a variable: the step and whether it is a prefix.
    Update(Var, f64, bool),
    /// A function expression: makes a closure.
    Func(Arc<FuncDef>),
    /// See `E::Iter` … `E::Spread`.
    Iter(Box<Expr>),
    Elem(Box<Expr>, usize),
    Rest(Box<Expr>, usize),
    IfUndef(Box<Expr>, Box<Expr>),
    Seq(Vec<Expr>),
    Spread(Box<Expr>),
    Null,
    Object(Vec<(OKey, Expr)>),
    /// `o.name` from the script: an object's field, else the AE member.
    Dot(Box<Expr>, Option<Member>, Arc<str>),
    /// `o.name(…)`: an object's function, else the AE method.
    DotCall(Box<Expr>, Option<Method>, Arc<str>, Vec<Expr>),
    SetField(Box<Expr>, Arc<str>, Option<Op>, Box<Expr>),
    SetIndex(Box<Expr>, Box<Expr>, Option<Op>, Box<Expr>),
    UpdateField(Box<Expr>, Arc<str>, f64, bool),
    UpdateIndex(Box<Expr>, Box<Expr>, f64, bool),
    /// A value for a changed array's variable: an array becomes a list.
    ToList(Box<Expr>),
    /// `let x;`, which each turn of a loop starts again.
    Undefined,
    Time,
    Value,
    ThisLayer,
    ThisComp,
    ThisProperty,
    /// An Expression Selector's `textIndex`, `textTotal`, `selectorValue`.
    TextIndex,
    TextTotal,
    SelectorValue,
    Arr(Vec<Expr>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Cmp(Cmp, Box<Expr>, Box<Expr>),
    /// `&&` (true) or `||`.
    Logic(bool, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Fun, Vec<Expr>),
    Member(Box<Expr>, Member),
    Method(Box<Expr>, Method, Vec<Expr>),
    /// Calling a value: an effect with a parameter's name or index.
    Invoke(Box<Expr>, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
}

/// An object literal's entry key.
#[derive(Clone, Debug, PartialEq)]
enum OKey {
    Name(Arc<str>),
    Computed(Expr),
    Spread,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fun {
    Linear,
    Ease,
    EaseIn,
    EaseOut,
    Wiggle,
    /// (out, by duration)
    Loop(bool, bool),
    Math(MathFn),
    DegToRad,
    RadToDeg,
    Clamp,
    Length,
    Add,
    Sub,
    Mul,
    Div,
    Random,
    GaussRandom,
    SeedRandom,
    Noise,
    /// `String(x)`.
    Str,
    /// `String.fromCharCode`.
    FromCharCode,
    PosterizeTime,
    FramesToTime,
    TimeToFrames,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum MathFn {
    Abs,
    Floor,
    Ceil,
    Round,
    Sqrt,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Exp,
    Log,
    Pow,
    Min,
    Max,
}

/// Members the compiled path reads.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Member {
    Transform,
    /// A property by its expression name (`position`, `size`, `copies` …),
    /// resolved by what it is read from.
    Named(&'static str),
    Value,
    Index,
    Name,
    Width,
    Height,
    Duration,
    FrameDuration,
    NumLayers,
    InPoint,
    OutPoint,
    StartTime,
    NumKeys,
    /// A keyframe's time.
    Time,
    PixelAspect,
    /// A layer's `text` group, its `sourceText`.
    Text,
    /// `content` itself, not called.
    Content,
    SourceText,
    /// A string's or array's `length`.
    Length,
    /// A text animator's `property` group, a Range Selector's `advanced`.
    Property,
    Advanced,
    PropertyIndex,
    /// `sourceRectAtTime`'s `top` and `left`.
    Top,
    Left,
    Marker,
    /// A marker's fields.
    Comment,
    Chapter,
    Url,
    FrameTarget,
    CuePointName,
    ProtectedRegion,
    EventCuePoint,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Method {
    Effect,
    Layer,
    ValueAtTime,
    Key,
    Content,
    Wiggle,
    /// The space conversion `__h.xform` numbers (0 toComp … 8
    /// fromCompToSurface).
    Xform(u8),
    /// A number's or string's method.
    Str(StrFn),
    Animator,
    Selector,
    SourceRect,
    NearestKey,
    /// An array's method taking a callback.
    Each(ArrFn),
    /// An array's method changing it in place.
    Mut(MutFn),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum MutFn {
    Push,
    Pop,
    Shift,
    Unshift,
    Splice,
    Sort,
    Reverse,
    Fill,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ArrFn {
    Map,
    ForEach,
    Filter,
    Reduce,
    ReduceRight,
    Some,
    Every,
    Find,
    FindIndex,
    FindLast,
    FindLastIndex,
}

fn arr_fn(name: &str) -> Option<ArrFn> {
    Some(match name {
        "map" => ArrFn::Map,
        "forEach" => ArrFn::ForEach,
        "filter" => ArrFn::Filter,
        "reduce" => ArrFn::Reduce,
        "reduceRight" => ArrFn::ReduceRight,
        "some" => ArrFn::Some,
        "every" => ArrFn::Every,
        "find" => ArrFn::Find,
        "findIndex" => ArrFn::FindIndex,
        "findLast" => ArrFn::FindLast,
        "findLastIndex" => ArrFn::FindLastIndex,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum StrFn {
    ToFixed,
    ToString,
    CharAt,
    Substr,
    Substring,
    Slice,
    IndexOf,
    ToUpperCase,
    ToLowerCase,
    Trim,
    LastIndexOf,
    /// A string pattern's first match (a regular expression or a `$`
    /// pattern runs in JavaScript).
    Replace,
    Split,
    /// An array's `join`.
    Join,
    Includes,
    StartsWith,
    EndsWith,
    PadStart,
    PadEnd,
    Repeat,
    CharCodeAt,
    Concat,
}

fn str_fn(name: &str) -> Option<StrFn> {
    Some(match name {
        "toFixed" => StrFn::ToFixed,
        "toString" => StrFn::ToString,
        "charAt" => StrFn::CharAt,
        "substr" => StrFn::Substr,
        "substring" => StrFn::Substring,
        "slice" => StrFn::Slice,
        "indexOf" => StrFn::IndexOf,
        "toUpperCase" => StrFn::ToUpperCase,
        "toLowerCase" => StrFn::ToLowerCase,
        "trim" => StrFn::Trim,
        "lastIndexOf" => StrFn::LastIndexOf,
        "replace" => StrFn::Replace,
        "split" => StrFn::Split,
        "join" => StrFn::Join,
        "includes" => StrFn::Includes,
        "startsWith" => StrFn::StartsWith,
        "endsWith" => StrFn::EndsWith,
        "padStart" => StrFn::PadStart,
        "padEnd" => StrFn::PadEnd,
        "repeat" => StrFn::Repeat,
        "charCodeAt" => StrFn::CharCodeAt,
        "concat" => StrFn::Concat,
        _ => return None,
    })
}

/// The space conversions by name and `__h.xform`'s number.
const XFORMS: &[(&str, u8)] = &[
    ("toComp", 0),
    ("fromComp", 1),
    ("toCompVec", 2),
    ("fromCompVec", 3),
    ("toWorld", 4),
    ("fromWorld", 5),
    ("toWorldVec", 6),
    ("fromWorldVec", 7),
    ("fromCompToSurface", 8),
];

/// A layer's transform properties by their expression names (the prelude's
/// `__TRANSFORM`, without the 3D-only and separated ones).
const TRANSFORM: &[(&str, &str)] = &[
    ("anchorPoint", "transform:anchor_point"),
    ("position", "transform:position"),
    ("scale", "transform:scale"),
    ("rotation", "transform:rotation"),
    ("zRotation", "transform:rotation"),
    ("opacity", "transform:opacity"),
];

/// A shape group's transform (the prelude's `__ShapeItem.transform`).
const SHAPE_TRANSFORM: &[(&str, &str)] = &[
    ("anchorPoint", "transform:anchor_point"),
    ("position", "transform:position"),
    ("scale", "transform:scale"),
    ("skew", "transform:skew"),
    ("skewAxis", "transform:skew_axis"),
    ("rotation", "transform:rotation"),
    ("opacity", "transform:opacity"),
];

type Names = &'static [(&'static str, &'static str)];

/// Shape items' properties by item type (the prelude's `__SHAPE_PROPS`).
const SHAPE_PROPS: &[(&str, Names)] = &[
    (
        "Rect",
        &[
            ("size", "size"),
            ("position", "position"),
            ("roundness", "roundness"),
        ],
    ),
    ("Ellipse", &[("size", "size"), ("position", "position")]),
    (
        "Star",
        &[
            ("points", "points"),
            ("position", "position"),
            ("rotation", "rotation"),
            ("innerRadius", "inner_radius"),
            ("outerRadius", "outer_radius"),
            ("innerRoundness", "inner_roundness"),
            ("outerRoundness", "outer_roundness"),
        ],
    ),
    ("Path", &[("path", "path")]),
    ("Fill", &[("color", "color"), ("opacity", "opacity")]),
    (
        "Stroke",
        &[
            ("color", "color"),
            ("opacity", "opacity"),
            ("strokeWidth", "width"),
            ("miterLimit", "miter_limit"),
        ],
    ),
    (
        "GradientFill",
        &[
            ("startPoint", "start_point"),
            ("endPoint", "end_point"),
            ("highlightLength", "highlight_length"),
            ("highlightAngle", "highlight_angle"),
            ("opacity", "opacity"),
        ],
    ),
    (
        "GradientStroke",
        &[
            ("startPoint", "start_point"),
            ("endPoint", "end_point"),
            ("highlightLength", "highlight_length"),
            ("highlightAngle", "highlight_angle"),
            ("opacity", "opacity"),
            ("strokeWidth", "width"),
            ("miterLimit", "miter_limit"),
        ],
    ),
];

/// Shape operators' properties by operator (`__OPERATOR_PROPS`).
const OPERATOR_PROPS: &[(&str, Names)] = &[
    (
        "trim",
        &[
            ("start", "trim:start"),
            ("end", "trim:end"),
            ("offset", "trim:offset"),
        ],
    ),
    (
        "repeater",
        &[("copies", "repeater:copies"), ("offset", "repeater:offset")],
    ),
];

/// A text animator's properties by expression name (the prelude's
/// `__ANIMATOR_PROPS`).
const ANIMATOR_PROPS: Names = &[
    ("anchorPoint", "animator:anchor_point"),
    ("position", "animator:position"),
    ("scale", "animator:scale"),
    ("skew", "animator:skew"),
    ("skewAxis", "animator:skew_axis"),
    ("xRotation", "animator:rotation_x"),
    ("yRotation", "animator:rotation_y"),
    ("rotation", "animator:rotation"),
    ("zRotation", "animator:rotation"),
    ("opacity", "animator:opacity"),
    ("fillColor", "animator:fill_color"),
    ("fillHue", "animator:fill_hue"),
    ("fillSaturation", "animator:fill_saturation"),
    ("fillBrightness", "animator:fill_brightness"),
    ("fillOpacity", "animator:fill_opacity"),
    ("strokeColor", "animator:stroke_color"),
    ("strokeHue", "animator:stroke_hue"),
    ("strokeSaturation", "animator:stroke_saturation"),
    ("strokeBrightness", "animator:stroke_brightness"),
    ("strokeOpacity", "animator:stroke_opacity"),
    ("strokeWidth", "animator:stroke_width"),
    ("trackingAmount", "animator:tracking"),
    ("lineAnchor", "animator:line_anchor"),
    ("lineSpacing", "animator:line_spacing"),
    ("characterValue", "animator:character_value"),
    ("characterOffset", "animator:character_offset"),
    ("blur", "animator:blur"),
];

/// Text selectors' properties by kind (`__SELECTOR_PROPS`).
const SELECTOR_PROPS: &[(&str, Names)] = &[
    (
        "range",
        &[("start", "start"), ("end", "end"), ("offset", "offset")],
    ),
    (
        "wiggly",
        &[
            ("mode", "mode"),
            ("maxAmount", "max_amount"),
            ("minAmount", "min_amount"),
            ("basedOn", "based_on"),
            ("wigglesSecond", "wiggles_per_second"),
            ("correlation", "correlation"),
            ("temporalPhase", "temporal_phase"),
            ("spatialPhase", "spatial_phase"),
            ("lockDimensions", "lock_dimensions"),
            ("randomSeed", "random_seed"),
        ],
    ),
    (
        "expression",
        &[("basedOn", "based_on"), ("amount", "expression_amount")],
    ),
];

/// A Range Selector's Advanced group (`__ADVANCED_PROPS`).
const ADVANCED_PROPS: Names = &[
    ("units", "units"),
    ("basedOn", "based_on"),
    ("mode", "mode"),
    ("amount", "amount"),
    ("shape", "shape"),
    ("smoothness", "smoothness"),
    ("easeHigh", "ease_high"),
    ("easeLow", "ease_low"),
    ("randomizeOrder", "randomize_order"),
    ("randomSeed", "random_seed"),
];

fn lookup(names: Names, name: &str) -> Option<&'static str> {
    names.iter().find(|(n, _)| *n == name).map(|(_, a)| *a)
}

/// The static spelling of a property name any table knows.
fn named(name: &str) -> Option<&'static str> {
    TRANSFORM
        .iter()
        .chain(SHAPE_TRANSFORM)
        .chain(SHAPE_PROPS.iter().flat_map(|(_, n)| n.iter()))
        .chain(OPERATOR_PROPS.iter().flat_map(|(_, n)| n.iter()))
        .chain(ANIMATOR_PROPS)
        .chain(SELECTOR_PROPS.iter().flat_map(|(_, n)| n.iter()))
        .chain(ADVANCED_PROPS)
        .find(|(n, _)| *n == name)
        .map(|(n, _)| *n)
}

/// A property of a layer, of one of its effects or of a shape item.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PropRef {
    pub comp: usize,
    pub layer: usize,
    /// `None`: the layer itself.
    pub prim: Option<PrimPath>,
    pub attr: Attr,
}

/// An attribute name: one of the tables', or an effect parameter's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Attr {
    Static(&'static str),
    Shared(Arc<str>),
}

impl Attr {
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Attr::Static(s) => s,
            Attr::Shared(s) => s,
        }
    }
}

impl PropRef {
    /// The prim as the host functions take it (empty: the layer).
    pub(crate) fn prim_str(&self) -> &str {
        self.prim.as_ref().map_or("", PrimPath::as_str)
    }
}

/// A layer or effect parameter named or numbered (1-based) in the source.
#[derive(Clone, Copy)]
pub(crate) enum Which<'a> {
    Name(&'a str),
    Index(usize),
}

/// A comp's facts expressions read (`thisComp.width` …).
pub(crate) struct CompFacts {
    pub display_start: f64,
    pub width: f64,
    pub height: f64,
    pub duration: f64,
    pub frame_duration: f64,
    pub num_layers: usize,
    pub pixel_aspect: f64,
}

/// A comp's or layer's markers; a layer's are in its time base.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Markers {
    pub list: Arc<[crate::eval::CompiledMarker]>,
    pub timing: Option<crate::time::LayerTiming>,
}

impl Markers {
    /// Marker `i`'s comp time (seconds).
    fn time(&self, i: usize) -> f64 {
        let t = self.list[i].time;
        self.timing.map_or(t, |l| l.comp_time(t)).as_seconds()
    }
}

/// A shape layer's content item (`content("Group 1")`).
#[derive(Debug, PartialEq)]
pub(crate) struct ShapeItem {
    pub path: PrimPath,
    /// `ShapeGroup`, `Rect` … or `ShapeOperator`.
    pub kind: String,
    /// A shape operator's kind (`trim`, `repeater` …).
    pub operator: String,
    pub name: Arc<str>,
}

/// A layer's facts expressions read (`inPoint` …; no size: a camera or light).
pub(crate) struct LayerFacts {
    pub in_point: f64,
    pub out_point: f64,
    pub start_time: f64,
    pub size: Option<[f64; 2]>,
    pub kind: bae_model::LayerKind,
}

/// A value while evaluating.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum V {
    N(f64),
    B(bool),
    A(Nums),
    S(Arc<str>),
    Undef,
    Layer(usize, usize),
    Comp(usize),
    Transform(usize, usize),
    Prop(PropRef),
    /// The expression's own property (`thisProperty`).
    Own,
    /// An effect of a layer: its prim path and whether it is a Layer Control.
    Effect(usize, usize, PrimPath, bool),
    /// A keyframe of the property: time, value and 1-based index.
    Key(f64, Nums, usize),
    Shape(usize, usize, Arc<ShapeItem>),
    /// A shape group's transform (its group's path).
    ShapeTransform(usize, usize, PrimPath),
    /// A layer's `text` group.
    TextGroup(usize, usize),
    /// A text animator, its `property` group.
    Animator(usize, usize, Arc<TextItem>),
    AnimatorProps(usize, usize, Arc<TextItem>),
    /// `sourceRectAtTime`'s object: left, top, width, height.
    Rect([f64; 4]),
    Func(Rc<Closure>),
    /// A function's `arguments`.
    Args(Rc<[V]>),
    /// A captured variable's slot holds its cell.
    Cell(Shared),
    /// A captured `let` before its declaration ran.
    Hole,
    Null,
    Obj(Obj),
    /// An array the script changes in place (shared, as in JavaScript).
    List(List),
    /// A layer's or comp's `marker`.
    Markers(Markers),
    /// One of them (0-based).
    Marker(Markers, usize),
    /// An array of strings (`split`): indexed, its `length`, `join`.
    Strings(Arc<[Arc<str>]>),
    /// A text selector, a Range Selector's `advanced` group.
    Selector(usize, usize, Arc<TextItem>),
    Advanced(usize, usize, Arc<TextItem>),
}

/// A text animator or selector.
#[derive(Debug, PartialEq)]
pub(crate) struct TextItem {
    pub path: PrimPath,
    pub name: Arc<str>,
    pub index: usize,
    /// An animator's properties (the ones added to it); a selector's kind
    /// (`range`, `wiggly`, `expression`).
    pub attrs: Vec<String>,
    pub kind: String,
}

/// An expression's result as JavaScript ends it (`__val` of the wrapper).
pub(crate) enum Out {
    Nums(Nums),
    Bool(bool),
    Str(Arc<str>),
}

/// What an expression reads, exactly as the JS host functions give it.
pub(crate) trait Env {
    /// `time` (comp seconds).
    fn now(&self) -> f64;
    fn bounds(&self) -> (f64, f64);
    /// The pre-expression value at comp time `t` (seconds), as JS sees it.
    fn pre(&self, t: f64) -> Nums;
    /// How many keyframes there are.
    fn key_count(&self) -> usize;
    /// One of them, from 0: comp time (seconds) and value.
    fn key(&self, index: usize) -> Option<(f64, Nums)>;
    /// The one nearest to comp time `t`, the first of two as near.
    fn nearest_key(&self, t: f64) -> Option<usize>;
    /// Pre-expression velocity at `t` (AE's forward difference).
    fn pre_velocity(&self, t: f64) -> Nums;
    /// The property's random seed (`wiggle`).
    fn seed(&self) -> u32;
    /// The expression's comp and layer.
    fn here(&self) -> (usize, usize);
    fn layer_index(&self, comp: usize, which: Which<'_>) -> Option<usize>;
    fn layer_name(&self, comp: usize, layer: usize) -> Option<Arc<str>>;
    fn layer_facts(&self, comp: usize, layer: usize) -> Option<LayerFacts>;
    fn comp_facts(&self, comp: usize) -> Option<CompFacts>;
    /// An effect's path and whether it is a Layer Control.
    fn effect(&self, comp: usize, layer: usize, which: Which<'_>) -> Option<(PrimPath, bool)>;
    /// A parameter's attribute.
    fn param(&self, comp: usize, layer: usize, effect: &PrimPath, which: Which<'_>)
    -> Option<Attr>;
    /// A property's value (after its expression) at comp time `t`, and
    /// whether it is the same at every time; `None` when JS would throw.
    fn prop(&self, p: &PropRef, t: f64) -> Option<(Nums, bool)>;
    /// The expression's own property has keyframes.
    fn own_animated(&self) -> bool;
    /// The own property's text before its expression at `t`, when it is
    /// Source Text.
    fn pre_text(&self, t: f64) -> Option<String>;
    /// A Source Text property's text (after its expression) at `t`, and
    /// whether it is the same at every time.
    fn text(&self, p: &PropRef, t: f64) -> Option<(String, bool)>;
    /// In an Expression Selector: `textIndex`, `textTotal`, `selectorValue`.
    fn selector(&self) -> Option<(f64, f64, [f64; 3])>;
    /// A text layer's animator by name or index.
    fn animator(&self, comp: usize, layer: usize, which: Which<'_>) -> Option<TextItem>;
    /// An animator's selector by name or index.
    fn selector_of(
        &self,
        comp: usize,
        layer: usize,
        animator: &PrimPath,
        which: Which<'_>,
    ) -> Option<TextItem>;
    /// The seed `random` starts from (a selector's is per text unit).
    fn rng_seed(&self) -> u32 {
        self.seed()
    }
    /// A property's random seed (`wiggle` of another property).
    fn seed_of(&self, p: &PropRef) -> u32;
    /// An item of the layer's Contents (`parent` empty) or of a group's.
    fn content(
        &self,
        comp: usize,
        layer: usize,
        parent: Option<&PrimPath>,
        which: Which<'_>,
    ) -> Option<ShapeItem>;
    /// `__h.xform`: point `p` through conversion `kind` at comp time `t`.
    fn xform(&self, comp: usize, layer: usize, t: f64, kind: u8, p: &[f64]) -> Option<Nums>;
    /// `sourceRectAtTime`: left, top, width, height.
    fn source_rect(&self, comp: usize, layer: usize, t: f64, extents: bool) -> Option<[f64; 4]>;
    /// A layer's markers, or the comp's (`layer` `None`), by time.
    fn markers(&self, comp: usize, layer: Option<usize>) -> Option<Markers>;
}

impl Fast {
    pub(crate) fn compile(source: &str) -> Option<Fast> {
        Fast::build(source).ok()
    }

    /// The compiled expression, or why the compiler refused it: the stage,
    /// and for the parser the kind of token it stopped at (never the
    /// source's own names or text).
    pub(crate) fn build(source: &str) -> Result<Fast, String> {
        super::depth::with_room(source, || Fast::build_here(source))
            .unwrap_or_else(|| Err("too deep".into()))
    }

    fn build_here(source: &str) -> Result<Fast, String> {
        let tokens = lex(source).ok_or("lexer")?;
        let mut p = Parser {
            t: &tokens,
            i: 0,
            switches: 0,
            loops: 0,
            functions: 0,
            temps: 0,
        };
        let mut stmts = Vec::new();
        while p.i < tokens.len() {
            let at = |p: &Parser<'_>| format!("parser at {}", token_kind(tokens.get(p.i)));
            stmts.push(p.stmt().ok_or_else(|| at(&p))?);
        }
        let mut r = Resolver {
            arrays: Rc::new(ArrayVars::of(&stmts)),
            ..Resolver::default()
        };
        for s in &stmts {
            r.declare(s);
        }
        let reserved_name = "a variable named like an AE name";
        if r.names.iter().any(|n| reserved(n)) {
            return Err(reserved_name.into());
        }
        let (stmts, _) = r.scoped(stmts).ok_or("resolver")?;
        // Functions may have made more of the script's variables.
        if r.names.iter().any(|n| reserved(n)) {
            return Err(reserved_name.into());
        }
        Ok(Fast {
            slots: r.names.len(),
            cells: r.cells(),
            reads_others: r.reads_others,
            code: Arc::new(Code {
                source: source.into(),
                stmts,
                hoisted: r.hoisted,
            }),
        })
    }

    pub(crate) fn reads_others(&self) -> bool {
        self.reads_others
    }

    /// The result's components, and whether it is the same at every time
    /// (it read nothing changing with time); `None` when JS has to evaluate
    /// it.
    pub(crate) fn eval(&self, env: &dyn Env) -> Option<(Out, bool)> {
        let here = 0u8;
        let (_outermost, stack_top) = StackTop::enter(std::ptr::addr_of!(here) as usize);
        let mut run = Run {
            env,
            locals: smallvec![V::Undef; self.slots],
            completion: V::Undef,
            steady: std::cell::Cell::new(true),
            rng: Rng {
                base: env.rng_seed(),
                ..Rng::default()
            },
            now: env.now(),
            ups: Rc::new([]),
            ret: V::Undef,
            stack_top,
            made: Vec::new(),
            objects: Vec::new(),
            lists: Vec::new(),
            turns: std::cell::Cell::new(0),
            room: std::cell::Cell::new(ROOM),
        };
        run.enter(&self.cells, &self.code.hoisted)?;
        run.block(&self.code.stmts)?;
        // `__val(r)` of the wrapper, then the JS result's numbers.
        let result = std::mem::replace(&mut run.completion, V::Undef);
        let out = match run.val(result)? {
            V::N(n) => Out::Nums(smallvec![n]),
            V::B(b) => Out::Bool(b),
            V::A(a) => Out::Nums(a),
            V::S(s) => Out::Str(s),
            _ => return None,
        };
        Some((out, run.steady.get()))
    }
}

/// Names the compiler gives meanings: a script declaring or assigning one
/// (shadowing `position` …) runs in JS.
/// A token as the corpus tool may print it: punctuators, keywords and
/// standard names as they are, other names, numbers and strings by kind.
fn token_kind(t: Option<&Token>) -> String {
    const NAMES: &[&str] = &[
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
        "export",
        "extends",
        "finally",
        "for",
        "function",
        "if",
        "import",
        "in",
        "instanceof",
        "let",
        "new",
        "return",
        "super",
        "switch",
        "this",
        "throw",
        "try",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
        "async",
        "await",
        "of",
        "get",
        "set",
        "null",
        "true",
        "false",
        "undefined",
        "NaN",
        "Infinity",
        "arguments",
        "Math",
        "JSON",
        "Object",
        "Array",
        "String",
        "Number",
        "Boolean",
        "Date",
        "RegExp",
        "Symbol",
        "Map",
        "Set",
        "Intl",
        "Promise",
        "Error",
        "eval",
        "parseInt",
        "parseFloat",
    ];
    match t.map(|t| &t.tok) {
        None => "end of input".into(),
        Some(Tok::P(p)) => format!("'{p}'"),
        Some(Tok::Num(_)) => "a number".into(),
        Some(Tok::Str(_)) => "a string".into(),
        Some(Tok::Ident(n)) if NAMES.contains(&n.as_str()) || reserved(n) => format!("'{n}'"),
        Some(Tok::Ident(_)) => "a name".into(),
    }
}

fn reserved(name: &str) -> bool {
    matches!(
        name,
        "time"
            | "value"
            | "thisLayer"
            | "thisComp"
            | "thisProperty"
            | "Math"
            | "true"
            | "false"
            | "textIndex"
            | "textTotal"
            | "selectorValue"
    ) || function(name).is_some()
        || super::is_ae_name(name)
}

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    P(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
struct Token {
    tok: Tok,
    /// A line break precedes it (automatic semicolon insertion).
    nl: bool,
}

const PUNCT: &[&str] = &[
    "===", "!==", "==", "!=", "<=", ">=", "=>", "&&", "||", "++", "--", "+=", "-=", "*=", "/=",
    "%=", "(", ")", "[", "]", "{", "}", ",", ";", "...", ".", "+", "-", "*", "/", "%", "<", ">",
    "!", "?", ":", "=",
];

fn lex(src: &str) -> Option<Vec<Token>> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut nl = false;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' || c == b'\r' {
            nl = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' && b[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = src[i + 2..].find("*/")? + i + 2;
            nl |= src[i..end].contains(['\n', '\r']);
            i = end + 2;
            continue;
        }
        let tok = if c.is_ascii_digit()
            || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                i += 1;
                if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
                    i += 1;
                }
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            // `010` is eight, `09` nine: JavaScript's rules for old scripts.
            if c == b'0' && b.get(start + 1).is_some_and(u8::is_ascii_digit) {
                return None;
            }
            // `0x10`, `5px` …
            if i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                return None;
            }
            Tok::Num(src[start..i].parse().ok()?)
        } else if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                i += 1;
            }
            Tok::Ident(src[start..i].to_owned())
        } else if c == b'"' || c == b'\'' {
            let mut s = String::new();
            let mut chars = src[i + 1..].char_indices();
            loop {
                let (k, ch) = chars.next()?;
                match ch {
                    '\\' => {
                        let (_, e) = chars.next()?;
                        let mut hex = |n: usize| {
                            let mut code = 0;
                            for _ in 0..n {
                                code = code * 16 + chars.next()?.1.to_digit(16)?;
                            }
                            char::from_u32(code)
                        };
                        s.push(match e {
                            'n' => '\n',
                            't' => '\t',
                            'r' => '\r',
                            'b' => '\u{8}',
                            'f' => '\u{c}',
                            'v' => '\u{b}',
                            'x' => hex(2)?,
                            'u' => hex(4)?,
                            '0' if !src[i + 1 + k + 2..]
                                .starts_with(|d: char| d.is_ascii_digit()) =>
                            {
                                '\0'
                            }
                            '\\' | '\'' | '"' => e,
                            _ => return None,
                        });
                    }
                    '\n' | '\r' => return None,
                    ch if ch as u32 == u32::from(c) => {
                        i += 1 + k + 1;
                        break;
                    }
                    ch => s.push(ch),
                }
            }
            Tok::Str(s)
        } else {
            let p = PUNCT.iter().find(|p| src[i..].starts_with(**p))?;
            i += p.len();
            Tok::P(p)
        };
        out.push(Token { tok, nl });
        nl = false;
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Parser (names unresolved)
// ---------------------------------------------------------------------------

/// Source syntax before names resolve.
#[derive(Clone, Debug)]
enum S {
    Var(Vec<(String, Option<E>)>),
    /// `let` / `const` (true): block-scoped (JavaScript-engine projects).
    Let(bool, Vec<(String, Option<E>)>),
    Expr(E),
    If(E, Vec<S>, Vec<S>),
    Block(Vec<S>),
    Switch(E, Vec<(Option<E>, Vec<S>)>),
    Break,
    /// `try { … } catch (e) { … }`: the block runs here; whatever would throw
    /// falls back to JavaScript, which runs the handler.
    Try(Vec<S>, Vec<S>),
    Throw,
    Continue,
    /// `function name(…) { … }`.
    Func(String, Box<FnSyn>),
    Return(Option<E>),
    /// `for`, `while` (`test_first`) and `do … while`.
    Loop {
        init: Option<Box<S>>,
        cond: Option<E>,
        update: Option<E>,
        body: Vec<S>,
        test_first: bool,
    },
}

#[derive(Clone, Debug)]
enum E {
    Num(f64),
    Str(String),
    Bool(bool),
    Ident(String),
    /// `name = e` (compound assignments become `name = name op e`).
    Assign(String, Box<E>),
    /// `++name` / `name--` …: the step and whether it is a prefix.
    Update(String, f64, bool),
    /// A function expression or arrow function.
    Func(Box<FnSyn>),
    /// A value being destructured or spread: an array (anything else is
    /// JS's TypeError).
    Iter(Box<E>),
    /// Element `i` of an iterated array (`undefined` past its end).
    Elem(Box<E>, usize),
    /// The elements from `i` on (`...rest`).
    Rest(Box<E>, usize),
    /// The value, or the default when it is `undefined`.
    IfUndef(Box<E>, Box<E>),
    /// The comma operator (destructuring assignments): the last value.
    Seq(Vec<E>),
    /// `...e` in a call's arguments or an array literal.
    Spread(Box<E>),
    Null,
    Undefined,
    Arr(Vec<E>),
    Neg(Box<E>),
    Not(Box<E>),
    Bin(Op, Box<E>, Box<E>),
    Cmp(Cmp, Box<E>, Box<E>),
    Logic(bool, Box<E>, Box<E>),
    Cond(Box<E>, Box<E>, Box<E>),
    Member(Box<E>, String),
    Call(Box<E>, Vec<E>),
    Index(Box<E>, Box<E>),
    /// `{a: 1, b, [k]: v, ...o}`.
    Object(Vec<OProp>),
    /// `o.name = e` / `o.name op= e`.
    SetField(Box<E>, String, Option<Op>, Box<E>),
    /// `o[k] = e` / `o[k] op= e`.
    SetIndex(Box<E>, Box<E>, Option<Op>, Box<E>),
    /// `o.name++` …: the step and whether it is a prefix.
    UpdateField(Box<E>, String, f64, bool),
    UpdateIndex(Box<E>, Box<E>, f64, bool),
}

/// An object literal's entry.
#[derive(Clone, Debug)]
enum OProp {
    Field(String, E),
    Computed(E, E),
    Spread(E),
}

/// A function as parsed.
#[derive(Clone, Debug)]
struct FnSyn {
    /// A declaration's or named function expression's name.
    name: Option<String>,
    params: Vec<String>,
    body: Vec<S>,
    /// Arrow functions have no `arguments` (nor `this`) of their own.
    arrow: bool,
    /// `...name`: the arguments after the parameters.
    rest: Option<String>,
}

struct Parser<'a> {
    t: &'a [Token],
    i: usize,
    /// `switch` statements around (`break` leaves the innermost).
    switches: usize,
    /// Loops around (`break` and `continue`).
    loops: usize,
    /// Functions around (`return`).
    functions: usize,
    /// Hidden temporaries made so far (destructuring, `for…of`).
    temps: usize,
}

/// A binding pattern: a name, or an array's elements (holes, defaults) and
/// rest.
enum Pat {
    Name(String),
    Array(Vec<Option<(Pat, Option<E>)>>, Option<Box<Pat>>),
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i).map(|t| &t.tok)
    }

    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Some(Tok::P(q)) if *q == p)
    }

    fn eat(&mut self, p: &str) -> bool {
        let yes = self.is(p);
        if yes {
            self.i += 1;
        }
        yes
    }

    fn expect(&mut self, p: &str) -> Option<()> {
        self.eat(p).then_some(())
    }

    fn keyword(&self, k: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(w)) if w == k)
    }

    /// The end of a statement: `;`, or before `}`, the end or a line break.
    fn end(&mut self) -> Option<()> {
        if self.eat(";") || self.is("}") || self.i == self.t.len() || self.t[self.i].nl {
            return Some(());
        }
        None
    }

    fn stmt(&mut self) -> Option<S> {
        if self.eat(";") {
            return Some(S::Block(Vec::new()));
        }
        if self.eat("{") {
            return Some(S::Block(self.block()?));
        }
        if let Some(d) = self.declaration()? {
            self.end()?;
            return Some(d);
        }
        if self.keyword("switch") {
            self.i += 1;
            self.expect("(")?;
            let d = self.expr()?;
            self.expect(")")?;
            self.expect("{")?;
            self.switches += 1;
            let mut cases = Vec::new();
            while !self.eat("}") {
                let test = if self.keyword("case") {
                    self.i += 1;
                    Some(self.expr()?)
                } else if self.keyword("default") {
                    self.i += 1;
                    None
                } else {
                    return None;
                };
                self.expect(":")?;
                let mut body = Vec::new();
                while !self.keyword("case") && !self.keyword("default") && !self.is("}") {
                    body.push(self.stmt()?);
                }
                cases.push((test, body));
            }
            self.switches -= 1;
            return Some(S::Switch(d, cases));
        }
        if self.keyword("function") {
            self.i += 1;
            let Some(Tok::Ident(name)) = self.peek().cloned() else {
                return None;
            };
            self.i += 1;
            let mut f = self.function(false)?;
            f.name = Some(name.clone());
            return Some(S::Func(name, Box::new(f)));
        }
        if self.keyword("return") {
            self.i += 1;
            if self.functions == 0 {
                return None;
            }
            // `return` then a line break returns `undefined`.
            let value = if self.is(";") || self.is("}") || self.t.get(self.i).is_none_or(|t| t.nl) {
                None
            } else {
                Some(self.expr()?)
            };
            self.end()?;
            return Some(S::Return(value));
        }
        if self.keyword("break") {
            self.i += 1;
            if self.switches + self.loops == 0 {
                return None;
            }
            self.end()?;
            return Some(S::Break);
        }
        if self.keyword("continue") {
            self.i += 1;
            if self.loops == 0 {
                return None;
            }
            self.end()?;
            return Some(S::Continue);
        }
        if self.keyword("while") {
            self.i += 1;
            self.expect("(")?;
            let cond = self.expr()?;
            self.expect(")")?;
            let body = self.loop_body()?;
            return Some(S::Loop {
                init: None,
                cond: Some(cond),
                update: None,
                body,
                test_first: true,
            });
        }
        if self.keyword("do") {
            self.i += 1;
            let body = self.loop_body()?;
            if !self.keyword("while") {
                return None;
            }
            self.i += 1;
            self.expect("(")?;
            let cond = self.expr()?;
            self.expect(")")?;
            // A `;` after `do … while (…)` is optional, even on the same line.
            self.eat(";");
            return Some(S::Loop {
                init: None,
                cond: Some(cond),
                update: None,
                body,
                test_first: false,
            });
        }
        if self.keyword("for") {
            self.i += 1;
            self.expect("(")?;
            if let Some(s) = self.for_of()? {
                return Some(s);
            }
            let init = if self.is(";") {
                None
            } else if let Some(d) = self.declaration()? {
                Some(d)
            } else {
                Some(S::Expr(self.expr()?))
            };
            // `for (… in …)` runs in JavaScript.
            self.expect(";")?;
            let cond = if self.is(";") {
                None
            } else {
                Some(self.expr()?)
            };
            self.expect(";")?;
            let update = if self.is(")") {
                None
            } else {
                Some(self.expr()?)
            };
            self.expect(")")?;
            let body = self.loop_body()?;
            let looped = |init| S::Loop {
                init,
                cond,
                update,
                body,
                test_first: true,
            };
            return Some(looped(init.map(Box::new)));
        }
        if self.keyword("if") {
            self.i += 1;
            self.expect("(")?;
            let cond = self.expr()?;
            self.expect(")")?;
            let then = self.branch()?;
            let other = if self.keyword("else") {
                self.i += 1;
                self.branch()?
            } else {
                Vec::new()
            };
            return Some(S::If(cond, then, other));
        }
        if self.keyword("try") {
            self.i += 1;
            self.expect("{")?;
            let body = self.block()?;
            // `finally` runs in JavaScript.
            if !self.keyword("catch") {
                return None;
            }
            self.i += 1;
            if self.eat("(") {
                let Some(Tok::Ident(w)) = self.peek() else {
                    return None;
                };
                if is_keyword(w) {
                    return None;
                }
                self.i += 1;
                self.expect(")")?;
            }
            self.expect("{")?;
            let handler = self.block()?;
            if self.keyword("finally") {
                return None;
            }
            return Some(S::Try(body, handler));
        }
        if self.keyword("throw") {
            self.i += 1;
            // A line break after `throw` is a syntax error: JavaScript reports it.
            if self.t.get(self.i).is_none_or(|t| t.nl) {
                return None;
            }
            self.expr()?;
            self.end()?;
            return Some(S::Throw);
        }
        if let Some(Tok::Ident(w)) = self.peek()
            && is_keyword(w)
        {
            return None;
        }
        let e = self.expr()?;
        self.end()?;
        Some(S::Expr(e))
    }

    /// `var`, `let` or `const` declarations (without the statement's end);
    /// `Some(None)` when none starts here.
    fn declaration(&mut self) -> Option<Option<S>> {
        let var = self.keyword("var");
        let lexical = (self.keyword("let") || self.keyword("const"))
            && matches!(
                self.t.get(self.i + 1).map(|t| &t.tok),
                Some(Tok::Ident(_) | Tok::P("["))
            );
        if !var && !lexical {
            return Some(None);
        }
        let constant = self.keyword("const");
        self.i += 1;
        let mut decls = Vec::new();
        loop {
            if self.eat("[") {
                let pat = self.pattern()?;
                self.expect("=")?;
                let value = self.assign()?;
                self.lower(pat, value, &mut decls);
            } else {
                let Some(Tok::Ident(name)) = self.peek().cloned() else {
                    return None;
                };
                if is_keyword(&name) || (lexical && reserved(&name)) {
                    return None;
                }
                self.i += 1;
                let init = if self.eat("=") {
                    Some(self.assign()?)
                } else if constant {
                    return None;
                } else {
                    None
                };
                decls.push((name, init));
            }
            if !self.eat(",") {
                break;
            }
        }
        Some(Some(if var {
            S::Var(decls)
        } else {
            S::Let(constant, decls)
        }))
    }

    /// A function's parameters and body, from its `(`; `break` and
    /// `continue` do not reach out of it.
    fn function(&mut self, arrow: bool) -> Option<FnSyn> {
        self.expect("(")?;
        let mut params = Vec::new();
        let mut rest = None;
        // Patterns and defaults: a hidden parameter, bound at the body's start.
        let mut prologue = Vec::new();
        while !self.eat(")") {
            if self.eat("...") {
                let Pat::Name(name) = self.target()? else {
                    return None;
                };
                rest = Some(name);
                self.expect(")")?;
                break;
            }
            let pat = self.target()?;
            let default = if self.eat("=") {
                Some(self.assign()?)
            } else {
                None
            };
            let name = match (pat, default) {
                (Pat::Name(name), None) => name,
                (pat, default) => {
                    let hidden = self.temp();
                    let mut value = E::Ident(hidden.clone());
                    if let Some(d) = default {
                        value = E::IfUndef(Box::new(value), Box::new(d));
                    }
                    let mut decls = Vec::new();
                    self.lower(pat, value, &mut decls);
                    prologue.push(S::Var(decls));
                    hidden
                }
            };
            params.push(name);
            if !self.eat(",") {
                self.expect(")")?;
                break;
            }
        }
        let names = params.iter().chain(&rest);
        if names
            .clone()
            .enumerate()
            .any(|(i, n)| names.clone().skip(i + 1).any(|m| m == n))
        {
            return None;
        }
        if arrow {
            self.expect("=>")?;
        }
        prologue.extend(self.function_body(arrow)?);
        Some(FnSyn {
            name: None,
            params,
            body: prologue,
            arrow,
            rest,
        })
    }

    /// An object literal after its `{`. Getters, setters and generator or
    /// async methods run in JS.
    fn object(&mut self) -> Option<E> {
        let mut props = Vec::new();
        while !self.eat("}") {
            if self.eat("...") {
                props.push(OProp::Spread(self.assign()?));
            } else if self.eat("[") {
                let key = self.assign()?;
                self.expect("]")?;
                self.expect(":")?;
                props.push(OProp::Computed(key, self.assign()?));
            } else {
                let key = match self.peek()?.clone() {
                    Tok::Ident(w) => w,
                    Tok::Str(s) => s,
                    Tok::Num(n) => number_to_string(n),
                    _ => return None,
                };
                self.i += 1;
                if self.eat(":") {
                    props.push(OProp::Field(key, self.assign()?));
                } else if self.is("(") {
                    let mut f = self.function(false)?;
                    f.name = Some(key.clone());
                    props.push(OProp::Field(key, E::Func(Box::new(f))));
                } else if self.is(",") || self.is("}") {
                    // `{a}`: a variable's value.
                    if is_keyword(&key) {
                        return None;
                    }
                    props.push(OProp::Field(key.clone(), E::Ident(key)));
                } else {
                    return None;
                }
            }
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        Some(E::Object(props))
    }

    /// `for (var|let|const x of e)` after its `(`, as a loop over an array's
    /// indices (`Some(None)`: another `for`).
    fn for_of(&mut self) -> Option<Option<S>> {
        let kind = ["var", "let", "const"]
            .into_iter()
            .find(|k| self.keyword(k));
        let at = self.i + usize::from(kind.is_some());
        let of =
            |i: usize| matches!(self.t.get(i).map(|t| &t.tok), Some(Tok::Ident(w)) if w == "of");
        let (Some(kind), Some(Tok::Ident(name)), true) =
            (kind, self.t.get(at).map(|t| &t.tok), of(at + 1))
        else {
            return Some(None);
        };
        if is_keyword(name) || (kind != "var" && reserved(name)) {
            return None;
        }
        let name = name.clone();
        self.i = at + 2;
        let iterated = self.assign()?;
        self.expect(")")?;
        let body = self.loop_body()?;
        let (t, i) = (self.temp(), self.temp());
        let element = E::Index(Box::new(E::Ident(t.clone())), Box::new(E::Ident(i.clone())));
        let binding = vec![(name, Some(element))];
        let mut turn = vec![if kind == "var" {
            S::Var(binding)
        } else {
            S::Let(kind == "const", binding)
        }];
        turn.extend(body);
        let length = E::Member(Box::new(E::Ident(t.clone())), "length".to_owned());
        Some(Some(S::Block(vec![
            S::Let(
                false,
                vec![
                    (t, Some(E::Iter(Box::new(iterated)))),
                    (i.clone(), Some(E::Num(0.0))),
                ],
            ),
            S::Loop {
                init: None,
                cond: Some(E::Cmp(
                    Cmp::Lt,
                    Box::new(E::Ident(i.clone())),
                    Box::new(length),
                )),
                update: Some(E::Update(i, 1.0, false)),
                body: vec![S::Block(turn)],
                test_first: true,
            },
        ])))
    }

    fn temp(&mut self) -> String {
        self.temps += 1;
        format!("\0t{}", self.temps)
    }

    /// A binding target: a name or an array pattern.
    fn target(&mut self) -> Option<Pat> {
        if self.eat("[") {
            return self.pattern();
        }
        let Some(Tok::Ident(name)) = self.peek().cloned() else {
            return None;
        };
        if is_keyword(&name) {
            return None;
        }
        self.i += 1;
        Some(Pat::Name(name))
    }

    /// An array pattern after its `[`.
    fn pattern(&mut self) -> Option<Pat> {
        let mut items = Vec::new();
        let mut rest = None;
        while !self.eat("]") {
            if self.eat(",") {
                items.push(None);
                continue;
            }
            if self.eat("...") {
                rest = Some(Box::new(self.target()?));
                self.expect("]")?;
                break;
            }
            let t = self.target()?;
            let default = if self.eat("=") {
                Some(self.assign()?)
            } else {
                None
            };
            items.push(Some((t, default)));
            if !self.eat(",") {
                self.expect("]")?;
                break;
            }
        }
        Some(Pat::Array(items, rest))
    }

    /// `pat = value` as plain declarations: a hidden temporary holds each
    /// array.
    fn lower(&mut self, pat: Pat, value: E, out: &mut Vec<(String, Option<E>)>) {
        match pat {
            Pat::Name(n) => out.push((n, Some(value))),
            Pat::Array(items, rest) => {
                let t = self.temp();
                out.push((t.clone(), Some(E::Iter(Box::new(value)))));
                let count = items.len();
                for (i, item) in items.into_iter().enumerate() {
                    let Some((p, default)) = item else {
                        continue;
                    };
                    let mut e = E::Elem(Box::new(E::Ident(t.clone())), i);
                    if let Some(d) = default {
                        e = E::IfUndef(Box::new(e), Box::new(d));
                    }
                    self.lower(p, e, out);
                }
                if let Some(r) = rest {
                    self.lower(*r, E::Rest(Box::new(E::Ident(t)), count), out);
                }
            }
        }
    }

    fn function_body(&mut self, arrow: bool) -> Option<Vec<S>> {
        let outer = (self.switches, self.loops);
        (self.switches, self.loops) = (0, 0);
        self.functions += 1;
        let body = if self.eat("{") {
            self.block()
        } else if arrow {
            // A concise body returns its expression.
            self.assign().map(|e| vec![S::Return(Some(e))])
        } else {
            None
        };
        self.functions -= 1;
        (self.switches, self.loops) = outer;
        body
    }

    /// An arrow function starts here: `x =>` or `(…) =>`.
    fn arrow_ahead(&self) -> bool {
        let arrow_at = |i: usize| {
            matches!(
                self.t.get(i),
                Some(Token {
                    tok: Tok::P("=>"),
                    nl: false
                })
            )
        };
        match self.peek() {
            Some(Tok::Ident(w)) => !is_keyword(w) && arrow_at(self.i + 1),
            Some(Tok::P("(")) => {
                let mut depth = 0;
                for (k, t) in self.t[self.i..].iter().enumerate() {
                    match t.tok {
                        Tok::P("(") => depth += 1,
                        Tok::P(")") => {
                            depth -= 1;
                            if depth == 0 {
                                return arrow_at(self.i + k + 1);
                            }
                        }
                        _ => {}
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn loop_body(&mut self) -> Option<Vec<S>> {
        self.loops += 1;
        let body = self.branch();
        self.loops -= 1;
        body
    }

    fn branch(&mut self) -> Option<Vec<S>> {
        let s = self.stmt()?;
        // `if (c) let x = 1;` is a syntax error: JS reports it.
        if matches!(s, S::Let(..)) {
            return None;
        }
        Some(vec![s])
    }

    fn block(&mut self) -> Option<Vec<S>> {
        let mut out = Vec::new();
        while !self.eat("}") {
            out.push(self.stmt()?);
        }
        Some(out)
    }

    /// An expression without the comma operator.
    fn expr(&mut self) -> Option<E> {
        self.assign()
    }

    fn assign(&mut self) -> Option<E> {
        if self.arrow_ahead() {
            if let Some(Tok::Ident(name)) = self.peek().cloned() {
                self.i += 2;
                return Some(E::Func(Box::new(FnSyn {
                    name: None,
                    params: vec![name],
                    body: self.function_body(true)?,
                    arrow: true,
                    rest: None,
                })));
            }
            return Some(E::Func(Box::new(self.function(true)?)));
        }
        let lhs = self.cond()?;
        if let E::Arr(items) = &lhs
            && self.is("=")
        {
            // `[a, b] = e`: the value is `e`'s.
            let pat = assign_pattern(items.clone())?;
            self.i += 1;
            let value = self.assign()?;
            let mut decls = Vec::new();
            self.lower(pat, value, &mut decls);
            let first = decls.first()?.0.clone();
            let mut seq: Vec<E> = decls
                .into_iter()
                .map(|(n, e)| Some(E::Assign(n, Box::new(e?))))
                .collect::<Option<_>>()?;
            seq.push(E::Ident(first));
            return Some(E::Seq(seq));
        }
        let op = match self.peek() {
            Some(Tok::P("=")) => None,
            Some(Tok::P("+=")) => Some(Op::Add),
            Some(Tok::P("-=")) => Some(Op::Sub),
            Some(Tok::P("*=")) => Some(Op::Mul),
            Some(Tok::P("/=")) => Some(Op::Div),
            Some(Tok::P("%=")) => Some(Op::Rem),
            _ => return Some(lhs),
        };
        self.i += 1;
        let rhs = Box::new(self.assign()?);
        Some(match lhs {
            E::Ident(name) => {
                let rhs = match op {
                    None => rhs,
                    Some(op) => Box::new(E::Bin(op, Box::new(E::Ident(name.clone())), rhs)),
                };
                E::Assign(name, rhs)
            }
            E::Member(obj, name) => E::SetField(obj, name, op, rhs),
            E::Index(obj, index) => E::SetIndex(obj, index, op, rhs),
            _ => return None,
        })
    }

    fn cond(&mut self) -> Option<E> {
        let c = self.or()?;
        if !self.eat("?") {
            return Some(c);
        }
        let a = self.assign()?;
        self.expect(":")?;
        let b = self.assign()?;
        Some(E::Cond(Box::new(c), Box::new(a), Box::new(b)))
    }

    fn or(&mut self) -> Option<E> {
        let mut lhs = self.and()?;
        while self.eat("||") {
            lhs = E::Logic(false, Box::new(lhs), Box::new(self.and()?));
        }
        Some(lhs)
    }

    fn and(&mut self) -> Option<E> {
        let mut lhs = self.equality()?;
        while self.eat("&&") {
            lhs = E::Logic(true, Box::new(lhs), Box::new(self.equality()?));
        }
        Some(lhs)
    }

    fn equality(&mut self) -> Option<E> {
        let mut lhs = self.relational()?;
        loop {
            let op = match self.peek() {
                Some(Tok::P("==")) => Cmp::Eq,
                Some(Tok::P("!=")) => Cmp::Ne,
                Some(Tok::P("===")) => Cmp::StrictEq,
                Some(Tok::P("!==")) => Cmp::StrictNe,
                _ => return Some(lhs),
            };
            self.i += 1;
            lhs = E::Cmp(op, Box::new(lhs), Box::new(self.relational()?));
        }
    }

    fn relational(&mut self) -> Option<E> {
        let mut lhs = self.additive()?;
        loop {
            let op = match self.peek() {
                Some(Tok::P("<")) => Cmp::Lt,
                Some(Tok::P("<=")) => Cmp::Le,
                Some(Tok::P(">")) => Cmp::Gt,
                Some(Tok::P(">=")) => Cmp::Ge,
                _ => return Some(lhs),
            };
            self.i += 1;
            lhs = E::Cmp(op, Box::new(lhs), Box::new(self.additive()?));
        }
    }

    fn additive(&mut self) -> Option<E> {
        let mut lhs = self.term()?;
        loop {
            let op = if self.eat("+") {
                Op::Add
            } else if self.eat("-") {
                Op::Sub
            } else {
                return Some(lhs);
            };
            lhs = E::Bin(op, Box::new(lhs), Box::new(self.term()?));
        }
    }

    fn term(&mut self) -> Option<E> {
        let mut lhs = self.unary()?;
        loop {
            let op = if self.eat("*") {
                Op::Mul
            } else if self.eat("/") {
                Op::Div
            } else if self.eat("%") {
                Op::Rem
            } else {
                return Some(lhs);
            };
            lhs = E::Bin(op, Box::new(lhs), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Option<E> {
        if self.eat("-") {
            return Some(E::Neg(Box::new(self.unary()?)));
        }
        if self.eat("+") {
            // `+x` converts to a number; only numbers stay as they are.
            return match self.unary()? {
                e @ E::Num(_) => Some(e),
                _ => None,
            };
        }
        if self.eat("!") {
            return Some(E::Not(Box::new(self.unary()?)));
        }
        for (p, by) in [("++", 1.0), ("--", -1.0)] {
            if self.eat(p) {
                return update(self.unary()?, by, true);
            }
        }
        let e = self.postfix()?;
        // `a\n++b` is `a; ++b`.
        if self.t.get(self.i).is_some_and(|t| !t.nl) {
            for (p, by) in [("++", 1.0), ("--", -1.0)] {
                if self.eat(p) {
                    return update(e, by, false);
                }
            }
        }
        Some(e)
    }

    fn postfix(&mut self) -> Option<E> {
        let mut e = self.primary()?;
        loop {
            if self.eat(".") {
                let Some(Tok::Ident(name)) = self.peek().cloned() else {
                    return None;
                };
                self.i += 1;
                e = E::Member(Box::new(e), name);
            } else if self.eat("[") {
                let index = self.expr()?;
                self.expect("]")?;
                e = E::Index(Box::new(e), Box::new(index));
            } else if self.eat("(") {
                e = E::Call(Box::new(e), self.list(")")?);
            } else {
                return Some(e);
            }
        }
    }

    fn list(&mut self, close: &str) -> Option<Vec<E>> {
        let mut items = Vec::new();
        if self.eat(close) {
            return Some(items);
        }
        loop {
            if self.eat("...") {
                items.push(E::Spread(Box::new(self.assign()?)));
            } else {
                items.push(self.assign()?);
            }
            if self.eat(close) {
                return Some(items);
            }
            self.expect(",")?;
        }
    }

    fn primary(&mut self) -> Option<E> {
        let tok = self.peek()?.clone();
        self.i += 1;
        match tok {
            Tok::Num(n) => Some(E::Num(n)),
            Tok::Str(s) => Some(E::Str(s)),
            Tok::P("(") => {
                let e = self.expr()?;
                self.expect(")")?;
                Some(e)
            }
            Tok::P("[") => Some(E::Arr(self.list("]")?)),
            Tok::Ident(w) if w == "function" => {
                let name = match self.peek() {
                    Some(Tok::Ident(n)) if !is_keyword(n) => {
                        let n = n.clone();
                        self.i += 1;
                        Some(n)
                    }
                    _ => None,
                };
                let mut f = self.function(false)?;
                f.name = name;
                Some(E::Func(Box::new(f)))
            }
            Tok::P("{") => self.object(),
            Tok::Ident(w) if w == "null" => Some(E::Null),
            Tok::Ident(w) if w == "undefined" => Some(E::Undefined),
            Tok::Ident(w) if w == "NaN" => Some(E::Num(f64::NAN)),
            Tok::Ident(w) if w == "Infinity" => Some(E::Num(f64::INFINITY)),
            Tok::Ident(w) if w == "true" => Some(E::Bool(true)),
            Tok::Ident(w) if w == "false" => Some(E::Bool(false)),
            Tok::Ident(w) if is_keyword(&w) => None,
            Tok::Ident(w) => Some(E::Ident(w)),
            _ => None,
        }
    }
}

/// The methods that change an array in place.
const MUTATORS: &[(&str, MutFn)] = &[
    ("push", MutFn::Push),
    ("pop", MutFn::Pop),
    ("shift", MutFn::Shift),
    ("unshift", MutFn::Unshift),
    ("splice", MutFn::Splice),
    ("sort", MutFn::Sort),
    ("reverse", MutFn::Reverse),
    ("fill", MutFn::Fill),
];

/// Variables holding arrays the script changes in place (`a.push(…)`,
/// `a[i] = …`, `a.length = …`), and the functions' parameter names. Such a
/// variable holds a shared list; it may only be given a new array or
/// another such variable's (anything else could be a second name for an
/// array the change must show through: JS runs it).
#[derive(Default)]
struct ArrayVars {
    changed: std::collections::HashSet<String>,
    params: std::collections::HashSet<String>,
    /// `a = b` between variables: when `a` is changed, `b` holds a list too
    /// (the two share it).
    aliases: Vec<(String, String)>,
}

impl ArrayVars {
    fn of(stmts: &[S]) -> Self {
        let mut a = ArrayVars::default();
        stmts.iter().for_each(|s| a.stmt(s));
        while let Some(source) = a
            .aliases
            .iter()
            .find(|(t, s)| a.changed.contains(t) && !a.changed.contains(s))
            .map(|(_, s)| s.clone())
        {
            a.changed.insert(source);
        }
        a
    }

    fn given(&mut self, name: &str, e: &E) {
        if let E::Ident(source) = e {
            self.aliases.push((name.to_owned(), source.clone()));
        }
    }

    fn stmt(&mut self, s: &S) {
        match s {
            S::Var(decls) | S::Let(_, decls) => {
                for (name, e) in decls {
                    if let Some(e) = e {
                        self.given(name, e);
                        self.expr(e);
                    }
                }
            }
            S::Expr(e) | S::Return(Some(e)) => self.expr(e),
            S::If(c, a, b) => {
                self.expr(c);
                a.iter().chain(b).for_each(|s| self.stmt(s));
            }
            S::Block(b) => b.iter().for_each(|s| self.stmt(s)),
            S::Try(a, b) => a.iter().chain(b).for_each(|s| self.stmt(s)),
            S::Switch(d, cases) => {
                self.expr(d);
                for (t, body) in cases {
                    t.iter().for_each(|e| self.expr(e));
                    body.iter().for_each(|s| self.stmt(s));
                }
            }
            S::Func(_, f) => self.function(f),
            S::Loop {
                init,
                cond,
                update,
                body,
                ..
            } => {
                init.iter().for_each(|s| self.stmt(s));
                cond.iter().chain(update).for_each(|e| self.expr(e));
                body.iter().for_each(|s| self.stmt(s));
            }
            S::Return(None) | S::Break | S::Throw | S::Continue => {}
        }
    }

    fn function(&mut self, f: &FnSyn) {
        self.params.extend(f.params.iter().chain(&f.rest).cloned());
        f.body.iter().for_each(|s| self.stmt(s));
    }

    fn changes(&mut self, target: &E) {
        if let E::Ident(name) = target {
            self.changed.insert(name.clone());
        }
    }

    fn expr(&mut self, e: &E) {
        match e {
            E::Call(callee, args) => {
                if let E::Member(obj, m) = &**callee
                    && MUTATORS.iter().any(|(n, _)| n == m)
                {
                    self.changes(obj);
                }
                self.expr(callee);
                args.iter().for_each(|a| self.expr(a));
            }
            E::SetIndex(o, k, _, v) => {
                self.changes(o);
                [o, k, v].into_iter().for_each(|e| self.expr(e));
            }
            E::UpdateIndex(o, k, ..) => {
                self.changes(o);
                self.expr(o);
                self.expr(k);
            }
            E::SetField(o, name, _, v) => {
                if name == "length" {
                    self.changes(o);
                }
                self.expr(o);
                self.expr(v);
            }
            E::Func(f) => self.function(f),
            E::Assign(name, a) => {
                self.given(name, a);
                self.expr(a);
            }
            E::Iter(a)
            | E::Elem(a, _)
            | E::Rest(a, _)
            | E::Spread(a)
            | E::Neg(a)
            | E::Not(a)
            | E::Member(a, _)
            | E::UpdateField(a, ..) => self.expr(a),
            E::IfUndef(a, b)
            | E::Bin(_, a, b)
            | E::Cmp(_, a, b)
            | E::Logic(_, a, b)
            | E::Index(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            E::Cond(c, a, b) => [c, a, b].into_iter().for_each(|e| self.expr(e)),
            E::Seq(items) | E::Arr(items) => items.iter().for_each(|e| self.expr(e)),
            E::Object(props) => {
                for p in props {
                    match p {
                        OProp::Field(_, e) | OProp::Spread(e) => self.expr(e),
                        OProp::Computed(k, e) => {
                            self.expr(k);
                            self.expr(e);
                        }
                    }
                }
            }
            E::Num(_)
            | E::Str(_)
            | E::Bool(_)
            | E::Ident(_)
            | E::Update(..)
            | E::Null
            | E::Undefined => {}
        }
    }

    /// Whether a value given to a changed array's variable is safe: a new
    /// array or object (or no array), or another changed array's variable.
    fn fresh(&self, e: &E) -> bool {
        match e {
            E::Arr(_)
            | E::Object(_)
            | E::Num(_)
            | E::Str(_)
            | E::Bool(_)
            | E::Null
            | E::Undefined => true,
            E::Ident(n) => n == "value" || (self.changed.contains(n) && !self.params.contains(n)),
            E::Member(_, m) => m == "value",
            E::Call(callee, _) => matches!(
                &**callee,
                E::Member(_, m) if matches!(m.as_str(), "map" | "filter" | "slice" | "concat" | "split")
            ),
            E::Cond(_, a, b) => self.fresh(a) && self.fresh(b),
            _ => false,
        }
    }
}

/// `++x`, `o.a--`, `o[k]++` …
fn update(target: E, by: f64, prefix: bool) -> Option<E> {
    Some(match target {
        E::Ident(name) => E::Update(name, by, prefix),
        E::Member(obj, name) => E::UpdateField(obj, name, by, prefix),
        E::Index(obj, index) => E::UpdateIndex(obj, index, by, prefix),
        _ => return None,
    })
}

/// An array literal on the left of `=` as a pattern: names, nested arrays,
/// defaults and a rest.
fn assign_pattern(items: Vec<E>) -> Option<Pat> {
    let n = items.len();
    let mut out = Vec::new();
    let mut rest = None;
    for (i, item) in items.into_iter().enumerate() {
        let target = |e: E| match e {
            E::Ident(name) => Some(Pat::Name(name)),
            E::Arr(inner) => assign_pattern(inner),
            _ => None,
        };
        match item {
            E::Spread(t) if i + 1 == n => rest = Some(Box::new(target(*t)?)),
            // `[a += 1] = …` is a syntax error (a compound assignment reads
            // `a = a + 1` here): JS reports it.
            E::Assign(name, d) if !matches!(&*d, E::Bin(_, l, _) if matches!(&**l, E::Ident(n) if *n == name)) => {
                out.push(Some((Pat::Name(name), Some(*d))))
            }
            e => out.push(Some((target(e)?, None))),
        }
    }
    Some(Pat::Array(out, rest))
}

/// Reserved words and literals the compiler does not take.
fn is_keyword(w: &str) -> bool {
    matches!(
        w,
        "var"
            | "if"
            | "else"
            | "for"
            | "while"
            | "do"
            | "function"
            | "return"
            | "new"
            | "this"
            | "null"
            | "undefined"
            | "typeof"
            | "instanceof"
            | "in"
            | "delete"
            | "void"
            | "switch"
            | "case"
            | "break"
            | "continue"
            | "try"
            | "catch"
            | "finally"
            | "throw"
            | "let"
            | "const"
            | "class"
            | "with"
            | "default"
            | "NaN"
            | "Infinity"
    )
}

// ---------------------------------------------------------------------------
// Name resolution
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Resolver<'o> {
    /// Local variables (declared or assigned), by slot; a block's `let` and
    /// `const` take slots too, under names no lookup matches.
    names: Vec<String>,
    /// Names declared with `var` (a `let` of one is a syntax error).
    vars: Vec<String>,
    /// The `let` / `const` bindings of the blocks being resolved, innermost
    /// last.
    blocks: Vec<Vec<Binding>>,
    reads_others: bool,
    /// The function around this one (`None`: the script).
    outer: Option<&'o mut dyn Outer>,
    /// Slots inner functions captured.
    captured: Vec<usize>,
    /// Variables of the functions around, captured: name and source.
    ups: Vec<(String, UpSrc)>,
    hoisted: Vec<(usize, Arc<FuncDef>)>,
    params: usize,
    /// A function with its own `arguments` (not an arrow, not the script).
    has_arguments: bool,
    arguments: Option<usize>,
    /// A parameter is assigned (with `arguments`, they alias: JS runs it).
    assigns_param: bool,
    own_name: Option<usize>,
    /// Compound statements around: a function declaration in one runs in JS.
    nesting: usize,
    arrays: Rc<ArrayVars>,
}

/// The functions around a function being resolved, as it sees them.
trait Outer {
    /// `name`'s variable, captured for an inner function (`write`: it
    /// assigns it), and whether it is a `const`.
    fn capture(&mut self, name: &str, write: bool) -> Option<(UpSrc, bool)>;
    fn has(&self, name: &str) -> bool;
    /// The script's variable for a name an inner function assigns without
    /// declaring it.
    fn global(&mut self, name: &str) -> UpSrc;
}

impl Outer for Resolver<'_> {
    fn capture(&mut self, name: &str, write: bool) -> Option<(UpSrc, bool)> {
        if let Some((slot, constant)) = self.binding(name).map(|b| (b.slot, b.constant)) {
            self.capture_slot(slot);
            return Some((UpSrc::Local(slot), constant));
        }
        if name == "arguments" && self.has_arguments {
            if write {
                return None;
            }
            let slot = self.arguments_slot();
            self.capture_slot(slot);
            return Some((UpSrc::Local(slot), false));
        }
        if let Some(slot) = self.names.iter().position(|n| n == name) {
            if write && Some(slot) == self.own_name {
                return None;
            }
            self.assigns_param |= write && slot < self.params;
            self.capture_slot(slot);
            return Some((UpSrc::Local(slot), false));
        }
        let (src, constant) = self.outer.as_deref_mut()?.capture(name, write)?;
        Some((UpSrc::Up(self.up(name, src)), constant))
    }

    fn has(&self, name: &str) -> bool {
        self.binding(name).is_some()
            || self.names.iter().any(|n| n == name)
            || (name == "arguments" && self.has_arguments)
            || self.outer.as_deref().is_some_and(|o| o.has(name))
    }

    fn global(&mut self, name: &str) -> UpSrc {
        match self.outer.as_deref_mut() {
            Some(outer) => {
                let src = outer.global(name);
                UpSrc::Up(self.up(name, src))
            }
            None => {
                let slot = self.slot(name);
                self.capture_slot(slot);
                UpSrc::Local(slot)
            }
        }
    }
}

/// A `let` or `const`.
struct Binding {
    name: String,
    slot: usize,
    constant: bool,
    /// Its declaration has run: before, it is in its temporal dead zone (a
    /// read is a ReferenceError: JS reports it).
    ready: bool,
}

impl Resolver<'_> {
    fn capture_slot(&mut self, slot: usize) {
        if !self.captured.contains(&slot) {
            self.captured.push(slot);
        }
    }

    /// The index of a captured variable of the functions around.
    fn up(&mut self, name: &str, src: UpSrc) -> usize {
        match self.ups.iter().position(|(_, s)| *s == src) {
            Some(i) => i,
            None => {
                self.ups.push((name.to_owned(), src));
                self.ups.len() - 1
            }
        }
    }

    fn arguments_slot(&mut self) -> usize {
        match self.arguments {
            Some(slot) => slot,
            None => {
                self.names.push("\0arguments".to_owned());
                let slot = self.names.len() - 1;
                self.arguments = Some(slot);
                slot
            }
        }
    }

    /// The captured slots (cells at the start: `true` for a `let`).
    fn cells(&self) -> Vec<(usize, bool)> {
        self.captured
            .iter()
            .map(|&s| {
                (
                    s,
                    self.names[s].starts_with('\0') && Some(s) != self.arguments,
                )
            })
            .collect()
    }

    /// A function's code; `expression`: a function expression, whose name
    /// is its own inside it.
    fn function(&mut self, f: FnSyn, expression: bool) -> Option<Arc<FuncDef>> {
        let mut c = Resolver {
            arrays: self.arrays.clone(),
            outer: Some(self as &mut dyn Outer),
            has_arguments: !f.arrow,
            params: f.params.len(),
            ..Resolver::default()
        };
        for p in &f.params {
            c.slot(p);
        }
        let rest = f.rest.as_ref().map(|r| c.slot(r));
        for s in &f.body {
            c.declare(s);
        }
        if expression
            && let Some(name) = &f.name
            && !c.names.contains(name)
        {
            c.own_name = Some(c.slot(name));
        }
        if c.names.iter().any(|n| reserved(n)) {
            return None;
        }
        let (body, _) = c.scoped(f.body)?;
        if c.arguments.is_some() && c.assigns_param {
            return None;
        }
        let def = FuncDef {
            params: c.params,
            slots: c.names.len(),
            cells: c.cells(),
            ups: c.ups.iter().map(|(_, s)| *s).collect(),
            hoisted: std::mem::take(&mut c.hoisted),
            body,
            arguments: c.arguments,
            own_name: c.own_name,
            rest,
        };
        let reads_others = c.reads_others;
        drop(c);
        self.reads_others |= reads_others;
        Some(Arc::new(def))
    }

    /// The variable an assignment (`create`) or update writes; an undeclared
    /// name assigned becomes the script's variable.
    fn target(&mut self, name: &str, create: bool) -> Option<Var> {
        if let Some(b) = self.binding(name) {
            if !b.ready || b.constant {
                return None;
            }
            return Some(Var::Local(b.slot));
        }
        if name == "arguments" && self.has_arguments {
            return None;
        }
        // A destructuring assignment's hidden temporary.
        if name.starts_with('\0') {
            return Some(Var::Local(self.slot(name)));
        }
        if let Some(slot) = self.names.iter().position(|n| n == name) {
            if Some(slot) == self.own_name {
                return None;
            }
            self.assigns_param |= slot < self.params;
            return Some(Var::Local(slot));
        }
        let Some(outer) = self.outer.as_deref_mut() else {
            return create.then(|| Var::Local(self.slot(name)));
        };
        let src = match outer.capture(name, true) {
            Some((_, true)) => return None,
            Some((src, false)) => src,
            None if create => outer.global(name),
            None => return None,
        };
        Some(Var::Up(self.up(name, src)))
    }

    fn slot(&mut self, name: &str) -> usize {
        match self.names.iter().position(|n| n == name) {
            Some(i) => i,
            None => {
                self.names.push(name.to_owned());
                self.names.len() - 1
            }
        }
    }

    /// Every declared and assigned name gets its slot first (`var` hoists).
    fn declare(&mut self, s: &S) {
        match s {
            S::Var(decls) => {
                for (name, init) in decls {
                    self.slot(name);
                    self.vars.push(name.clone());
                    if let Some(e) = init {
                        self.declare_expr(e);
                    }
                }
            }
            S::Let(_, decls) => decls
                .iter()
                .filter_map(|(_, init)| init.as_ref())
                .for_each(|e| self.declare_expr(e)),
            S::Expr(e) => self.declare_expr(e),
            S::If(c, a, b) => {
                self.declare_expr(c);
                a.iter().chain(b).for_each(|s| self.declare(s));
            }
            S::Block(b) => b.iter().for_each(|s| self.declare(s)),
            S::Switch(d, cases) => {
                self.declare_expr(d);
                for (test, body) in cases {
                    if let Some(t) = test {
                        self.declare_expr(t);
                    }
                    body.iter().for_each(|s| self.declare(s));
                }
            }
            // The handler's `var`s are the function's too.
            S::Try(body, handler) => body.iter().chain(handler).for_each(|s| self.declare(s)),
            S::Loop {
                init,
                cond,
                update,
                body,
                ..
            } => {
                if let Some(i) = init {
                    self.declare(i);
                }
                cond.iter().chain(update).for_each(|e| self.declare_expr(e));
                body.iter().for_each(|s| self.declare(s));
            }
            S::Func(name, _) => {
                self.slot(name);
                self.vars.push(name.clone());
            }
            S::Return(e) => e.iter().for_each(|e| self.declare_expr(e)),
            S::Break | S::Throw | S::Continue => {}
        }
    }

    fn declare_expr(&mut self, e: &E) {
        match e {
            E::Assign(name, rhs) => {
                // The script's undeclared names are its variables; a
                // function's are found when it is resolved.
                if self.outer.is_none() {
                    self.slot(name);
                }
                self.declare_expr(rhs);
            }
            E::Call(callee, args) => {
                self.declare_expr(callee);
                args.iter().for_each(|i| self.declare_expr(i));
            }
            E::Arr(items) | E::Seq(items) => items.iter().for_each(|i| self.declare_expr(i)),
            E::Object(props) => {
                for p in props {
                    match p {
                        OProp::Field(_, e) | OProp::Spread(e) => self.declare_expr(e),
                        OProp::Computed(k, e) => {
                            self.declare_expr(k);
                            self.declare_expr(e);
                        }
                    }
                }
            }
            E::SetField(o, _, _, e) => {
                self.declare_expr(o);
                self.declare_expr(e);
            }
            E::SetIndex(o, k, _, e) => {
                self.declare_expr(o);
                self.declare_expr(k);
                self.declare_expr(e);
            }
            E::UpdateField(o, ..) => self.declare_expr(o),
            E::UpdateIndex(o, k, ..) => {
                self.declare_expr(o);
                self.declare_expr(k);
            }
            E::Iter(a) | E::Elem(a, _) | E::Rest(a, _) | E::Spread(a) => self.declare_expr(a),
            E::IfUndef(a, b) => {
                self.declare_expr(a);
                self.declare_expr(b);
            }
            E::Neg(a) | E::Not(a) | E::Member(a, _) => self.declare_expr(a),
            E::Bin(_, a, b) | E::Cmp(_, a, b) | E::Logic(_, a, b) | E::Index(a, b) => {
                self.declare_expr(a);
                self.declare_expr(b);
            }
            E::Cond(c, a, b) => {
                self.declare_expr(c);
                self.declare_expr(a);
                self.declare_expr(b);
            }
            // An update of an undeclared name is JS's ReferenceError; a
            // function has its own scope.
            E::Num(_)
            | E::Str(_)
            | E::Bool(_)
            | E::Ident(_)
            | E::Update(..)
            | E::Func(_)
            | E::Null
            | E::Undefined => {}
        }
    }

    /// The binding `name` reads in the blocks being resolved.
    fn binding(&self, name: &str) -> Option<&Binding> {
        self.blocks
            .iter()
            .rev()
            .find_map(|scope| scope.iter().find(|b| b.name == name))
    }

    /// Whether `name` is the expression's own variable (shadowing AE's names).
    fn local(&self, name: &str) -> bool {
        self.has(name)
    }

    /// Opens a block scope for the `let` and `const` of `stmts` (they exist
    /// from its start); their slots.
    fn open(&mut self, stmts: &[S]) -> Option<Vec<usize>> {
        let mut scope: Vec<Binding> = Vec::new();
        for (constant, name) in stmts.iter().flat_map(|s| match s {
            S::Let(constant, decls) => decls.iter().map(|(n, _)| (*constant, n)).collect(),
            _ => Vec::new(),
        }) {
            if self.vars.contains(name) || scope.iter().any(|b| b.name == *name) {
                return None;
            }
            scope.push(Binding {
                name: name.clone(),
                slot: self.names.len(),
                constant,
                ready: false,
            });
            self.names.push(format!("\0{name}"));
        }
        let slots = scope.iter().map(|b| b.slot).collect();
        self.blocks.push(scope);
        Some(slots)
    }

    /// Statements of a block, and its `let`s that inner functions captured.
    fn scoped(&mut self, stmts: Vec<S>) -> Option<(Vec<Stmt>, Vec<usize>)> {
        let slots = self.open(&stmts)?;
        let out = self.stmts(stmts);
        self.blocks.pop();
        Some((out?, self.captured_of(&slots)))
    }

    fn captured_of(&self, slots: &[usize]) -> Vec<usize> {
        slots
            .iter()
            .copied()
            .filter(|s| self.captured.contains(s))
            .collect()
    }

    fn stmt(&mut self, s: S) -> Option<Stmt> {
        let compound = matches!(
            s,
            S::If(..) | S::Block(_) | S::Switch(..) | S::Try(..) | S::Loop { .. }
        );
        self.nesting += usize::from(compound);
        let out = self.stmt_inner(s);
        self.nesting -= usize::from(compound);
        out
    }

    fn stmt_inner(&mut self, s: S) -> Option<Stmt> {
        Some(match s {
            S::Let(_, decls) => Stmt::Var(
                decls
                    .into_iter()
                    .map(|(name, init)| {
                        let init = match init {
                            Some(e) => self.value_for(&name, e)?,
                            None => Expr::Undefined,
                        };
                        let b = self
                            .blocks
                            .last_mut()?
                            .iter_mut()
                            .find(|b| b.name == name)?;
                        b.ready = true;
                        Some((b.slot, Some(init)))
                    })
                    .collect::<Option<_>>()?,
            ),
            S::Var(decls) => Stmt::Var(
                decls
                    .into_iter()
                    .map(|(name, init)| {
                        let slot = self.slot(&name);
                        let init = match init {
                            Some(e) => Some(self.value_for(&name, e)?),
                            None => None,
                        };
                        Some((slot, init))
                    })
                    .collect::<Option<_>>()?,
            ),
            S::Expr(e) => Stmt::Expr(self.expr(e)?),
            S::If(c, a, b) => Stmt::If(self.expr(c)?, self.stmts(a)?, self.stmts(b)?),
            S::Block(b) => {
                let (b, fresh) = self.scoped(b)?;
                Stmt::Block(b, fresh)
            }
            S::Try(body, _) => {
                let (b, fresh) = self.scoped(body)?;
                Stmt::Block(b, fresh)
            }
            // Declarations in blocks have their own rules (Annex B): JS.
            S::Func(name, f) if self.nesting == 0 => {
                let def = self.function(*f, false)?;
                let slot = self.names.iter().position(|n| *n == name)?;
                self.hoisted.push((slot, def));
                Stmt::Block(Vec::new(), Vec::new())
            }
            S::Func(..) => return None,
            S::Return(e) => Stmt::Return(match e {
                Some(e) => Some(self.expr(e)?),
                None => None,
            }),
            S::Throw => Stmt::Throw,
            S::Switch(d, cases) => {
                let d = self.expr(d)?;
                // The cases share one block: its `let`s are in their dead
                // zone until their case declares them.
                let lets: Vec<S> = cases
                    .iter()
                    .flat_map(|(_, body)| body.iter().filter(|s| matches!(s, S::Let(..))))
                    .cloned()
                    .collect();
                let slots = self.open(&lets)?;
                let cases = cases
                    .into_iter()
                    .map(|(test, body)| {
                        let test = match test {
                            Some(t) => Some(self.expr(t)?),
                            None => None,
                        };
                        Some((test, self.stmts(body)?))
                    })
                    .collect::<Option<_>>();
                self.blocks.pop();
                let lets = slots
                    .iter()
                    .map(|&s| (s, self.captured.contains(&s)))
                    .collect();
                Stmt::Switch(d, cases?, lets)
            }
            S::Break => Stmt::Break,
            S::Continue => Stmt::Continue,
            S::Loop {
                init,
                cond,
                update,
                body,
                test_first,
            } => {
                // A `let` of the head is the loop's (a scope around it).
                let head = match init.as_deref() {
                    Some(d @ S::Let(..)) => Some(self.open(std::slice::from_ref(d))?),
                    _ => None,
                };
                let looped = self.resolve_loop(init, cond, update, body, test_first);
                let Some(slots) = head else {
                    return looped;
                };
                self.blocks.pop();
                let Stmt::Loop {
                    init,
                    cond,
                    update,
                    body,
                    test_first,
                    ..
                } = looped?
                else {
                    return None;
                };
                let per_turn = self.captured_of(&slots);
                Stmt::Block(
                    vec![Stmt::Loop {
                        init,
                        cond,
                        update,
                        body,
                        test_first,
                        per_turn: per_turn.clone(),
                    }],
                    per_turn,
                )
            }
        })
    }

    fn resolve_loop(
        &mut self,
        init: Option<Box<S>>,
        cond: Option<E>,
        update: Option<E>,
        body: Vec<S>,
        test_first: bool,
    ) -> Option<Stmt> {
        Some(Stmt::Loop {
            init: match init.map(|i| *i) {
                None => None,
                Some(S::Expr(e)) => Some(Box::new(Stmt::Eval(self.expr(e)?))),
                Some(s) => Some(Box::new(self.stmt_inner(s)?)),
            },
            cond: match cond {
                Some(c) => Some(self.expr(c)?),
                None => None,
            },
            update: match update {
                Some(u) => Some(self.expr(u)?),
                None => None,
            },
            body: self.stmts(body)?,
            test_first,
            per_turn: Vec::new(),
        })
    }

    /// A value given to variable `name`: a changed array's variable gets a
    /// list of its own.
    fn value_for(&mut self, name: &str, e: E) -> Option<Expr> {
        if !self.arrays.changed.contains(name) {
            return self.expr(e);
        }
        if !self.arrays.fresh(&e) {
            return None;
        }
        Some(Expr::ToList(Box::new(self.expr(e)?)))
    }

    fn stmts(&mut self, s: Vec<S>) -> Option<Vec<Stmt>> {
        s.into_iter().map(|s| self.stmt(s)).collect()
    }

    fn exprs(&mut self, e: Vec<E>) -> Option<Vec<Expr>> {
        e.into_iter().map(|e| self.expr(e)).collect()
    }

    fn boxed(&mut self, e: E) -> Option<Box<Expr>> {
        self.expr(e).map(Box::new)
    }

    fn expr(&mut self, e: E) -> Option<Expr> {
        Some(match e {
            E::Num(n) => Expr::Num(n),
            E::Str(s) => Expr::Str(Arc::from(s)),
            E::Bool(b) => Expr::Bool(b),
            E::Ident(name) => self.ident(&name)?,
            E::Assign(name, rhs) => {
                let rhs = Box::new(self.value_for(&name, *rhs)?);
                Expr::Assign(self.target(&name, true)?, rhs)
            }
            E::Update(name, by, prefix) => Expr::Update(self.target(&name, false)?, by, prefix),
            E::Func(f) => Expr::Func(self.function(*f, true)?),
            E::Iter(a) => Expr::Iter(self.boxed(*a)?),
            E::Elem(a, i) => Expr::Elem(self.boxed(*a)?, i),
            E::Rest(a, i) => Expr::Rest(self.boxed(*a)?, i),
            E::IfUndef(a, b) => Expr::IfUndef(self.boxed(*a)?, self.boxed(*b)?),
            E::Seq(items) => Expr::Seq(self.exprs(items)?),
            E::Spread(a) => Expr::Spread(self.boxed(*a)?),
            E::Null => Expr::Null,
            E::Undefined => Expr::Undefined,
            E::Object(props) => Expr::Object(
                props
                    .into_iter()
                    .map(|p| {
                        Some(match p {
                            OProp::Field(k, e) => (OKey::Name(Arc::from(k)), self.expr(e)?),
                            OProp::Computed(k, e) => (OKey::Computed(self.expr(k)?), self.expr(e)?),
                            OProp::Spread(e) => (OKey::Spread, self.expr(e)?),
                        })
                    })
                    .collect::<Option<_>>()?,
            ),
            E::SetField(o, name, op, e) => {
                Expr::SetField(self.boxed(*o)?, Arc::from(name), op, self.boxed(*e)?)
            }
            E::SetIndex(o, k, op, e) => {
                Expr::SetIndex(self.boxed(*o)?, self.boxed(*k)?, op, self.boxed(*e)?)
            }
            E::UpdateField(o, name, by, prefix) => {
                Expr::UpdateField(self.boxed(*o)?, Arc::from(name), by, prefix)
            }
            E::UpdateIndex(o, k, by, prefix) => {
                Expr::UpdateIndex(self.boxed(*o)?, self.boxed(*k)?, by, prefix)
            }
            E::Arr(items) => Expr::Arr(self.exprs(items)?),
            E::Neg(a) => Expr::Neg(self.boxed(*a)?),
            E::Not(a) => Expr::Not(self.boxed(*a)?),
            E::Bin(op, a, b) => Expr::Bin(op, self.boxed(*a)?, self.boxed(*b)?),
            E::Cmp(op, a, b) => Expr::Cmp(op, self.boxed(*a)?, self.boxed(*b)?),
            E::Logic(and, a, b) => Expr::Logic(and, self.boxed(*a)?, self.boxed(*b)?),
            E::Cond(c, a, b) => Expr::Cond(self.boxed(*c)?, self.boxed(*a)?, self.boxed(*b)?),
            E::Index(a, i) => Expr::Index(self.boxed(*a)?, self.boxed(*i)?),
            E::Member(obj, name) => {
                if let E::Ident(o) = &*obj
                    && o == "Math"
                    && !self.local("Math")
                {
                    return match name.as_str() {
                        "PI" => Some(Expr::Num(std::f64::consts::PI)),
                        "E" => Some(Expr::Num(std::f64::consts::E)),
                        _ => None,
                    };
                }
                // An object's field, or a member of AE's objects.
                let member = member(&name);
                self.reads_others = true;
                Expr::Dot(self.boxed(*obj)?, member, Arc::from(name))
            }
            E::Call(callee, args) => {
                let args = self.exprs(args)?;
                match *callee {
                    E::Ident(name) if !self.local(&name) => {
                        if name == "effect" {
                            self.reads_others = true;
                            Expr::Method(Box::new(Expr::ThisLayer), Method::Effect, args)
                        } else if name == "valueAtTime" {
                            Expr::Method(Box::new(Expr::ThisProperty), Method::ValueAtTime, args)
                        } else if name == "key" {
                            Expr::Method(Box::new(Expr::ThisProperty), Method::Key, args)
                        } else if name == "nearestKey" {
                            Expr::Method(Box::new(Expr::ThisProperty), Method::NearestKey, args)
                        } else if name == "content" {
                            self.reads_others = true;
                            Expr::Method(Box::new(Expr::ThisLayer), Method::Content, args)
                        } else if name == "sourceRectAtTime" {
                            self.reads_others = true;
                            Expr::Method(Box::new(Expr::ThisLayer), Method::SourceRect, args)
                        } else if let Some((_, k)) = XFORMS.iter().find(|(n, _)| *n == name) {
                            self.reads_others = true;
                            Expr::Method(Box::new(Expr::ThisLayer), Method::Xform(*k), args)
                        } else {
                            Expr::Call(function(&name)?, args)
                        }
                    }
                    E::Member(obj, name)
                        if matches!(&*obj, E::Ident(o) if o == "Math") && !self.local("Math") =>
                    {
                        Expr::Call(Fun::Math(math_fn(&name)?), args)
                    }
                    E::Member(obj, name)
                        if name == "fromCharCode"
                            && matches!(&*obj, E::Ident(o) if o == "String")
                            && !self.local("String") =>
                    {
                        Expr::Call(Fun::FromCharCode, args)
                    }
                    E::Member(obj, name) => {
                        let method = match name.as_str() {
                            "effect" => Some(Method::Effect),
                            "layer" => Some(Method::Layer),
                            "valueAtTime" => Some(Method::ValueAtTime),
                            "key" => Some(Method::Key),
                            "nearestKey" => Some(Method::NearestKey),
                            "content" => Some(Method::Content),
                            "wiggle" => Some(Method::Wiggle),
                            "animator" => Some(Method::Animator),
                            "selector" => Some(Method::Selector),
                            "sourceRectAtTime" => Some(Method::SourceRect),
                            n if MUTATORS.iter().any(|(m, _)| *m == n) => MUTATORS
                                .iter()
                                .find(|(m, _)| *m == n)
                                .map(|(_, f)| Method::Mut(*f)),
                            n => arr_fn(n).map(Method::Each).or_else(|| match str_fn(n) {
                                Some(f) => Some(Method::Str(f)),
                                None => XFORMS
                                    .iter()
                                    .find(|(x, _)| *x == n)
                                    .map(|(_, k)| Method::Xform(*k)),
                            }),
                        };
                        self.reads_others = true;
                        Expr::DotCall(self.boxed(*obj)?, method, Arc::from(name), args)
                    }
                    callee => {
                        self.reads_others = true;
                        Expr::Invoke(self.boxed(callee)?, args)
                    }
                }
            }
        })
    }

    fn ident(&mut self, name: &str) -> Option<Expr> {
        if let Some(b) = self.binding(name) {
            return b.ready.then_some(Expr::Local(b.slot));
        }
        if name == "arguments" && self.has_arguments {
            return Some(Expr::Local(self.arguments_slot()));
        }
        if let Some(slot) = self.names.iter().position(|n| n == name) {
            return Some(Expr::Local(slot));
        }
        let outer = self
            .outer
            .as_deref_mut()
            .and_then(|o| o.capture(name, false));
        if let Some((src, _)) = outer {
            return Some(Expr::Up(self.up(name, src)));
        }
        Some(match name {
            "time" => Expr::Time,
            "value" => Expr::Value,
            "thisProperty" => Expr::ThisProperty,
            "textIndex" => Expr::TextIndex,
            "textTotal" => Expr::TextTotal,
            "selectorValue" => Expr::SelectorValue,
            "text" => {
                self.reads_others = true;
                Expr::Member(Box::new(Expr::ThisLayer), Member::Text)
            }
            "thisLayer" => {
                self.reads_others = true;
                Expr::ThisLayer
            }
            "transform" => {
                self.reads_others = true;
                Expr::Member(Box::new(Expr::ThisLayer), Member::Transform)
            }
            "thisComp" => {
                self.reads_others = true;
                Expr::ThisComp
            }
            "index" => Expr::Member(Box::new(Expr::ThisLayer), Member::Index),
            "numKeys" => Expr::Member(Box::new(Expr::ThisProperty), Member::NumKeys),
            "marker" => Expr::Member(Box::new(Expr::ThisLayer), Member::Marker),
            "inPoint" | "outPoint" | "startTime" | "width" | "height" => {
                self.reads_others = true;
                Expr::Member(Box::new(Expr::ThisLayer), member(name)?)
            }
            _ => {
                let (name, _) = TRANSFORM.iter().find(|(n, _)| *n == name)?;
                self.reads_others = true;
                Expr::Member(Box::new(Expr::ThisLayer), Member::Named(name))
            }
        })
    }
}

fn member(name: &str) -> Option<Member> {
    Some(match name {
        "transform" => Member::Transform,
        "value" => Member::Value,
        "index" => Member::Index,
        "name" => Member::Name,
        "width" => Member::Width,
        "height" => Member::Height,
        "duration" => Member::Duration,
        "frameDuration" => Member::FrameDuration,
        "numLayers" => Member::NumLayers,
        "inPoint" => Member::InPoint,
        "outPoint" => Member::OutPoint,
        "startTime" => Member::StartTime,
        "numKeys" => Member::NumKeys,
        "time" => Member::Time,
        "pixelAspect" => Member::PixelAspect,
        "text" => Member::Text,
        "content" => Member::Content,
        "sourceText" => Member::SourceText,
        "length" => Member::Length,
        "property" => Member::Property,
        "advanced" => Member::Advanced,
        "propertyIndex" => Member::PropertyIndex,
        "top" => Member::Top,
        "left" => Member::Left,
        "marker" => Member::Marker,
        "comment" => Member::Comment,
        "chapter" => Member::Chapter,
        "url" => Member::Url,
        "frameTarget" => Member::FrameTarget,
        "cuePointName" => Member::CuePointName,
        "protectedRegion" => Member::ProtectedRegion,
        "eventCuePoint" => Member::EventCuePoint,
        _ => Member::Named(named(name)?),
    })
}

fn function(name: &str) -> Option<Fun> {
    Some(match name {
        "linear" => Fun::Linear,
        "ease" => Fun::Ease,
        "easeIn" => Fun::EaseIn,
        "easeOut" => Fun::EaseOut,
        "wiggle" => Fun::Wiggle,
        "loopOut" => Fun::Loop(true, false),
        "loopIn" => Fun::Loop(false, false),
        "loopOutDuration" => Fun::Loop(true, true),
        "loopInDuration" => Fun::Loop(false, true),
        "degreesToRadians" => Fun::DegToRad,
        "radiansToDegrees" => Fun::RadToDeg,
        "clamp" => Fun::Clamp,
        "length" => Fun::Length,
        "add" => Fun::Add,
        "sub" => Fun::Sub,
        "mul" => Fun::Mul,
        "div" => Fun::Div,
        "random" => Fun::Random,
        "gaussRandom" => Fun::GaussRandom,
        "seedRandom" => Fun::SeedRandom,
        "noise" => Fun::Noise,
        "String" => Fun::Str,
        "posterizeTime" => Fun::PosterizeTime,
        "framesToTime" => Fun::FramesToTime,
        "timeToFrames" => Fun::TimeToFrames,
        _ => return None,
    })
}

fn math_fn(name: &str) -> Option<MathFn> {
    use MathFn::*;
    Some(match name {
        "abs" => Abs,
        "floor" => Floor,
        "ceil" => Ceil,
        "round" => Round,
        "sqrt" => Sqrt,
        "sin" => Sin,
        "cos" => Cos,
        "tan" => Tan,
        "asin" => Asin,
        "acos" => Acos,
        "atan" => Atan,
        "atan2" => Atan2,
        "exp" => Exp,
        "log" => Log,
        "pow" => Pow,
        "min" => Min,
        "max" => Max,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Evaluation (the prelude's semantics)
// ---------------------------------------------------------------------------

struct Run<'a> {
    env: &'a dyn Env,
    locals: SmallVec<[V; 8]>,
    completion: V,
    /// Nothing read so far changes with time.
    steady: std::cell::Cell<bool>,
    rng: Rng,
    /// `time`: the comp time, or `posterizeTime`'s.
    now: f64,
    /// The running closure's captured cells (none in the script).
    ups: Rc<[Shared]>,
    /// A `return`'s value.
    ret: V,
    /// The stack's address where the evaluation started.
    stack_top: usize,
    /// The cells and objects made: emptied at the end, which frees the
    /// cycles closures and objects can form (a recursive function's cell
    /// holds the function, which holds the cell).
    made: Vec<Shared>,
    objects: Vec<Obj>,
    lists: Vec<List>,
    /// Turns of loops and calls.
    turns: std::cell::Cell<u64>,
    /// Bytes that may still be taken for strings, lists and cells: there is
    /// no limit but this one, and most of them are kept until the end.
    room: std::cell::Cell<usize>,
}

/// More memory than this only QuickJS gives an expression, which has a limit
/// of its own and frees what is not used any more.
const ROOM: usize = 128 << 20;

impl Drop for Run<'_> {
    fn drop(&mut self) {
        for c in self.made.drain(..) {
            c.set(V::Undef);
        }
        for o in self.objects.drain(..) {
            o.0.borrow_mut().clear();
        }
        for l in self.lists.drain(..) {
            l.0.borrow_mut().clear();
        }
    }
}

/// The prelude's random state: seeded on the evaluation's first draw from
/// the property's seed, `seedRandom`'s offset and the time.
#[derive(Default)]
struct Rng {
    base: u32,
    offset: u32,
    timeless: bool,
    state: Option<u32>,
    /// `gaussRandom`'s own generator (AE's draws leave `random()`'s alone).
    gauss: u32,
}

impl Run<'_> {
    /// One more turn of a loop, or call. `None`: it does not come to an end
    /// ([`super::limit`]).
    fn turn(&self) -> Option<()> {
        const LOOK: u64 = 4096;
        let turns = self.turns.get() + 1;
        self.turns.set(turns);
        (self.room.get() > 0 && (!turns.is_multiple_of(LOOK) || !super::limit::spend(LOOK)))
            .then_some(())
    }

    /// `None`: nested so deeply that the stack would be full.
    #[inline(always)]
    fn has_room(&self) -> Option<()> {
        let here = 0u8;
        let used = self
            .stack_top
            .saturating_sub(std::ptr::addr_of!(here) as usize);
        (used <= DEEP_BUDGET).then_some(())
    }

    /// Takes `bytes` of the memory there is for it.
    fn take(&self, bytes: usize) -> Option<()> {
        self.room.set(self.room.get().checked_sub(bytes)?);
        Some(())
    }

    /// Takes the memory for a list of `len`.
    fn take_list(&self, len: usize) -> Option<()> {
        self.take(len.checked_mul(size_of::<V>())?)
    }

    /// Runs `stmts`: how they ended (a `break` or `continue` leaves them).
    fn block(&mut self, stmts: &[Stmt]) -> Option<Flow> {
        self.has_room()?;
        for s in stmts {
            match s {
                Stmt::Var(decls) => {
                    for (slot, init) in decls {
                        if let Some(e) = init {
                            let v = self.eval(e)?;
                            self.set(Var::Local(*slot), v);
                        }
                    }
                }
                Stmt::Expr(e) => self.completion = self.eval(e)?,
                Stmt::Eval(e) => {
                    self.eval(e)?;
                }
                Stmt::If(c, a, b) => {
                    let mut then = a;
                    let mut otherwise = b;
                    let mut yes = truthy(&self.eval(c)?);
                    // (`else if`: a long chain of them is as deep.)
                    while !yes && let [Stmt::If(c, a, b)] = &otherwise[..] {
                        (then, otherwise) = (a, b);
                        yes = truthy(&self.eval(c)?);
                    }
                    let flow = self.block(if yes { then } else { otherwise })?;
                    if flow != Flow::Normal {
                        return Some(flow);
                    }
                }
                Stmt::Block(b, fresh) => {
                    for &slot in fresh {
                        self.locals[slot] = V::Cell(self.cell(V::Hole));
                    }
                    let flow = self.block(b)?;
                    if flow != Flow::Normal {
                        return Some(flow);
                    }
                }
                Stmt::Switch(d, cases, lets) => {
                    let d = self.eval(d)?;
                    for &(slot, captured) in lets {
                        self.locals[slot] = if captured {
                            V::Cell(self.cell(V::Hole))
                        } else {
                            V::Hole
                        };
                    }
                    let mut start = None;
                    for (i, (test, _)) in cases.iter().enumerate() {
                        if let Some(t) = test {
                            let v = self.eval(t)?;
                            if compare(Cmp::StrictEq, &d, &v)? {
                                start = Some(i);
                                break;
                            }
                        }
                    }
                    if let Some(i) = start.or_else(|| cases.iter().position(|(t, _)| t.is_none())) {
                        for (_, body) in &cases[i..] {
                            match self.block(body)? {
                                Flow::Normal => {}
                                Flow::Break => break,
                                // `continue` is the enclosing loop's.
                                flow => return Some(flow),
                            }
                        }
                    }
                }
                Stmt::Loop {
                    init,
                    cond,
                    update,
                    body,
                    test_first,
                    per_turn,
                } => {
                    if let Some(i) = init {
                        self.block(std::slice::from_ref(i))?;
                    }
                    self.next_turn(per_turn);
                    let mut test = *test_first;
                    loop {
                        if test
                            && let Some(c) = cond
                            && !truthy(&self.eval(c)?)
                        {
                            break;
                        }
                        test = true;
                        match self.block(body)? {
                            Flow::Break => break,
                            Flow::Return => return Some(Flow::Return),
                            Flow::Normal | Flow::Continue => {}
                        }
                        self.turn()?;
                        self.next_turn(per_turn);
                        if let Some(u) = update {
                            self.eval(u)?;
                        }
                    }
                }
                Stmt::Return(e) => {
                    self.ret = match e {
                        Some(e) => self.eval(e)?,
                        None => V::Undef,
                    };
                    return Some(Flow::Return);
                }
                Stmt::Break => return Some(Flow::Break),
                Stmt::Continue => return Some(Flow::Continue),
                Stmt::Throw => return None,
            }
        }
        Some(Flow::Normal)
    }

    /// A method of an AE object, a string or an array.
    fn method(&mut self, m: &Method, obj: V, args: &[Expr]) -> Option<V> {
        let env = self.env;
        Some(match (m, obj) {
            (Method::Effect, V::Layer(c, l)) => {
                let (path, control) = env.effect(c, l, self.which(args)?.as_ref())?;
                V::Effect(c, l, path, control)
            }
            (Method::Layer, V::Comp(c)) => {
                let l = env.layer_index(c, self.which(args)?.as_ref())?;
                V::Layer(c, l)
            }
            (Method::Key, V::Markers(m)) => {
                let [k] = &self.operands(args)?[..] else {
                    return None;
                };
                // A missing name or number is AE's error.
                let i = match k {
                    V::S(name) => m.list.iter().position(|k| k.comment == *name)?,
                    V::N(n) if n.fract() == 0.0 && *n >= 1.0 && *n <= m.list.len() as f64 => {
                        *n as usize - 1
                    }
                    _ => return None,
                };
                V::Marker(m, i)
            }
            (Method::NearestKey, obj @ (V::Markers(_) | V::Own)) => {
                let [V::N(t)] = self.operands(args)?[..] else {
                    return None;
                };
                // The first of equally near keys; none is AE's error.
                match obj {
                    V::Markers(m) => {
                        let mut best = None;
                        let mut distance = f64::INFINITY;
                        for i in 0..m.list.len() {
                            let d = (m.time(i) - t).abs();
                            if d < distance {
                                (best, distance) = (Some(i), d);
                            }
                        }
                        V::Marker(m, best?)
                    }
                    _ => {
                        let i = env.nearest_key(t)?;
                        let (time, value) = env.key(i)?;
                        V::Key(time, value, i + 1)
                    }
                }
            }
            (Method::Key, V::Own) => {
                let [n] = &self.nums(args)?[..] else {
                    return None;
                };
                // Out of range: AE's error.
                if n.fract() != 0.0 || *n < 1.0 {
                    return None;
                }
                let i = *n as usize;
                let (t, value) = env.key(i - 1)?;
                V::Key(t, value, i)
            }
            (Method::Content, V::Layer(c, l)) => {
                let item = env.content(c, l, None, self.which(args)?.as_ref())?;
                V::Shape(c, l, Arc::new(item))
            }
            (Method::Content, V::Shape(c, l, parent)) => {
                let item = env.content(c, l, Some(&parent.path), self.which(args)?.as_ref())?;
                V::Shape(c, l, Arc::new(item))
            }
            (Method::SourceRect, V::Layer(c, l)) => {
                // Measured each time (text and shapes may change).
                self.unsteady();
                let mut vals = self.operands(args)?.into_iter();
                let t = match vals.next() {
                    Some(V::N(t)) => t,
                    None | Some(V::Undef) => self.now,
                    Some(_) => return None,
                };
                let extents = vals.next().is_some_and(|v| truthy(&v));
                if vals.next().is_some() {
                    return None;
                }
                V::Rect(env.source_rect(c, l, t, extents)?)
            }
            (Method::Xform(kind), V::Layer(c, l)) => {
                self.unsteady();
                let mut vals = self.operands(args)?.into_iter();
                let V::A(point) = vals.next()? else {
                    return None;
                };
                let t = match vals.next() {
                    Some(V::N(t)) => t,
                    None => self.now,
                    Some(_) => return None,
                };
                if vals.next().is_some() {
                    return None;
                }
                V::A(env.xform(c, l, t, *kind, &point)?)
            }
            (Method::Wiggle, p @ (V::Prop(_) | V::Own)) => {
                let args = self.nums(args)?;
                let (freq, amp) = (*args.first()?, *args.get(1)?);
                let octaves = args.get(2).copied().unwrap_or(1.0);
                let mult = args.get(3).copied().unwrap_or(0.5);
                let t = args.get(4).copied().unwrap_or(self.now);
                if args.len() > 5 {
                    return None;
                }
                self.unsteady();
                let (v, seed) = match &p {
                    V::Prop(p) => (env.prop(p, t)?.0, env.seed_of(p)),
                    _ => (env.pre(t), env.seed()),
                };
                let seed = self.offset_seed(seed);
                let w = |dim| wiggle_noise(seed, dim, t * freq, octaves, mult) * amp;
                match unwrap(v) {
                    V::N(x) => V::N(x + w(0)),
                    V::A(a) => V::A(
                        a.into_iter()
                            .enumerate()
                            .map(|(i, x)| x + w(i as u32))
                            .collect(),
                    ),
                    _ => return None,
                }
            }
            (Method::Animator, V::TextGroup(c, l)) => {
                let item = env.animator(c, l, self.which(args)?.as_ref())?;
                V::Animator(c, l, Arc::new(item))
            }
            (Method::Selector, V::Animator(c, l, a)) => {
                let item = env.selector_of(c, l, &a.path, self.which(args)?.as_ref())?;
                V::Selector(c, l, Arc::new(item))
            }
            (Method::Each(f), arr @ (V::A(_) | V::Strings(_) | V::Args(_) | V::List(_))) => {
                let mut args = self.args(args)?.into_iter();
                let V::Func(callback) = args.next()? else {
                    return None;
                };
                // A `thisArg` (`this` runs in JS).
                let init = args.next();
                if args.next().is_some()
                    || (init.is_some() && !matches!(f, ArrFn::Reduce | ArrFn::ReduceRight))
                {
                    return None;
                }
                self.each(*f, arr, &callback, init)?
            }
            (Method::Mut(f), V::List(l)) => {
                let args = self.args(args)?;
                self.mutate(*f, &l, args)?
            }
            (Method::Str(f), obj) => {
                // A property's own methods: `toString` (its value's),
                // and Source Text's string methods; numbers' methods
                // are not a property's.
                let text = matches!(&obj, V::Prop(p) if p.attr.as_str() == "text:source");
                let obj = match obj {
                    V::Prop(_) | V::Own if *f != StrFn::ToString && !text => return None,
                    v => self.val(v)?,
                };
                let args = args
                    .iter()
                    .map(|a| self.eval(a))
                    .collect::<Option<Vec<V>>>()?;
                let made = string_method(*f, obj, &args)?;
                match &made {
                    V::S(s) => self.take(s.len())?,
                    V::A(a) => self.take_list(a.len())?,
                    V::Args(a) => self.take_list(a.len())?,
                    V::Strings(a) => self.take_list(a.len())?,
                    _ => {}
                }
                made
            }
            (Method::ValueAtTime, p @ (V::Prop(_) | V::Own)) => {
                let [t] = &self.nums(args)?[..] else {
                    return None;
                };
                match p {
                    V::Prop(p) => self.read(&p, *t)?,
                    _ => self.own(*t),
                }
            }
            _ => return None,
        })
    }

    /// A variable's value; `None` before a `let` is declared (JS throws).
    fn get(&self, var: Var) -> Option<V> {
        match var {
            Var::Local(slot) => match &self.locals[slot] {
                V::Cell(c) => c.get(),
                V::Hole => None,
                v => Some(v.clone()),
            },
            Var::Up(i) => self.ups[i].get(),
        }
    }

    fn cell(&mut self, v: V) -> Shared {
        let c = Shared::new(v);
        self.made.push(c.clone());
        // (Too many: the next turn is the last.)
        self.room
            .set(self.room.get().saturating_sub(4 * size_of::<V>()));
        c
    }

    /// `a op b` as the script's operator: AE's vector arithmetic, `+` of a
    /// string concatenates.
    fn binary(&self, op: Op, a: V, b: V) -> Option<V> {
        let (a, b) = (self.val(a)?, self.val(b)?);
        if matches!(a, V::S(_)) || matches!(b, V::S(_)) {
            if op != Op::Add {
                return None;
            }
            let (a, b) = (js_string(&a)?, js_string(&b)?);
            self.take(a.len() + b.len())?;
            return Some(V::S(Arc::from(format!("{a}{b}"))));
        }
        bin(op, self.operand(a)?, self.operand(b)?)
    }

    /// `o.name op= e` / `o[k] op= e` of an object.
    fn set_field(&mut self, o: &Obj, key: &str, op: Option<Op>, rhs: &Expr) -> Option<V> {
        let v = match op {
            None => self.eval(rhs)?,
            Some(op) => {
                let old = o.get(key)?;
                let r = self.eval(rhs)?;
                self.binary(op, old, r)?
            }
        };
        o.set(key, v.clone())?;
        Some(v)
    }

    fn update_field(o: &Obj, key: &str, by: f64, prefix: bool) -> Option<V> {
        let V::N(n) = o.get(key)? else {
            return None;
        };
        o.set(key, V::N(n + by))?;
        Some(V::N(if prefix { n + by } else { n }))
    }

    fn set(&mut self, var: Var, v: V) {
        match var {
            Var::Local(slot) => match &self.locals[slot] {
                V::Cell(c) => c.set(v),
                _ => self.locals[slot] = v,
            },
            Var::Up(i) => self.ups[i].set(v),
        }
    }

    /// A function's or the script's start: captured slots in cells, then its
    /// function declarations.
    fn enter(&mut self, cells: &[(usize, bool)], hoisted: &[(usize, Arc<FuncDef>)]) -> Option<()> {
        for &(slot, hole) in cells {
            let v = if hole {
                V::Hole
            } else {
                std::mem::replace(&mut self.locals[slot], V::Undef)
            };
            self.locals[slot] = V::Cell(self.cell(v));
        }
        for (slot, def) in hoisted {
            let f = V::Func(Rc::new(self.closure(def)?));
            self.set(Var::Local(*slot), f);
        }
        Some(())
    }

    /// A closure of `def`, capturing from the running function.
    fn closure(&self, def: &Arc<FuncDef>) -> Option<Closure> {
        let ups = def
            .ups
            .iter()
            .map(|src| match *src {
                UpSrc::Local(slot) => match &self.locals[slot] {
                    V::Cell(c) => Some(c.clone()),
                    _ => None,
                },
                UpSrc::Up(i) => Some(self.ups[i].clone()),
            })
            .collect::<Option<Rc<[Shared]>>>()?;
        Some(Closure {
            def: def.clone(),
            ups,
        })
    }

    /// Each turn of a loop gets its own copy of the head's captured `let`s.
    fn next_turn(&mut self, per_turn: &[usize]) {
        for &slot in per_turn {
            if let V::Cell(c) = &self.locals[slot] {
                let copy = c.0.borrow().clone();
                self.locals[slot] = V::Cell(self.cell(copy));
            }
        }
    }

    /// `map`, `filter`, `reduce` … of an array with a compiled callback.
    fn each(&mut self, f: ArrFn, arr: V, callback: &Rc<Closure>, init: Option<V>) -> Option<V> {
        let items = spread(arr.clone())?;
        let n = items.len();
        // The array itself is the callback's third (`reduce`: fourth)
        // argument, passed when the callback can read it.
        let reduce = matches!(f, ArrFn::Reduce | ArrFn::ReduceRight);
        let def = &callback.def;
        let wants_array = def.arguments.is_some()
            || def.rest.is_some()
            || def.params > if reduce { 3 } else { 2 };
        let args = |first: Vec<V>, i: usize| {
            let mut a = first;
            a.push(V::N(i as f64));
            if wants_array {
                a.push(arr.clone());
            }
            a
        };
        let backwards = matches!(
            f,
            ArrFn::ReduceRight | ArrFn::FindLast | ArrFn::FindLastIndex
        );
        let order: Box<dyn Iterator<Item = usize>> = if backwards {
            Box::new((0..n).rev())
        } else {
            Box::new(0..n)
        };
        Some(match f {
            ArrFn::Reduce | ArrFn::ReduceRight => {
                let mut order = order.peekable();
                // An empty array without a start value is JS's TypeError.
                let mut acc = match init {
                    Some(v) => v,
                    None => items[order.next()?].clone(),
                };
                for i in order {
                    acc = self.call(callback, args(vec![acc, items[i].clone()], i))?;
                }
                acc
            }
            ArrFn::Map => {
                let mut out = Vec::with_capacity(n);
                for i in order {
                    out.push(self.call(callback, args(vec![items[i].clone()], i))?);
                }
                array_of(out)
            }
            ArrFn::Filter => {
                let mut out = Vec::new();
                for i in order {
                    if truthy(&self.call(callback, args(vec![items[i].clone()], i))?) {
                        out.push(items[i].clone());
                    }
                }
                array_of(out)
            }
            _ => {
                for i in order {
                    let yes = truthy(&self.call(callback, args(vec![items[i].clone()], i))?);
                    match f {
                        ArrFn::Some if yes => return Some(V::B(true)),
                        ArrFn::Every if !yes => return Some(V::B(false)),
                        ArrFn::Find | ArrFn::FindLast if yes => return Some(items[i].clone()),
                        ArrFn::FindIndex | ArrFn::FindLastIndex if yes => {
                            return Some(V::N(i as f64));
                        }
                        _ => {}
                    }
                }
                match f {
                    ArrFn::Some => V::B(false),
                    ArrFn::Every => V::B(true),
                    ArrFn::FindIndex | ArrFn::FindLastIndex => V::N(-1.0),
                    _ => V::Undef,
                }
            }
        })
    }

    /// `push`, `pop`, `sort` … of a list.
    fn mutate(&mut self, f: MutFn, l: &List, args: Vec<V>) -> Option<V> {
        self.take_list(args.len())?;
        let len = l.0.borrow().len();
        let rel = |x: f64| {
            if x < 0.0 {
                (len as f64 + x).max(0.0) as usize
            } else {
                x.min(len as f64) as usize
            }
        };
        Some(match f {
            MutFn::Push => {
                let mut items = l.0.borrow_mut();
                items.extend(args);
                V::N(items.len() as f64)
            }
            MutFn::Unshift => {
                let mut items = l.0.borrow_mut();
                items.splice(0..0, args);
                V::N(items.len() as f64)
            }
            MutFn::Pop => l.0.borrow_mut().pop().unwrap_or(V::Undef),
            MutFn::Shift => {
                let mut items = l.0.borrow_mut();
                if items.is_empty() {
                    V::Undef
                } else {
                    items.remove(0)
                }
            }
            MutFn::Splice => {
                if args.is_empty() {
                    return Some(V::A(Nums::new()));
                }
                let start = rel(int_arg(&args, 0, 0.0)?);
                let count = match args.get(1) {
                    None => len - start,
                    Some(_) => int_arg(&args, 1, 0.0)?.clamp(0.0, (len - start) as f64) as usize,
                };
                let inserted = args.into_iter().skip(2);
                let removed: Vec<V> =
                    l.0.borrow_mut()
                        .splice(start..start + count, inserted)
                        .collect();
                array_of(removed)
            }
            MutFn::Reverse => {
                l.0.borrow_mut().reverse();
                V::List(l.clone())
            }
            MutFn::Fill => {
                let v = args.first().cloned().unwrap_or(V::Undef);
                let a = rel(int_arg(&args, 1, 0.0)?);
                let b = rel(int_arg(&args, 2, len as f64)?);
                for x in l.0.borrow_mut().get_mut(a..b.max(a)).unwrap_or_default() {
                    *x = v.clone();
                }
                V::List(l.clone())
            }
            MutFn::Sort => {
                let compare = match args.first() {
                    None | Some(V::Undef) => None,
                    Some(V::Func(f)) => Some(f.clone()),
                    // Not a function: JS's TypeError.
                    Some(_) => return None,
                };
                let items = std::mem::take(&mut *l.0.borrow_mut());
                // `undefined` goes last, unsorted (JS).
                let (rest, undefined): (Vec<V>, Vec<V>) =
                    items.into_iter().partition(|v| !matches!(v, V::Undef));
                let mut sorted = self.sort(rest, compare.as_ref())?;
                sorted.extend(undefined);
                *l.0.borrow_mut() = sorted;
                V::List(l.clone())
            }
        })
    }

    /// A stable merge sort with JS's comparison (a compare function, else
    /// the elements as strings); an inconsistent compare function cannot
    /// make it fail.
    fn sort(&mut self, mut items: Vec<V>, compare: Option<&Rc<Closure>>) -> Option<Vec<V>> {
        if items.len() < 2 {
            return Some(items);
        }
        let right = items.split_off(items.len() / 2);
        let left = self.sort(items, compare)?;
        let right = self.sort(right, compare)?;
        let mut out = Vec::with_capacity(left.len() + right.len());
        let (mut l, mut r) = (left.into_iter().peekable(), right.into_iter().peekable());
        while let (Some(a), Some(b)) = (l.peek(), r.peek()) {
            let after = match compare {
                Some(f) => {
                    let v = self.call(f, vec![a.clone(), b.clone()])?;
                    match self.operand(v)? {
                        V::N(n) => n > 0.0,
                        _ => return None,
                    }
                }
                None => {
                    let (a, b) = (js_string(a)?, js_string(b)?);
                    a.encode_utf16().cmp(b.encode_utf16()).is_gt()
                }
            };
            out.push(if after { r.next()? } else { l.next()? });
        }
        out.extend(l);
        out.extend(r);
        Some(out)
    }

    fn call(&mut self, f: &Rc<Closure>, args: Vec<V>) -> Option<V> {
        // Deep recursion runs in QuickJS (it has its own limit).
        let here = 0u8;
        if self
            .stack_top
            .saturating_sub(std::ptr::addr_of!(here) as usize)
            > STACK_BUDGET
        {
            return None;
        }
        self.turn()?;
        let def = &f.def;
        let mut frame: SmallVec<[V; 8]> = smallvec![V::Undef; def.slots];
        for (slot, a) in frame.iter_mut().zip(&args).take(def.params) {
            *slot = a.clone();
        }
        let locals = std::mem::replace(&mut self.locals, frame);
        let ups = std::mem::replace(&mut self.ups, f.ups.clone());
        let completion = std::mem::replace(&mut self.completion, V::Undef);
        let flow = self.enter(&def.cells, &def.hoisted).and_then(|()| {
            if let Some(slot) = def.rest {
                let rest = args.get(def.params..).unwrap_or_default();
                self.set(Var::Local(slot), V::Args(rest.into()));
            }
            if let Some(slot) = def.arguments {
                self.set(Var::Local(slot), V::Args(args.into()));
            }
            if let Some(slot) = def.own_name {
                self.set(Var::Local(slot), V::Func(f.clone()));
            }
            self.block(&def.body)
        });
        self.locals = locals;
        self.ups = ups;
        self.completion = completion;
        Some(match flow? {
            Flow::Return => std::mem::replace(&mut self.ret, V::Undef),
            _ => V::Undef,
        })
    }

    /// `__offsetSeed`: `seed` through `seedRandom`'s offset.
    fn offset_seed(&self, seed: u32) -> u32 {
        if self.rng.offset == 0 {
            seed
        } else {
            hash(seed, self.rng.offset)
        }
    }

    fn reseed(&mut self) {
        let tick = if self.rng.timeless {
            0
        } else {
            number_seed(self.now)
        };
        let seed = hash(self.offset_seed(self.rng.base), tick);
        self.rng.state = Some(seed);
        self.rng.gauss = hash(seed, GAUSS_SALT);
    }

    /// The result changes with time.
    fn unsteady(&self) {
        self.steady.set(false);
    }

    /// A property's value at `t`, noting whether it changes with time.
    fn read(&self, p: &PropRef, t: f64) -> Option<V> {
        if p.attr.as_str() == "text:source" {
            let (s, steady) = self.env.text(p, t)?;
            if !steady {
                self.unsteady();
            }
            return Some(V::S(Arc::from(s)));
        }
        let (v, steady) = self.env.prop(p, t)?;
        if !steady {
            self.unsteady();
        }
        Some(unwrap(v))
    }

    /// The property's own value before its expression at `t`.
    fn own(&self, t: f64) -> V {
        if self.env.own_animated() {
            self.unsteady();
        }
        match self.env.pre_text(t) {
            Some(s) => V::S(Arc::from(s)),
            None => unwrap(self.env.pre(t)),
        }
    }

    /// `__uniform`: the next LCG state over `u32::MAX`.
    fn uniform(&mut self) -> f64 {
        // Seeded by the time unless `seedRandom(…, true)`.
        if !self.rng.timeless {
            self.unsteady();
        }
        if self.rng.state.is_none() {
            self.reseed();
        }
        let s = self
            .rng
            .state
            .unwrap_or_default()
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.rng.state = Some(s);
        f64::from(s) / 4_294_967_295.0
    }

    /// `__gaussian`: AE's bell curve, mean 0.5 and standard deviation 0.25
    /// (95% within 0–1), from its own LCG.
    fn gaussian(&mut self) -> f64 {
        if !self.rng.timeless {
            self.unsteady();
        }
        if self.rng.state.is_none() {
            self.reseed();
        }
        let mut next = || {
            self.rng.gauss = self
                .rng
                .gauss
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            f64::from(self.rng.gauss)
        };
        let r = (-2.0 * ((next() + 1.0) / 4_294_967_296.0).ln()).sqrt();
        0.5 + 0.25 * r * (2.0 * std::f64::consts::PI * next() / 4_294_967_296.0).cos()
    }

    /// `__drawRange`: `draw()`; with one bound `draw() × max`, with two
    /// `max + draw() × (min − max)` (AE: `random(10, 20)` is 20 − 10 ×
    /// `random()`), per component of vectors.
    fn draw(&mut self, gauss: bool, args: Vec<V>) -> Option<V> {
        let draw = |r: &mut Self| if gauss { r.gaussian() } else { r.uniform() };
        let (a, b) = match <[V; 2]>::try_from(args) {
            Ok([a, b]) => (b, a),
            Err(args) => match <[V; 1]>::try_from(args) {
                Ok([b]) => (V::N(0.0), b),
                Err(args) if args.is_empty() => return Some(V::N(draw(self))),
                Err(_) => return None,
            },
        };
        if let (V::N(a), V::N(b)) = (&a, &b) {
            return Some(V::N(a + draw(self) * (b - a)));
        }
        let len = |v: &V| match v {
            V::A(a) => Some(a.len()),
            V::N(_) => Some(0),
            _ => None,
        };
        let n = len(&a)?.max(len(&b)?);
        let at = |v: &V, i: usize| match v {
            V::A(a) => a.get(i).copied().unwrap_or(0.0),
            V::N(x) => *x,
            _ => 0.0,
        };
        Some(V::A(
            (0..n)
                .map(|i| {
                    let lo = at(&a, i);
                    lo + draw(self) * (at(&b, i) - lo)
                })
                .collect(),
        ))
    }

    /// A property object as its value (`__val`); other values unchanged.
    fn val(&self, v: V) -> Option<V> {
        Some(match v {
            V::Prop(p) => self.read(&p, self.now)?,
            V::Own => self.own(self.now),
            V::Key(_, value, _) => unwrap(value),
            V::Undef => return None,
            // Arithmetic and AE's functions read its elements as they are.
            V::List(l) => array_of(l.0.borrow().clone()),
            v => v,
        })
    }

    /// A number or vector operand of AE's arithmetic.
    fn operand(&self, v: V) -> Option<V> {
        match self.val(v)? {
            V::B(b) => Some(V::N(f64::from(u8::from(b)))),
            v @ (V::N(_) | V::A(_) | V::S(_)) => Some(v),
            _ => None,
        }
    }

    fn nums(&mut self, args: &[Expr]) -> Option<Nums> {
        self.operands(args)?
            .into_iter()
            .map(|v| match v {
                V::N(n) => Some(n),
                _ => None,
            })
            .collect()
    }

    fn operands(&mut self, args: &[Expr]) -> Option<Vec<V>> {
        self.args(args)?
            .into_iter()
            .map(|v| self.operand(v))
            .collect()
    }

    /// Arguments, spreads expanded.
    fn args(&mut self, args: &[Expr]) -> Option<Vec<V>> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            match a {
                Expr::Spread(e) => {
                    let v = self.eval(e)?;
                    out.extend(spread(v)?);
                    self.take_list(out.len())?;
                }
                a => out.push(self.eval(a)?),
            }
        }
        Some(out)
    }

    fn which(&mut self, args: &[Expr]) -> Option<WhichOwned> {
        let [arg] = args else {
            return None;
        };
        Some(match self.eval(arg)? {
            V::S(s) => WhichOwned::Name(s),
            // A fraction or a number out of range is AE's error, or a
            // difference between its engines.
            V::N(n) if n >= 1.0 && n.fract() == 0.0 => WhichOwned::Index(n as usize),
            _ => return None,
        })
    }

    fn eval(&mut self, e: &Expr) -> Option<V> {
        self.has_room()?;
        // Chains are as deep as they are long: they are gone through in
        // loops, here to the right (`a ? 1 : b ? 2 : …`).
        let mut e = e;
        while let Expr::Cond(c, a, b) = e {
            e = if truthy(&self.eval(c)?) { a } else { b };
        }
        let env = self.env;
        Some(match e {
            Expr::Num(n) => V::N(*n),
            Expr::Str(s) => V::S(s.clone()),
            Expr::Bool(b) => V::B(*b),
            Expr::Local(slot) => self.get(Var::Local(*slot))?,
            Expr::Up(i) => self.get(Var::Up(*i))?,
            Expr::Assign(var, rhs) => {
                let v = self.eval(rhs)?;
                self.set(*var, v.clone());
                v
            }
            Expr::Func(def) => V::Func(Rc::new(self.closure(def)?)),
            Expr::Time => {
                self.unsteady();
                V::N(self.now)
            }
            Expr::Value => self.own(self.now),
            Expr::ThisLayer => {
                let (c, l) = env.here();
                V::Layer(c, l)
            }
            Expr::ThisComp => V::Comp(env.here().0),
            Expr::ThisProperty => V::Own,
            Expr::TextIndex => V::N(env.selector()?.0),
            Expr::TextTotal => V::N(env.selector()?.1),
            Expr::SelectorValue => V::A(Nums::from_slice(&env.selector()?.2)),
            Expr::Update(var, by, prefix) => {
                let old = self.get(*var)?;
                let V::N(n) = self.operand(old)? else {
                    return None;
                };
                self.set(*var, V::N(n + by));
                V::N(if *prefix { n + by } else { n })
            }
            Expr::Undefined => V::Undef,
            Expr::Null => V::Null,
            Expr::Object(props) => {
                self.take_list(4 + 2 * props.len())?;
                let o = Obj(Rc::new(RefCell::new(Vec::with_capacity(props.len()))));
                self.objects.push(o.clone());
                for (k, e) in props {
                    match k {
                        OKey::Name(name) => {
                            let v = self.eval(e)?;
                            o.set(name, v)?;
                        }
                        OKey::Computed(k) => {
                            let k = self.eval(k)?;
                            let key = key_of(&self.val(k)?)?;
                            let v = self.eval(e)?;
                            o.set(&key, v)?;
                        }
                        OKey::Spread => match self.eval(e)? {
                            V::Obj(from) => {
                                let fields = from.0.borrow().clone();
                                for (k, v) in fields {
                                    o.set(&k, v)?;
                                }
                            }
                            V::Undef | V::Null => {}
                            _ => return None,
                        },
                    }
                }
                V::Obj(o)
            }
            Expr::Dot(obj, m, name) => match self.eval(obj)? {
                V::Obj(o) => o.get(name)?,
                v => self.member(v, (*m)?)?,
            },
            Expr::DotCall(obj, m, name, args) => match self.eval(obj)? {
                V::Obj(o) => {
                    let V::Func(f) = o.get(name)? else {
                        return None;
                    };
                    let args = self.args(args)?;
                    self.call(&f, args)?
                }
                v => self.method(m.as_ref()?, v, args)?,
            },
            Expr::SetField(obj, name, op, rhs) => match self.eval(obj)? {
                V::Obj(o) => self.set_field(&o, name, *op, rhs)?,
                // `a.length = n` shortens it (a longer one has holes: JS).
                V::List(l) if &**name == "length" && op.is_none() => {
                    let V::N(n) = self.eval(rhs)? else {
                        return None;
                    };
                    let mut items = l.0.borrow_mut();
                    if n < 0.0 || n.fract() != 0.0 || n > items.len() as f64 {
                        return None;
                    }
                    items.truncate(n as usize);
                    V::N(n)
                }
                _ => return None,
            },
            Expr::SetIndex(obj, k, op, rhs) => match self.eval(obj)? {
                V::Obj(o) => {
                    let k = self.eval(k)?;
                    let key = key_of(&self.val(k)?)?;
                    self.set_field(&o, &key, *op, rhs)?
                }
                V::List(l) => {
                    let k = self.eval(k)?;
                    let i = list_index(&l, &self.val(k)?, true)?;
                    let v = match op {
                        None => self.eval(rhs)?,
                        Some(op) => {
                            let old = l.0.borrow().get(i).cloned()?;
                            let r = self.eval(rhs)?;
                            self.binary(*op, old, r)?
                        }
                    };
                    let mut items = l.0.borrow_mut();
                    // The right side may have changed the list.
                    match i.cmp(&items.len()) {
                        std::cmp::Ordering::Less => items[i] = v.clone(),
                        std::cmp::Ordering::Equal => items.push(v.clone()),
                        std::cmp::Ordering::Greater => return None,
                    }
                    v
                }
                _ => return None,
            },
            Expr::UpdateField(obj, name, by, prefix) => {
                let V::Obj(o) = self.eval(obj)? else {
                    return None;
                };
                Self::update_field(&o, name, *by, *prefix)?
            }
            Expr::UpdateIndex(obj, k, by, prefix) => match self.eval(obj)? {
                V::Obj(o) => {
                    let k = self.eval(k)?;
                    let key = key_of(&self.val(k)?)?;
                    Self::update_field(&o, &key, *by, *prefix)?
                }
                V::List(l) => {
                    let k = self.eval(k)?;
                    let i = list_index(&l, &self.val(k)?, false)?;
                    let mut items = l.0.borrow_mut();
                    let V::N(n) = items[i] else {
                        return None;
                    };
                    items[i] = V::N(n + by);
                    V::N(if *prefix { n + by } else { n })
                }
                _ => return None,
            },
            Expr::ToList(e) => match self.eval(e)? {
                v @ (V::A(_) | V::Strings(_) | V::Args(_)) => {
                    let items = spread(v)?;
                    self.take_list(items.len())?;
                    let l = List(Rc::new(RefCell::new(items)));
                    self.lists.push(l.clone());
                    V::List(l)
                }
                v => v,
            },
            Expr::Arr(items) => {
                // A one-number property in an array reads as its number (a
                // vector one stays the property, which is not an array).
                // Numbers make a number array, anything else a general one.
                let mut items = self.args(items)?;
                for v in &mut items {
                    if matches!(v, V::Prop(_) | V::Own | V::Key(..))
                        && let n @ V::N(_) = self.val(v.clone())?
                    {
                        *v = n;
                    }
                }
                array_of(items)
            }
            Expr::Iter(e) => match self.eval(e)? {
                v @ (V::A(_) | V::Args(_) | V::Strings(_) | V::List(_)) => v,
                // A property, a number …: JS's TypeError (AE's wording there).
                _ => return None,
            },
            Expr::Elem(e, i) => match self.eval(e)? {
                V::List(l) => l.0.borrow().get(*i).cloned().unwrap_or(V::Undef),
                V::A(a) => a.get(*i).map_or(V::Undef, |n| V::N(*n)),
                V::Args(a) => a.get(*i).cloned().unwrap_or(V::Undef),
                V::Strings(a) => a.get(*i).map_or(V::Undef, |s| V::S(s.clone())),
                _ => return None,
            },
            Expr::Rest(e, i) => match self.eval(e)? {
                V::List(l) => array_of(l.0.borrow().get(*i..).unwrap_or_default().to_vec()),
                V::A(a) => V::A(a.get(*i..).unwrap_or_default().into()),
                V::Args(a) => V::Args(a.get(*i..).unwrap_or_default().into()),
                V::Strings(a) => V::Strings(a.get(*i..).unwrap_or_default().into()),
                _ => return None,
            },
            Expr::IfUndef(e, d) => match self.eval(e)? {
                V::Undef => self.eval(d)?,
                v => v,
            },
            Expr::Seq(items) => {
                let mut last = V::Undef;
                for e in items {
                    last = self.eval(e)?;
                }
                last
            }
            // Only in arguments and array literals.
            Expr::Spread(_) => return None,
            Expr::Neg(a) => {
                let v = self.eval(a)?;
                match self.operand(v)? {
                    V::N(n) => V::N(-n),
                    V::A(a) => V::A(a.into_iter().map(|x| -x).collect()),
                    _ => return None,
                }
            }
            Expr::Not(a) => V::B(!truthy(&self.eval(a)?)),
            Expr::Bin(_, a, _) if matches!(**a, Expr::Bin(..)) => {
                let mut rest: SmallVec<[(Op, &Expr); 8]> = SmallVec::new();
                let mut first = e;
                while let Expr::Bin(op, a, b) = first {
                    rest.push((*op, &**b));
                    first = a;
                }
                let mut v = self.eval(first)?;
                for (op, b) in rest.into_iter().rev() {
                    let b = self.eval(b)?;
                    v = self.binary(op, v, b)?;
                }
                v
            }
            Expr::Bin(op, a, b) => {
                let (a, b) = (self.eval(a)?, self.eval(b)?);
                self.binary(*op, a, b)?
            }
            Expr::Cmp(op, a, b) => {
                let (a, b) = (self.eval(a)?, self.eval(b)?);
                let object = |v: &V| matches!(v, V::Prop(_) | V::Own | V::Key(..));
                let primitive =
                    |v: &V| matches!(v, V::N(_) | V::B(_) | V::S(_) | V::Undef | V::Null);
                match op {
                    // An AE object is never `===` a number or string.
                    Cmp::StrictEq | Cmp::StrictNe
                        if (object(&a) && primitive(&b)) || (primitive(&a) && object(&b)) =>
                    {
                        V::B(*op == Cmp::StrictNe)
                    }
                    Cmp::StrictEq | Cmp::StrictNe => V::B(compare(*op, &a, &b)?),
                    // `==` and `<` … read an AE object as its value
                    // (`checkbox == 1`).
                    _ => {
                        let a = if object(&a) { self.val(a)? } else { a };
                        let b = if object(&b) { self.val(b)? } else { b };
                        V::B(compare(*op, &a, &b)?)
                    }
                }
            }
            Expr::Logic(_, a, _) if matches!(**a, Expr::Logic(..)) => {
                let mut rest: SmallVec<[(bool, &Expr); 8]> = SmallVec::new();
                let mut first = e;
                while let Expr::Logic(and, a, b) = first {
                    rest.push((*and, &**b));
                    first = a;
                }
                let mut v = self.eval(first)?;
                for (and, b) in rest.into_iter().rev() {
                    if truthy(&v) == and {
                        v = self.eval(b)?;
                    }
                }
                v
            }
            Expr::Logic(and, a, b) => {
                let a = self.eval(a)?;
                if truthy(&a) == *and { self.eval(b)? } else { a }
            }
            // (Above.)
            Expr::Cond(..) => return None,
            Expr::Index(a, i) => {
                let a = self.eval(a)?;
                let i = self.eval(i)?;
                if let V::Obj(o) = &a {
                    let key = key_of(&self.val(i)?)?;
                    return o.get(&key);
                }
                if let V::List(l) = &a {
                    let V::N(i) = self.val(i)? else {
                        return None;
                    };
                    // Out of range: `undefined`, which JS reports.
                    if i < 0.0 || i.fract() != 0.0 {
                        return None;
                    }
                    return l.0.borrow().get(i as usize).cloned();
                }
                let property = matches!(&a, V::Prop(_));
                let (a, V::N(i)) = (self.val(a)?, i) else {
                    return None;
                };
                // Out of range: `undefined`, which JS reports.
                if i < 0.0 || i.fract() != 0.0 {
                    return None;
                }
                match a {
                    V::A(a) => V::N(*a.get(i as usize)?),
                    V::Strings(a) => V::S(a.get(i as usize)?.clone()),
                    V::Args(a) => a.get(i as usize)?.clone(),
                    // A property of one number has one component.
                    V::N(n) if property && i == 0.0 => V::N(n),
                    _ => return None,
                }
            }
            Expr::Member(obj, m) => {
                let obj = self.eval(obj)?;
                self.member(obj, *m)?
            }
            Expr::Method(obj, m, args) => {
                let obj = self.eval(obj)?;
                self.method(m, obj, args)?
            }
            Expr::Invoke(callee, args) => match self.eval(callee)? {
                V::Func(f) => {
                    let args = self.args(args)?;
                    self.call(&f, args)?
                }
                // A Layer Control's parameter is a layer (or null).
                V::Effect(c, l, path, false) => {
                    let attr = env.param(c, l, &path, self.which(args)?.as_ref())?;
                    V::Prop(PropRef {
                        comp: c,
                        layer: l,
                        prim: Some(path),
                        attr,
                    })
                }
                _ => return None,
            },
            Expr::Call(fun, args) => match fun {
                Fun::Linear => interp(|f| f, self.operands(args)?)?,
                Fun::Ease => interp(|f| f * f * (3.0 - 2.0 * f), self.operands(args)?)?,
                Fun::EaseIn => interp(|f| f * f * (2.0 - f), self.operands(args)?)?,
                Fun::EaseOut => interp(|f| f * (1.0 + f - f * f), self.operands(args)?)?,
                Fun::Wiggle => {
                    self.unsteady();
                    let args = self.nums(args)?;
                    wiggle(env, self.now, self.offset_seed(env.seed()), &args)?
                }
                Fun::Loop(out, by_duration) => {
                    self.unsteady();
                    let vals = args
                        .iter()
                        .map(|a| self.eval(a))
                        .collect::<Option<Vec<V>>>()?;
                    looped(env, self.now, *out, *by_duration, &vals)?
                }
                Fun::Math(f) => V::N(math(*f, &self.nums(args)?)?),
                Fun::DegToRad => V::N(*self.nums(args)?.first()? * std::f64::consts::PI / 180.0),
                Fun::RadToDeg => V::N(*self.nums(args)?.first()? * 180.0 / std::f64::consts::PI),
                Fun::Clamp => {
                    let [v, lo, hi] = <[V; 3]>::try_from(self.operands(args)?).ok()?;
                    clamp(v, lo, hi)?
                }
                Fun::Length => {
                    let mut vals = self.operands(args)?.into_iter();
                    let a = vals.next()?;
                    let a = match vals.next() {
                        Some(b) => bin(Op::Sub, a, b)?,
                        None => a,
                    };
                    if vals.next().is_some() {
                        return None;
                    }
                    match a {
                        V::N(n) => V::N(n.abs()),
                        V::A(a) => V::N(a.iter().map(|x| x * x).sum::<f64>().sqrt()),
                        _ => return None,
                    }
                }
                Fun::Add | Fun::Sub | Fun::Mul => {
                    let [a, b] = <[V; 2]>::try_from(self.operands(args)?).ok()?;
                    let op = match fun {
                        Fun::Add => Op::Add,
                        Fun::Sub => Op::Sub,
                        _ => Op::Mul,
                    };
                    bin(op, a, b)?
                }
                Fun::Div => {
                    // div() refuses a division by zero (AE's error); `/` does not.
                    let [a, b] = <[V; 2]>::try_from(self.operands(args)?).ok()?;
                    match bin(Op::Div, a, b)? {
                        V::N(x) if !x.is_finite() => return None,
                        v => v,
                    }
                }
                Fun::Random | Fun::GaussRandom => {
                    let args = self.operands(args)?;
                    self.draw(*fun == Fun::GaussRandom, args)?
                }
                Fun::Str => {
                    let [x] = &args[..] else {
                        return None;
                    };
                    let x = self.eval(x)?;
                    V::S(Arc::from(js_string(&self.val(x)?)?))
                }
                Fun::PosterizeTime => {
                    let [f] = &args[..] else {
                        return None;
                    };
                    let f = self.eval(f)?;
                    let V::N(f) = self.operand(f)? else {
                        return None;
                    };
                    self.unsteady();
                    if f >= 0.0 {
                        self.now = if f == 0.0 {
                            0.0
                        } else {
                            (self.now * f + 1e-9).floor() / f
                        };
                        self.reseed();
                    }
                    V::N(self.now)
                }
                Fun::FramesToTime => {
                    let (frames, fps) = match &self.nums(args)?[..] {
                        [frames] => (*frames, 1.0 / env.comp_facts(env.here().0)?.frame_duration),
                        [frames, fps] => (*frames, *fps),
                        _ => return None,
                    };
                    V::N(frames / fps)
                }
                Fun::TimeToFrames => {
                    if args.len() > 3 {
                        return None;
                    }
                    let mut nums = Vec::new();
                    for a in args.iter().take(2) {
                        let v = self.eval(a)?;
                        let V::N(n) = self.operand(v)? else {
                            return None;
                        };
                        nums.push(n);
                    }
                    let is_duration = match args.get(2) {
                        Some(a) => truthy(&self.eval(a)?),
                        None => false,
                    };
                    let facts = || env.comp_facts(env.here().0);
                    let t = match nums.first() {
                        Some(t) => *t,
                        None => {
                            self.unsteady();
                            self.now + facts()?.display_start
                        }
                    };
                    let fps = match nums.get(1) {
                        Some(fps) => *fps,
                        None => 1.0 / facts()?.frame_duration,
                    };
                    // Within a few ulps of a whole frame counts as it.
                    let mut f = t * fps;
                    let near = f.round();
                    if (f - near).abs() <= 4.0 * f64::EPSILON * f.abs().max(1.0) {
                        f = near;
                    }
                    V::N(if is_duration && f > 0.0 {
                        f.ceil()
                    } else {
                        f.floor()
                    })
                }
                Fun::FromCharCode => {
                    let units = self
                        .nums(args)?
                        .iter()
                        .map(|&x| to_uint32(x) as u16)
                        .collect::<Vec<_>>();
                    V::S(from_units(&units)?)
                }
                Fun::Noise => {
                    let [x] = &args[..] else {
                        return None;
                    };
                    let x = self.eval(x)?;
                    match self.operand(x)? {
                        V::N(x) => V::N(super::noise::noise(&[x])),
                        V::A(v) if (1..=3).contains(&v.len()) => V::N(super::noise::noise(&v)),
                        _ => return None,
                    }
                }
                Fun::SeedRandom => {
                    let (seed, timeless) = match &args[..] {
                        [s] => (s, None),
                        [s, t] => (s, Some(t)),
                        _ => return None,
                    };
                    let seed = self.eval(seed)?;
                    let V::N(seed) = self.operand(seed)? else {
                        return None;
                    };
                    let timeless = match timeless {
                        Some(t) => truthy(&self.eval(t)?),
                        None => false,
                    };
                    if seed.is_nan() {
                        return None;
                    }
                    self.rng.offset = number_seed(seed);
                    self.rng.timeless = timeless;
                    self.reseed();
                    V::Undef
                }
            },
        })
    }

    fn member(&self, obj: V, m: Member) -> Option<V> {
        let env = self.env;
        Some(match (obj, m) {
            (V::Layer(c, l), Member::Marker) => V::Markers(env.markers(c, Some(l))?),
            (V::Comp(c), Member::Marker) => V::Markers(env.markers(c, None)?),
            (V::Markers(m), Member::NumKeys) => V::N(m.list.len() as f64),
            (V::Marker(m, i), m2) => {
                let k = &m.list[i];
                match m2 {
                    Member::Time => V::N(m.time(i)),
                    Member::Index => V::N((i + 1) as f64),
                    Member::Duration => V::N(k.duration.as_seconds()),
                    Member::Value | Member::Comment => V::S(k.comment.clone()),
                    Member::Chapter => V::S(k.chapter.clone()),
                    Member::Url => V::S(k.url.clone()),
                    Member::FrameTarget => V::S(k.frame_target.clone()),
                    Member::CuePointName => V::S(k.cue_point_name.clone()),
                    Member::ProtectedRegion => V::B(k.protected_region),
                    Member::EventCuePoint => V::B(true),
                    _ => return None,
                }
            }
            (V::Rect(r), Member::Left) => V::N(r[0]),
            (V::Rect(r), Member::Top) => V::N(r[1]),
            (V::Rect(r), Member::Width) => V::N(r[2]),
            (V::Rect(r), Member::Height) => V::N(r[3]),
            (V::Layer(c, l) | V::Transform(c, l), Member::Named(name)) => V::Prop(PropRef {
                comp: c,
                layer: l,
                prim: None,
                attr: Attr::Static(lookup(TRANSFORM, name)?),
            }),
            (V::ShapeTransform(c, l, path), Member::Named(name)) => V::Prop(PropRef {
                comp: c,
                layer: l,
                prim: Some(path),
                attr: Attr::Static(lookup(SHAPE_TRANSFORM, name)?),
            }),
            (V::Shape(c, l, item), Member::Named(name)) => {
                let table = if item.kind == "ShapeOperator" {
                    OPERATOR_PROPS.iter().find(|(o, _)| *o == item.operator)
                } else {
                    SHAPE_PROPS.iter().find(|(k, _)| *k == item.kind)
                };
                V::Prop(PropRef {
                    comp: c,
                    layer: l,
                    prim: Some(item.path.clone()),
                    attr: Attr::Static(lookup(table?.1, name)?),
                })
            }
            (V::Shape(c, l, item), Member::Transform) if item.kind == "ShapeGroup" => {
                V::ShapeTransform(c, l, item.path.clone())
            }
            (V::Shape(_, _, item), Member::Name) => V::S(item.name.clone()),
            // Undefined on the layers that have none, as in AE.
            (V::Layer(c, l), Member::Text) => match env.layer_facts(c, l)?.kind {
                bae_model::LayerKind::Text => V::TextGroup(c, l),
                _ => V::Undef,
            },
            (V::Layer(c, l), Member::Content) => match env.layer_facts(c, l)?.kind {
                bae_model::LayerKind::Shape => return None,
                _ => V::Undef,
            },
            (V::Animator(c, l, a), Member::Property) => V::AnimatorProps(c, l, a),
            (V::Animator(_, _, a) | V::Selector(_, _, a), Member::Name) => V::S(a.name.clone()),
            (V::Animator(_, _, a) | V::Selector(_, _, a), Member::PropertyIndex) => {
                V::N(a.index as f64)
            }
            // A property not added to the animator is undefined (AE).
            (V::AnimatorProps(c, l, a), Member::Named(name)) => {
                let attr = lookup(ANIMATOR_PROPS, name)?;
                if !a.attrs.iter().any(|x| x == attr) {
                    return Some(V::Undef);
                }
                V::Prop(PropRef {
                    comp: c,
                    layer: l,
                    prim: Some(a.path.clone()),
                    attr: Attr::Static(attr),
                })
            }
            (V::Selector(c, l, s), Member::Named(name)) => {
                let (_, table) = SELECTOR_PROPS.iter().find(|(k, _)| *k == s.kind)?;
                match lookup(table, name) {
                    Some(attr) => V::Prop(PropRef {
                        comp: c,
                        layer: l,
                        prim: Some(s.path.clone()),
                        attr: Attr::Static(attr),
                    }),
                    None => V::Undef,
                }
            }
            (V::Selector(c, l, s), Member::Advanced) if s.kind == "range" => V::Advanced(c, l, s),
            (V::Advanced(c, l, s), Member::Named(name)) => {
                let prop = |attr: &'static str| PropRef {
                    comp: c,
                    layer: l,
                    prim: Some(s.path.clone()),
                    attr: Attr::Static(attr),
                };
                let attr = lookup(ADVANCED_PROPS, name)?;
                // Smoothness only for the Square shape (AE).
                if attr == "smoothness" && self.read(&prop("shape"), self.now)? != V::N(1.0) {
                    return Some(V::Undef);
                }
                V::Prop(prop(attr))
            }
            (V::TextGroup(c, l), Member::SourceText) => V::Prop(PropRef {
                comp: c,
                layer: l,
                prim: None,
                attr: Attr::Static("text:source"),
            }),
            (V::List(l), Member::Length) => V::N(l.0.borrow().len() as f64),
            (
                v @ (V::S(_) | V::A(_) | V::Strings(_) | V::Args(_) | V::Prop(_) | V::Own),
                Member::Length,
            ) => {
                match self.val(v)? {
                    V::S(s) => V::N(s.encode_utf16().count() as f64),
                    V::A(a) => V::N(a.len() as f64),
                    V::Strings(a) => V::N(a.len() as f64),
                    V::Args(a) => V::N(a.len() as f64),
                    // A property's `length` is 1 unless its value is a vector.
                    V::N(_) | V::B(_) => V::N(1.0),
                    _ => return None,
                }
            }
            (V::Layer(c, l), Member::Transform) => V::Transform(c, l),
            (V::Layer(_, l), Member::Index) => V::N((l + 1) as f64),
            (V::Layer(c, l), Member::Name) => V::S(env.layer_name(c, l)?),
            (
                V::Layer(c, l),
                m @ (Member::InPoint
                | Member::OutPoint
                | Member::StartTime
                | Member::Width
                | Member::Height),
            ) => {
                let f = env.layer_facts(c, l)?;
                // A layer's size is its source's, outside the comp.
                if matches!(m, Member::Width | Member::Height) {
                    self.unsteady();
                }
                V::N(match m {
                    Member::InPoint => f.in_point,
                    Member::OutPoint => f.out_point,
                    Member::StartTime => f.start_time,
                    Member::Width => f.size?[0],
                    _ => f.size?[1],
                })
            }
            (V::Own, Member::NumKeys) => V::N(env.key_count() as f64),
            (V::Key(t, _, _), Member::Time) => V::N(t),
            (V::Key(_, value, _), Member::Value) => unwrap(value),
            (V::Key(_, _, i), Member::Index) => V::N(i as f64),
            (V::Prop(p), Member::Value) => self.read(&p, self.now)?,
            (V::S(_) | V::N(_), Member::Value) => return None,
            (V::Own, Member::Value) => self.own(self.now),
            (V::Comp(c), m) => {
                let f = env.comp_facts(c)?;
                match m {
                    Member::Width => V::N(f.width),
                    Member::Height => V::N(f.height),
                    Member::Duration => V::N(f.duration),
                    Member::FrameDuration => V::N(f.frame_duration),
                    Member::NumLayers => V::N(f.num_layers as f64),
                    Member::PixelAspect => V::N(f.pixel_aspect),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
}

enum WhichOwned {
    Name(Arc<str>),
    Index(usize),
}

impl WhichOwned {
    fn as_ref(&self) -> Which<'_> {
        match self {
            WhichOwned::Name(s) => Which::Name(s),
            WhichOwned::Index(i) => Which::Index(*i),
        }
    }
}

/// JavaScript's truthiness; objects (layers, properties …) are true.
fn truthy(v: &V) -> bool {
    match v {
        V::N(n) => *n != 0.0 && !n.is_nan(),
        V::B(b) => *b,
        V::S(s) => !s.is_empty(),
        V::Undef | V::Null => false,
        _ => true,
    }
}

/// A comparison JS answers the same way for these operands; `None` for the
/// ones its conversions decide (objects, a string and a number).
fn compare(op: Cmp, a: &V, b: &V) -> Option<bool> {
    let n = |v: &V| match v {
        V::N(n) => Some(*n),
        V::B(b) => Some(f64::from(u8::from(*b))),
        V::Null => Some(0.0),
        V::Undef => Some(f64::NAN),
        _ => None,
    };
    Some(match op {
        Cmp::Lt | Cmp::Le | Cmp::Gt | Cmp::Ge => {
            if let (V::S(x), V::S(y)) = (a, b) {
                // UTF-16 code units, as JavaScript compares strings.
                let order = x.encode_utf16().cmp(y.encode_utf16());
                return Some(match op {
                    Cmp::Lt => order.is_lt(),
                    Cmp::Le => order.is_le(),
                    Cmp::Gt => order.is_gt(),
                    _ => order.is_ge(),
                });
            }
            let (x, y) = (n(a)?, n(b)?);
            match op {
                Cmp::Lt => x < y,
                Cmp::Le => x <= y,
                Cmp::Gt => x > y,
                _ => x >= y,
            }
        }
        Cmp::StrictEq | Cmp::StrictNe => {
            let same = match (a, b) {
                (V::N(x), V::N(y)) => x == y,
                (V::B(x), V::B(y)) => x == y,
                (V::S(x), V::S(y)) => x == y,
                (V::Undef, V::Undef) | (V::Null, V::Null) => true,
                (V::Obj(x), V::Obj(y)) => x == y,
                (V::List(x), V::List(y)) => x == y,
                (V::Obj(_) | V::List(_), V::N(_) | V::B(_) | V::S(_) | V::Undef | V::Null)
                | (V::N(_) | V::B(_) | V::S(_) | V::Undef | V::Null, V::Obj(_) | V::List(_)) => {
                    false
                }
                (
                    V::N(_) | V::B(_) | V::S(_) | V::Undef | V::Null,
                    V::N(_) | V::B(_) | V::S(_) | V::Undef | V::Null,
                ) => false,
                _ => return None,
            };
            same == (op == Cmp::StrictEq)
        }
        Cmp::Eq | Cmp::Ne => {
            let same = match (a, b) {
                (V::S(x), V::S(y)) => x == y,
                // `null == undefined`, and neither equals anything else.
                (V::Undef | V::Null, V::Undef | V::Null) => true,
                (V::Obj(x), V::Obj(y)) => x == y,
                (V::List(x), V::List(y)) => x == y,
                (V::Obj(_) | V::List(_), V::Undef | V::Null)
                | (V::Undef | V::Null, V::Obj(_) | V::List(_)) => false,
                (V::Undef | V::Null, V::N(_) | V::B(_) | V::S(_))
                | (V::N(_) | V::B(_) | V::S(_), V::Undef | V::Null) => false,
                _ => n(a)? == n(b)?,
            };
            same == (op == Cmp::Eq)
        }
    })
}

/// A property value as JS sees it: one component is a number.
fn unwrap(c: Nums) -> V {
    if c.len() == 1 { V::N(c[0]) } else { V::A(c) }
}

/// `$bm_sum` … for numbers, vectors and (`+`) two strings.
fn bin(op: Op, a: V, b: V) -> Option<V> {
    use V::*;
    Some(match (op, a, b) {
        (Op::Add, S(x), S(y)) => S(Arc::from(format!("{x}{y}"))),
        (Op::Add, N(x), N(y)) => N(x + y),
        (Op::Sub, N(x), N(y)) => N(x - y),
        (Op::Mul, N(x), N(y)) => N(x * y),
        (Op::Div, N(x), N(y)) => N(x / y),
        (Op::Rem, N(x), N(y)) => N(x % y),
        // $bm_sum / $bm_sub: a number goes to the first component.
        (Op::Add, A(mut a), N(y)) => {
            *a.first_mut()? += y;
            A(a)
        }
        (Op::Add, N(x), A(mut b)) => {
            *b.first_mut()? = x + b[0];
            A(b)
        }
        (Op::Sub, A(mut a), N(y)) => {
            *a.first_mut()? -= y;
            A(a)
        }
        (Op::Sub, N(x), A(mut b)) => {
            for (i, component) in b.iter_mut().enumerate() {
                *component = (if i == 0 { x } else { 0.0 }) - *component;
            }
            A(b)
        }
        (Op::Add | Op::Sub, A(a), A(b)) => {
            let n = a.len().max(b.len());
            let at = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
            A((0..n)
                .map(|i| {
                    if op == Op::Add {
                        at(&a, i) + at(&b, i)
                    } else {
                        at(&a, i) - at(&b, i)
                    }
                })
                .collect())
        }
        // $bm_mul; two vectors do not multiply (AE's error).
        (Op::Mul, A(a), N(y)) => A(a.into_iter().map(|x| x * y).collect()),
        (Op::Mul, N(x), A(b)) => A(b.into_iter().map(|y| x * y).collect()),
        // div(): a scalar divisor, and no division by zero (AE's error).
        (Op::Div, A(a), N(y)) => {
            let out: Nums = a.into_iter().map(|x| x / y).collect();
            if out.iter().any(|x| !x.is_finite()) {
                return None;
            }
            A(out)
        }
        _ => return None,
    })
}

/// `clamp` of the prelude: a scalar limit of a vector is `[limit, 0, 0 …]`.
fn clamp(v: V, lo: V, hi: V) -> Option<V> {
    let bound = |x: f64, l: f64, h: f64| x.max(l.min(h)).min(l.max(h));
    if let (V::N(x), V::N(l), V::N(h)) = (&v, &lo, &hi) {
        return Some(V::N(bound(*x, *l, *h)));
    }
    let len = |a: &V| match a {
        V::A(a) => Some(a.len()),
        V::N(_) => Some(0),
        _ => None,
    };
    let n = len(&v)?.max(len(&lo)?).max(len(&hi)?);
    let vec = matches!(v, V::A(_));
    let at = |a: &V, i: usize| match a {
        V::A(a) => a.get(i).copied().unwrap_or(0.0),
        V::N(_) if vec && i > 0 => 0.0,
        V::N(x) => *x,
        _ => 0.0,
    };
    Some(V::A(
        (0..n)
            .map(|i| bound(at(&v, i), at(&lo, i), at(&hi, i)))
            .collect(),
    ))
}

fn text_len(v: &V) -> usize {
    match v {
        V::S(s) => s.len(),
        _ => 0,
    }
}

/// `ToString` of a primitive as JavaScript writes it (`None`: an object or
/// vector, which the engines write differently).
fn js_string(v: &V) -> Option<String> {
    Some(match v {
        V::S(s) => s.to_string(),
        V::N(n) => number_to_string(*n),
        V::B(b) => b.to_string(),
        _ => return None,
    })
}

/// `Number.prototype.toString()`: the shortest digits that read back as `x`,
/// in decimal from 1e-6 up to 1e21, else in exponent form.
pub(crate) fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x < 0.0 {
        return format!("-{}", number_to_string(-x));
    }
    // Rust writes the shortest round-trip digits too: d.ddde±k.
    let e = format!("{x:e}");
    let (mantissa, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exp + 1;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let sign = if n > 0 { '+' } else { '-' };
        let e = (n - 1).abs();
        if k == 1 {
            format!("{digits}e{sign}{e}")
        } else {
            format!("{}.{}e{sign}{e}", &digits[..1], &digits[1..])
        }
    }
}

/// `Number.prototype.toFixed(digits)`: rounded to the nearest, an exact
/// half away from zero (JavaScript takes the larger `n`).
fn to_fixed(x: f64, digits: f64) -> Option<String> {
    let f = digits.trunc();
    if !(0.0..=100.0).contains(&f) {
        return None;
    }
    let f = f as usize;
    if x.is_nan() {
        return Some("NaN".into());
    }
    if x.abs() >= 1e21 {
        return Some(number_to_string(x));
    }
    let sign = if x < 0.0 { "-" } else { "" };
    let a = x.abs();
    let scaled = a * 10f64.powi(f as i32);
    let near_half = (scaled.fract() - 0.5).abs() < 1e-6;
    let body = if near_half {
        // Exactly a half? The exact decimal expansion says.
        let exact = format!("{a:.1100}");
        let (int, frac) = exact.split_once('.').unwrap_or((&exact, ""));
        let rest = &frac[f..];
        if rest.starts_with('5') && rest[1..].bytes().all(|b| b == b'0') {
            let mut kept: Vec<u8> = format!("{int}{}", &frac[..f]).into_bytes();
            let mut i = kept.len();
            loop {
                if i == 0 {
                    kept.insert(0, b'1');
                    break;
                }
                i -= 1;
                if kept[i] == b'9' {
                    kept[i] = b'0';
                } else {
                    kept[i] += 1;
                    break;
                }
            }
            let kept = String::from_utf8(kept).ok()?;
            let split = kept.len() - f;
            if f == 0 {
                kept
            } else {
                format!("{}.{}", &kept[..split], &kept[split..])
            }
        } else {
            format!("{a:.f$}")
        }
    } else {
        format!("{a:.f$}")
    };
    Some(format!("{sign}{body}"))
}

/// A string's UTF-16 code units (JavaScript's indices).
fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn from_units(u: &[u16]) -> Option<Arc<str>> {
    String::from_utf16(u).ok().map(Arc::from)
}

/// JavaScript's white space and line terminators (`trim`): not quite
/// Unicode's (U+FEFF is one, U+0085 is not).
fn js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\u{b}'
            | '\u{c}'
            | ' '
            | '\u{a0}'
            | '\u{feff}'
            | '\n'
            | '\r'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

/// JavaScript's `ToUint32`.
fn to_uint32(x: f64) -> u32 {
    if x.is_finite() {
        x.trunc().rem_euclid(4_294_967_296.0) as u32
    } else {
        0
    }
}

/// JavaScript's `ToIntegerOrInfinity` of an argument (`undefined` is 0).
fn int_arg(args: &[V], i: usize, default: f64) -> Option<f64> {
    match args.get(i) {
        None => Some(default),
        Some(V::N(n)) if n.is_nan() => Some(0.0),
        Some(V::N(n)) => Some(n.trunc()),
        Some(_) => None,
    }
}

/// The longest string `padStart`/`repeat` build here (in UTF-16 units or
/// bytes).
const BUILT_MAX: f64 = (1 << 24) as f64;

/// A number's or string's method.
fn string_method(f: StrFn, obj: V, args: &[V]) -> Option<V> {
    let clamp = |x: f64, len: usize| x.max(0.0).min(len as f64) as usize;
    let rel = |x: f64, len: usize| {
        if x < 0.0 {
            (len as f64 + x).max(0.0) as usize
        } else {
            x.min(len as f64) as usize
        }
    };
    Some(match (f, obj) {
        (StrFn::ToFixed, V::N(x)) => V::S(Arc::from(to_fixed(x, int_arg(args, 0, 0.0)?)?)),
        (StrFn::ToString, v @ (V::N(_) | V::B(_) | V::S(_))) if args.is_empty() => {
            V::S(Arc::from(js_string(&v)?))
        }
        (StrFn::ToUpperCase, V::S(s)) => V::S(Arc::from(s.to_uppercase())),
        (StrFn::ToLowerCase, V::S(s)) => V::S(Arc::from(s.to_lowercase())),
        (StrFn::CharAt, V::S(s)) => {
            let u = units(&s);
            let i = int_arg(args, 0, 0.0)?;
            if i < 0.0 || i >= u.len() as f64 {
                V::S(Arc::from(""))
            } else {
                V::S(from_units(&u[i as usize..i as usize + 1])?)
            }
        }
        (StrFn::Substring, V::S(s)) => {
            let u = units(&s);
            let a = clamp(int_arg(args, 0, 0.0)?, u.len());
            let b = clamp(int_arg(args, 1, u.len() as f64)?, u.len());
            V::S(from_units(&u[a.min(b)..a.max(b)])?)
        }
        (StrFn::Slice, V::S(s)) => {
            let u = units(&s);
            let a = rel(int_arg(args, 0, 0.0)?, u.len());
            let b = rel(int_arg(args, 1, u.len() as f64)?, u.len());
            V::S(from_units(if a < b { &u[a..b] } else { &[] })?)
        }
        (StrFn::Substr, V::S(s)) => {
            let u = units(&s);
            let a = rel(int_arg(args, 0, 0.0)?, u.len());
            let n = int_arg(args, 1, f64::INFINITY)?.max(0.0);
            let b = (a as f64 + n).min(u.len() as f64) as usize;
            V::S(from_units(&u[a..b.max(a)])?)
        }
        (StrFn::Trim, V::S(s)) if args.is_empty() => V::S(Arc::from(s.trim_matches(js_space))),
        (StrFn::LastIndexOf, V::S(s)) => {
            let V::S(needle) = args.first()? else {
                return None;
            };
            // From the end unless a number says where (NaN: the end too).
            let from = match args.get(1) {
                None | Some(V::Undef) => f64::INFINITY,
                Some(V::N(x)) if x.is_nan() => f64::INFINITY,
                Some(V::N(x)) => x.trunc(),
                Some(_) => return None,
            };
            let (u, n) = (units(&s), units(needle));
            let start = from.max(0.0).min(u.len() as f64) as usize;
            let found = (0..=start.min(u.len().saturating_sub(n.len())))
                .rev()
                .find(|&i| i + n.len() <= u.len() && u[i..i + n.len()] == n[..]);
            V::N(found.map_or(-1.0, |i| i as f64))
        }
        (StrFn::Replace, V::S(s)) => {
            let [V::S(pattern), V::S(with)] = args else {
                return None;
            };
            if with.contains('$') {
                return None;
            }
            let (u, p) = (units(&s), units(pattern));
            match (0..=u.len().saturating_sub(p.len())).find(|&i| u[i..].starts_with(&p)) {
                Some(i) => {
                    let mut out = u[..i].to_vec();
                    out.extend(with.encode_utf16());
                    out.extend_from_slice(&u[i + p.len()..]);
                    V::S(from_units(&out)?)
                }
                _ => V::S(s),
            }
        }
        (StrFn::Split, V::S(s)) => {
            // (Each part is kept in memory of its own.)
            if s.len() > 1 << 20 {
                return None;
            }
            let limit = match args.get(1) {
                None | Some(V::Undef) => usize::MAX,
                Some(V::N(x)) => to_uint32(*x) as usize,
                Some(_) => return None,
            };
            let u = units(&s);
            let parts: Vec<Arc<str>> = match args.first() {
                None | Some(V::Undef) => vec![s.clone()],
                Some(V::S(sep)) if sep.is_empty() => u
                    .iter()
                    .map(|c| from_units(std::slice::from_ref(c)))
                    .collect::<Option<_>>()?,
                Some(V::S(sep)) => {
                    let sep = units(sep);
                    let (mut out, mut start, mut i) = (Vec::new(), 0, 0);
                    while i + sep.len() <= u.len() {
                        if u[i..].starts_with(&sep) {
                            out.push(from_units(&u[start..i])?);
                            i += sep.len();
                            start = i;
                        } else {
                            i += 1;
                        }
                    }
                    out.push(from_units(&u[start..])?);
                    out
                }
                Some(_) => return None,
            };
            V::Strings(parts.into_iter().take(limit).collect())
        }
        (
            StrFn::IndexOf | StrFn::LastIndexOf | StrFn::Includes | StrFn::Slice | StrFn::Concat,
            v @ (V::A(_) | V::Strings(_) | V::Args(_)),
        ) => array_method(f, v, args)?,
        (StrFn::Join, v @ (V::Strings(_) | V::A(_) | V::Args(_))) => {
            let sep: Arc<str> = match args.first() {
                None | Some(V::Undef) => Arc::from(","),
                Some(V::S(sep)) => sep.clone(),
                Some(_) => return None,
            };
            let length: usize = match &v {
                V::Strings(a) => a.iter().map(|s| s.len() + sep.len()).sum(),
                V::Args(a) => a.iter().map(|v| text_len(v) + sep.len()).sum(),
                V::A(a) => a.len() * sep.len(),
                _ => 0,
            };
            if length as f64 > BUILT_MAX {
                return None;
            }
            let items: Vec<String> = match v {
                V::Strings(a) => a.iter().map(|s| s.to_string()).collect(),
                V::A(a) => a.iter().map(|x| number_to_string(*x)).collect(),
                // `null` and `undefined` join as empty.
                V::Args(a) => a
                    .iter()
                    .map(|x| match x {
                        V::Undef | V::Null => Some(String::new()),
                        x => js_string(x),
                    })
                    .collect::<Option<_>>()?,
                _ => return None,
            };
            V::S(Arc::from(items.join(&sep)))
        }
        (StrFn::Includes | StrFn::StartsWith | StrFn::EndsWith, V::S(s)) => {
            let V::S(needle) = args.first()? else {
                return None;
            };
            let (u, n) = (units(&s), units(needle));
            V::B(match f {
                StrFn::Includes => {
                    let from = clamp(int_arg(args, 1, 0.0)?, u.len());
                    (from..=u.len()).any(|i| u[i..].starts_with(&n))
                }
                StrFn::StartsWith => u[clamp(int_arg(args, 1, 0.0)?, u.len())..].starts_with(&n),
                _ => u[..clamp(int_arg(args, 1, u.len() as f64)?, u.len())].ends_with(&n),
            })
        }
        (StrFn::PadStart | StrFn::PadEnd, V::S(s)) => {
            let u = units(&s);
            let target = int_arg(args, 0, 0.0)?;
            let fill = match args.get(1) {
                None | Some(V::Undef) => vec![u16::from(b' ')],
                Some(V::S(fill)) => units(fill),
                Some(_) => return None,
            };
            if target <= u.len() as f64 || fill.is_empty() {
                return Some(V::S(s));
            }
            // Past this JavaScript's string limit decides.
            if target > BUILT_MAX {
                return None;
            }
            let pad: Vec<u16> = fill
                .into_iter()
                .cycle()
                .take(target as usize - u.len())
                .collect();
            V::S(from_units(&if f == StrFn::PadStart {
                [pad, u].concat()
            } else {
                [u, pad].concat()
            })?)
        }
        (StrFn::Repeat, V::S(s)) => {
            let n = int_arg(args, 0, 0.0)?;
            // A negative or infinite count is JavaScript's RangeError.
            if n < 0.0 || s.len() as f64 * n > BUILT_MAX || n.is_infinite() {
                return None;
            }
            V::S(Arc::from(s.repeat(n as usize)))
        }
        (StrFn::CharCodeAt, V::S(s)) => {
            let u = units(&s);
            let i = int_arg(args, 0, 0.0)?;
            V::N(if i < 0.0 || i >= u.len() as f64 {
                f64::NAN
            } else {
                f64::from(u[i as usize])
            })
        }
        (StrFn::Concat, V::S(s)) => {
            if args.iter().map(text_len).sum::<usize>() as f64 > BUILT_MAX {
                return None;
            }
            let mut out = s.to_string();
            for a in args {
                out.push_str(&js_string(a)?);
            }
            V::S(Arc::from(out))
        }
        (StrFn::IndexOf, V::S(s)) => {
            let V::S(needle) = args.first()? else {
                return None;
            };
            let (u, n) = (units(&s), units(needle));
            let from = clamp(int_arg(args, 1, 0.0)?, u.len());
            let found = (from..=u.len().saturating_sub(n.len()))
                .find(|&i| i + n.len() <= u.len() && u[i..i + n.len()] == n[..]);
            V::N(found.map_or(-1.0, |i| i as f64))
        }
        _ => return None,
    })
}

/// An index into a list: a whole number below its length (`append`: or at
/// it). Anything else JS decides (properties, holes).
fn list_index(l: &List, i: &V, append: bool) -> Option<usize> {
    let V::N(i) = *i else {
        return None;
    };
    let len = l.0.borrow().len() as f64;
    (i >= 0.0 && i.fract() == 0.0 && (i < len || (append && i == len))).then_some(i as usize)
}

/// An array of these values: numbers or strings when all are.
fn array_of(items: Vec<V>) -> V {
    if items.iter().all(|v| matches!(v, V::N(_))) {
        V::A(
            items
                .into_iter()
                .map(|v| if let V::N(n) = v { n } else { 0.0 })
                .collect(),
        )
    } else if !items.is_empty() && items.iter().all(|v| matches!(v, V::S(_))) {
        V::Strings(
            items
                .into_iter()
                .map(|v| if let V::S(s) = v { s } else { Arc::from("") })
                .collect(),
        )
    } else {
        V::Args(items.into())
    }
}

/// An array's `indexOf`, `lastIndexOf`, `includes`, `slice`, `concat`.
fn array_method(f: StrFn, arr: V, args: &[V]) -> Option<V> {
    let items = spread(arr)?;
    let n = items.len();
    let rel = |x: f64| {
        if x < 0.0 {
            (n as f64 + x).max(0.0) as usize
        } else {
            x.min(n as f64) as usize
        }
    };
    Some(match f {
        StrFn::IndexOf | StrFn::Includes => {
            let needle = args.first().cloned().unwrap_or(V::Undef);
            let from = rel(int_arg(args, 1, 0.0)?);
            // `includes` finds NaN (SameValueZero); `indexOf` is `===`.
            let nan = f == StrFn::Includes && matches!(needle, V::N(x) if x.is_nan());
            let mut found = None;
            for (i, x) in items.iter().enumerate().skip(from) {
                if (nan && matches!(x, V::N(y) if y.is_nan()))
                    || compare(Cmp::StrictEq, x, &needle)?
                {
                    found = Some(i);
                    break;
                }
            }
            if f == StrFn::Includes {
                V::B(found.is_some())
            } else {
                V::N(found.map_or(-1.0, |i| i as f64))
            }
        }
        StrFn::LastIndexOf => {
            let needle = args.first().cloned().unwrap_or(V::Undef);
            let from = match args.get(1) {
                None => n as f64 - 1.0,
                Some(_) => {
                    let x = int_arg(args, 1, 0.0)?;
                    if x < 0.0 {
                        n as f64 + x
                    } else {
                        x.min(n as f64 - 1.0)
                    }
                }
            };
            let mut found = -1.0;
            if from >= 0.0 {
                for i in (0..=from as usize).rev() {
                    if compare(Cmp::StrictEq, &items[i], &needle)? {
                        found = i as f64;
                        break;
                    }
                }
            }
            V::N(found)
        }
        StrFn::Slice => {
            let a = rel(int_arg(args, 0, 0.0)?);
            let b = rel(int_arg(args, 1, n as f64)?);
            array_of(items.get(a..b.max(a)).unwrap_or_default().to_vec())
        }
        StrFn::Concat => {
            let mut out = items;
            for a in args {
                match a {
                    V::A(_) | V::Strings(_) | V::Args(_) => out.extend(spread(a.clone())?),
                    v => out.push(v.clone()),
                }
            }
            array_of(out)
        }
        _ => return None,
    })
}

/// A spread value's elements: an array's (anything else is JS's TypeError).
fn spread(v: V) -> Option<Vec<V>> {
    Some(match v {
        V::List(l) => l.0.borrow().clone(),
        V::A(a) => a.into_iter().map(V::N).collect(),
        V::Args(a) => a.to_vec(),
        V::Strings(a) => a.iter().map(|s| V::S(s.clone())).collect(),
        _ => return None,
    })
}

/// `__numberSeed`: an int32 as itself, any other number by its bits.
fn number_seed(x: f64) -> u32 {
    if x == f64::from(x as i32) {
        return x as i32 as u32;
    }
    let bits = x.to_bits();
    hash((bits >> 32) as u32, bits as u32)
}

fn num(v: &V) -> Option<f64> {
    match v {
        V::N(n) => Some(*n),
        _ => None,
    }
}

/// JavaScript's Math.round (halves round up).
fn js_round(x: f64) -> f64 {
    let r = x.floor();
    // (-0.4 is -0.)
    if x - r >= 0.5 {
        (r + 1.0).copysign(x)
    } else {
        r
    }
}

fn math(f: MathFn, args: &[f64]) -> Option<f64> {
    use MathFn::*;
    let a = |i: usize| args.get(i).copied();
    Some(match f {
        Abs => a(0)?.abs(),
        Floor => a(0)?.floor(),
        Ceil => a(0)?.ceil(),
        Round => js_round(a(0)?),
        Sqrt => a(0)?.sqrt(),
        Sin => a(0)?.sin(),
        Cos => a(0)?.cos(),
        Tan => a(0)?.tan(),
        Asin => a(0)?.asin(),
        Acos => a(0)?.acos(),
        Atan => a(0)?.atan(),
        Atan2 => a(0)?.atan2(a(1)?),
        Exp => a(0)?.exp(),
        Log => a(0)?.ln(),
        Pow => a(0)?.powf(a(1)?),
        Min => args.iter().copied().fold(f64::INFINITY, f64::min),
        Max => args.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    })
}

/// `__hash` of the prelude (32-bit integer mixing, as `Math.imul`).
/// Seeds `gaussRandom`'s generator from `random()`'s seed.
pub(crate) const GAUSS_SALT: u32 = 0x6a09_e667;

pub(crate) fn hash(a: u32, b: u32) -> u32 {
    let mut h = a ^ b.wrapping_add(0x9e37_79b9).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

fn interp(shape: fn(f64) -> f64, args: Vec<V>) -> Option<V> {
    let (t, t0, t1, v1, v2) = match args.len() {
        3 => {
            let mut it = args.into_iter();
            (num(&it.next()?)?, 0.0, 1.0, it.next()?, it.next()?)
        }
        5 => {
            let mut it = args.into_iter();
            (
                num(&it.next()?)?,
                num(&it.next()?)?,
                num(&it.next()?)?,
                it.next()?,
                it.next()?,
            )
        }
        _ => return None,
    };
    // An empty range gives the first value (AE: linear(0.5, 0, 0, 10, 20) is 10).
    if t0 == t1 {
        return Some(v1);
    }
    let (t0, t1) = if t0 > t1 { (t1, t0) } else { (t0, t1) };
    let f = (t - t0) / (t1 - t0);
    let p = shape(f.clamp(0.0, 1.0));
    let delta = bin(Op::Sub, v2, v1.clone())?;
    bin(Op::Add, v1, bin(Op::Mul, delta, V::N(p))?)
}

/// One dimension of `wiggle` at `x` (time × frequency): AE adds octave k
/// as the noise at 2^k × (x + phase), weighted by amp_mult^k. The phase and
/// the noise's other two coordinates come from the seed; the second one is
/// a whole number (AE 26: that gives its spread, 0.417 × amp for one octave).
pub(super) fn wiggle_noise(seed: u32, dim: u32, x: f64, octaves: f64, mult: f64) -> f64 {
    let h = hash(seed, dim);
    let coordinate = |salt: u32| f64::from(hash(h, salt)) / 4_294_967_296.0 * 4096.0;
    let (phase, y, z) = (coordinate(1), coordinate(2).floor(), coordinate(3));
    let (mut sum, mut amplitude, mut scale) = (0.0, 1.0, 1.0);
    // More than 53 doublings exceed the precision of a double's mantissa.
    for _ in 0..(octaves as u32).clamp(1, 53) {
        sum += super::noise::lattice([scale * (x + phase), y, z]) * amplitude;
        amplitude *= mult;
        scale *= 2.0;
    }
    sum
}

/// `wiggle` of the prelude; `seed`: the property's, through `seedRandom`'s
/// offset.
fn wiggle(env: &dyn Env, t: f64, seed: u32, args: &[f64]) -> Option<V> {
    let (freq, amp) = (*args.first()?, *args.get(1)?);
    let octaves = args.get(2).copied().unwrap_or(1.0);
    let mult = args.get(3).copied().unwrap_or(0.5);
    if args.len() > 4 {
        return None;
    }
    let w = |dim| wiggle_noise(seed, dim, t * freq, octaves, mult) * amp;
    Some(match unwrap(env.pre(t)) {
        V::N(x) => V::N(x + w(0)),
        V::A(a) => V::A(
            a.into_iter()
                .enumerate()
                .map(|(i, x)| x + w(i as u32))
                .collect(),
        ),
        _ => return None,
    })
}

/// `__loop` of the prelude.
fn looped(env: &dyn Env, t: f64, mut out: bool, by_duration: bool, args: &[V]) -> Option<V> {
    let kind = match args.first() {
        None => "cycle".to_owned(),
        Some(V::S(s)) => s.to_string(),
        Some(_) => return None,
    };
    let n = match args.get(1) {
        None => 0.0,
        Some(V::N(n)) => *n,
        Some(_) => return None,
    };
    if !matches!(kind.as_str(), "cycle" | "continue" | "offset" | "pingpong") {
        return None;
    }
    // An error, which JavaScript words.
    if kind == "continue" && args.len() > 1 {
        return None;
    }
    let (num_keys, mut duration) = if by_duration {
        (0.0, Some(n))
    } else {
        (n, None)
    };
    let keys = env.key_count();
    // The last keyframe of a layer that runs backwards is the comp's first: after it is before
    // that, and a number of seconds back from it is ahead of it (AE 26.2.1).
    let backwards = keys > 1 && env.key(0)?.0 > env.key(keys - 1)?.0;
    if backwards {
        out = !out;
        duration = duration.map(|d| -d);
    }
    let at = |i: usize| {
        let i = if backwards { keys - 1 - i } else { i };
        env.key(i).map(|(t, _)| t)
    };
    let pre = |t: f64| unwrap(env.pre(t));
    if keys < 2 {
        return Some(pre(t));
    }
    let count = keys as f64;
    let pick = |k: f64| (k > 0.0 && k < count).then_some(k as usize);
    let (first, last);
    if out {
        last = at(keys - 1)?;
        first = match duration {
            Some(0.0) => env.bounds().0,
            Some(d) => last - d,
            _ => at(pick(num_keys).map_or(0, |k| keys - 1 - k))?,
        };
        if t <= last {
            return Some(pre(t));
        }
    } else {
        first = at(0)?;
        last = match duration {
            Some(0.0) => env.bounds().1,
            Some(d) => first + d,
            _ => at(pick(num_keys).unwrap_or(keys - 1))?,
        };
        if t >= first {
            return Some(pre(t));
        }
    }
    let span = last - first;
    if span <= 0.0 {
        return Some(pre(t));
    }
    if kind == "continue" {
        let vel = |at: f64| unwrap(env.pre_velocity(at));
        return if out {
            bin(
                Op::Add,
                pre(last),
                bin(Op::Mul, vel(last - 0.001), V::N(t - last))?,
            )
        } else {
            bin(
                Op::Sub,
                pre(first),
                bin(Op::Mul, vel(first + 0.001), V::N(first - t))?,
            )
        };
    }
    let rel = if out { t - first } else { last - t };
    let cycles = (rel / span).floor();
    let r = rel - cycles * span;
    if kind == "pingpong" {
        let forward = cycles % 2.0 == 0.0;
        let local = match (out, forward) {
            (true, true) | (false, false) => first + r,
            _ => last - r,
        };
        return Some(pre(local));
    }
    let v = pre(if out { first + r } else { last - r });
    if kind == "offset" {
        let delta = bin(Op::Sub, pre(last), pre(first))?;
        let shift = bin(Op::Mul, delta, V::N(cycles))?;
        return bin(if out { Op::Add } else { Op::Sub }, v, shift);
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use bae_model::{
        AttrSpec, AuthorId, Expression, Keyframe, Op, PrimPath, PrimType, Time, Value,
    };

    use super::Fast;

    fn p(s: &str) -> PrimPath {
        PrimPath::new(s).unwrap()
    }

    /// Every shape the fast path takes gives exactly what JavaScript gives, on
    /// 2D and 3D layers, keyframed and static properties, inside and outside
    /// the keyframes.
    #[test]
    fn fast_path_equals_javascript() {
        const ROT: &str = "transform:rotation";
        const POS: &str = "transform:position";
        const OP: &str = "transform:opacity";
        const SCALE: &str = "transform:scale";
        let exprs: &[(&str, &str)] = &[
            (ROT, "time*1000"),
            (ROT, "value + time * 36"),
            (ROT, "-value * 2 + 7 % 3"),
            (POS, "value + [10, 20]"),
            (POS, "[value[0], 100]"),
            (POS, "wiggle(2, 30)"),
            (ROT, "wiggle(3, 10, 3, 0.7)"),
            (SCALE, "wiggle(1.5, 12)"),
            (ROT, "loopOut()"),
            (ROT, "loopOut('pingpong')"),
            (POS, "loopOut('offset')"),
            (POS, "loopOut('continue')"),
            (ROT, "loopIn('cycle')"),
            (ROT, "loopIn('continue')"),
            (ROT, "loopOut('cycle', 1)"),
            (ROT, "loopOutDuration('pingpong', 1.5)"),
            (OP, "linear(time, 1, 3, 0, 150)"),
            (POS, "ease(time, 0, 2, [0, 0], [300, 200])"),
            (ROT, "easeIn(time, 0, 4, 10, 80)"),
            (ROT, "easeOut(time, 4, 0, 10, 80)"),
            (ROT, "Math.sin(time * 2) * 50 + value"),
            (ROT, "Math.max(Math.abs(value), 30) + Math.floor(time)"),
            (
                ROT,
                "radiansToDegrees(Math.atan2(1, 2)) + degreesToRadians(90)",
            ),
            (OP, "value * 2"),
        ];
        let mut stage = bae_model::Stage::new();
        stage
            .transact(&AuthorId::new("user:test").unwrap(), "build", |tx| {
                let create = |tx: &mut bae_model::Transaction<'_>, path: &str, ty| {
                    tx.apply(Op::CreatePrim {
                        path: p(path),
                        specifier: Default::default(),
                        prim_type: Some(ty),
                        index: None,
                    })
                };
                let set = |tx: &mut bae_model::Transaction<'_>, path: &str, attr: &str, spec| {
                    tx.apply(Op::SetAttr {
                        path: p(path),
                        attr: attr.into(),
                        spec: Some(spec),
                    })
                };
                create(tx, "/comps", PrimType::FOLDER)?;
                create(tx, "/comps/main", PrimType::COMP)?;
                set(
                    tx,
                    "/comps/main",
                    "duration",
                    AttrSpec::with_value(Value::Time(Time::from_seconds(10.0))),
                )?;
                create(tx, "/comps/main/layers", PrimType::FOLDER)?;
                for three_d in [false, true] {
                    for (i, (attr, src)) in exprs.iter().enumerate() {
                        let l = format!("/comps/main/layers/l{i}_{three_d}");
                        create(tx, &l, PrimType::LAYER)?;
                        set(
                            tx,
                            &l,
                            "kind",
                            AttrSpec::with_value(Value::Enum("solid".into())),
                        )?;
                        set(
                            tx,
                            &l,
                            "three_d",
                            AttrSpec::with_value(Value::Bool(three_d)),
                        )?;
                        let mut rot = AttrSpec::default();
                        let mut pos = AttrSpec::default();
                        for (t, r, xy) in [
                            (1.0, 0.0, [0.0, 0.0]),
                            (2.0, 90.0, [100.0, 50.0]),
                            (3.0, 45.0, [30.0, 80.0]),
                        ] {
                            rot.keyframes
                                .insert(Time::from_seconds(t), Keyframe::linear(r));
                            pos.keyframes.insert(
                                Time::from_seconds(t),
                                Keyframe::linear(Value::Vec3([xy[0], xy[1], 5.0])),
                            );
                        }
                        let mut specs = vec![
                            (ROT, rot),
                            (POS, pos),
                            (OP, AttrSpec::with_value(Value::Float(80.0))),
                            (
                                SCALE,
                                AttrSpec::with_value(Value::Vec3([100.0, 90.0, 100.0])),
                            ),
                        ];
                        for (a, spec) in &mut specs {
                            if a == attr {
                                spec.expression = Some(Expression::new(*src));
                            }
                        }
                        for (a, spec) in specs {
                            set(tx, &l, a, spec)?;
                        }
                    }
                }
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
        for (_, src) in exprs {
            assert!(Fast::compile(src).is_some(), "fast: {src}");
        }
        let run = |no_fast: bool, t: f64| {
            super::super::set_compiled_expressions(!no_fast);
            super::super::FAST_HITS.with(|c| c.set(0));
            let ec =
                crate::evaluate_comp(&stage, &p("/comps/main"), Time::from_seconds(t)).unwrap();
            super::super::set_compiled_expressions(true);
            let hits = super::super::FAST_HITS.with(std::cell::Cell::get);
            assert_eq!(
                hits,
                if no_fast { 0 } else { 2 * exprs.len() },
                "fast hits at {t}"
            );
            assert!(ec.errors.is_empty(), "{:?}", ec.errors);
            ec
        };
        for t in [0.0, 0.4, 1.0, 1.37, 2.0, 2.5, 3.0, 3.9, 4.2, 5.75, 9.1] {
            let (js, fast) = (run(true, t), run(false, t));
            for (a, b) in js.layers.iter().zip(&fast.layers) {
                let (x, y) = (&a.transform, &b.transform);
                let close = |u: f64, v: f64| (u - v).abs() <= 1e-9 * (1.0 + u.abs());
                let same = x
                    .position
                    .to_array()
                    .iter()
                    .zip(y.position.to_array())
                    .all(|(u, v)| close(*u, v))
                    && x.scale
                        .to_array()
                        .iter()
                        .zip(y.scale.to_array())
                        .all(|(u, v)| close(*u, v))
                    && close(x.rotation.z, y.rotation.z)
                    && close(x.opacity, y.opacity);
                assert!(same, "{} at {t}: js {x:?} fast {y:?}", a.path);
            }
        }
    }

    /// Loops on a layer that runs backwards (keyframes at 4, 5 and 6 seconds of the comp, the
    /// last one first; AE starts it a third of a millisecond off), as AE 26.2.1 gives them every 1.25 seconds, compiled and in JavaScript.
    #[test]
    fn a_layer_that_runs_backwards_loops_the_other_way() {
        const ROT: &str = "transform:rotation";
        let hold = [10.0, 10.0, 10.0, 10.0, 50.0, 20.0, 20.0, 20.0, 20.0];
        let before = |v: [f64; 4]| [v[0], v[1], v[2], v[3], 50.0, 20.0, 20.0, 20.0, 20.0];
        let cases = [
            ("loopOut('continue')", before([-150.0, -100.0, -50.0, 0.0])),
            ("loopOut('cycle', 5)", before([10.0, 42.5, 30.0, 27.5])),
            // Seconds back from the last keyframe are ahead of it here.
            ("loopOutDuration('cycle', 0.7)", hold),
            ("loopOutDuration('offset', 0.7)", hold),
            ("loopInDuration('cycle', 0.7)", hold),
            (
                "loopOutDuration('cycle', -1)",
                before([10.0, 20.0, 30.0, 40.0]),
            ),
        ];
        let start = 9.0 - 1.0 / 3000.0;
        let mut stage = bae_model::Stage::new();
        stage
            .transact(&AuthorId::new("user:test").unwrap(), "build", |tx| {
                let mut create = |path: &str, ty, attrs: Vec<(&str, AttrSpec)>| {
                    tx.apply(Op::CreatePrim {
                        path: p(path),
                        specifier: Default::default(),
                        prim_type: Some(ty),
                        index: None,
                    })?;
                    for (attr, spec) in attrs {
                        tx.apply(Op::SetAttr {
                            path: p(path),
                            attr: attr.into(),
                            spec: Some(spec),
                        })?;
                    }
                    Ok::<_, bae_model::ModelError>(())
                };
                let is = |v: Value| AttrSpec::with_value(v);
                let seconds = |s: f64| is(Value::Time(Time::from_seconds(s)));
                create("/main", PrimType::COMP, vec![("duration", seconds(11.0))])?;
                create("/main/layers", PrimType::FOLDER, Vec::new())?;
                for (i, (src, _)) in cases.iter().enumerate() {
                    let mut rotation = AttrSpec::default();
                    // (Layer times.)
                    for (t, v) in [(5.0, 10.0), (4.0, 50.0), (3.0, 20.0)] {
                        let t = Time::from_seconds(t);
                        rotation.keyframes.insert(t, Keyframe::linear(v));
                    }
                    rotation.expression = Some(Expression::new(*src));
                    let attrs = vec![
                        ("kind", is(Value::Enum("null".into()))),
                        ("stretch", is(Value::Float(-100.0))),
                        ("start_time", seconds(start)),
                        ("in_point", seconds(start)),
                        ("out_point", seconds(start - 10.0)),
                        (ROT, rotation),
                    ];
                    create(&format!("/main/layers/l{i}"), PrimType::LAYER, attrs)?;
                }
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
        for compiled in [true, false] {
            super::super::set_compiled_expressions(compiled);
            for k in 0..9 {
                let t = 1.25 * k as f64;
                let ec = crate::evaluate_comp(&stage, &p("/main"), Time::from_seconds(t)).unwrap();
                assert!(ec.errors.is_empty(), "{:?}", ec.errors);
                for (l, (src, ae)) in ec.layers.iter().zip(&cases) {
                    let got = l.transform.rotation.z;
                    let same = (got - ae[k]).abs() < 0.02;
                    assert!(same, "{src} at {t} ({compiled}): {got}, AE {}", ae[k]);
                }
            }
            super::super::set_compiled_expressions(true);
        }
    }
}
