//! Values, strings, property keys and the object heap.
//!
//! Strings are immutable UTF-16, reference counted (they cannot form
//! cycles). Objects live in an indexed heap and are collected by
//! mark-and-sweep from the VM's roots; they never move. Property keys are
//! interned ([`Atom`]) or array indices; an object's properties keep their
//! insertion order, numeric keys included (AE does).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

use crate::compile::Code;
use crate::regexp::Regex;
use crate::vm::NativeFn;

thread_local! {
    /// Bytes this thread's strings take.
    static STRINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn strings_take(bytes: usize) {
    STRINGS.with(|s| s.set(s.get().saturating_add(bytes)));
}

/// Bytes something beside objects and strings takes as long as it is there
/// (compiled code, regular expressions), counted with the strings.
pub struct Counted(usize);

impl Counted {
    pub fn new(bytes: usize) -> Self {
        strings_take(bytes);
        Self(bytes)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        STRINGS.with(|s| s.set(s.get().saturating_sub(self.0)));
    }
}

/// An immutable UTF-16 string.
pub struct JsString {
    /// Growable: a string only one value holds is appended to in place
    /// (`s += t` in a loop stays linear).
    pub units: Vec<u16>,
}

pub type Str = Rc<JsString>;

impl Drop for JsString {
    fn drop(&mut self) {
        let bytes = self.bytes();
        STRINGS.with(|s| s.set(s.get().saturating_sub(bytes)));
    }
}

impl JsString {
    pub fn new(units: impl Into<Vec<u16>>) -> Str {
        let s = JsString {
            units: units.into(),
        };
        strings_take(s.bytes());
        Rc::new(s)
    }

    fn bytes(&self) -> usize {
        size_of::<Self>() + self.units.capacity() * size_of::<u16>()
    }

    /// Adds `more` to a string nobody else holds.
    pub(crate) fn append(&mut self, more: &[u16]) {
        let before = self.bytes();
        self.units.extend_from_slice(more);
        strings_take(self.bytes() - before);
    }

    pub fn of(s: &str) -> Str {
        Self::new(s.encode_utf16().collect::<Vec<_>>())
    }

    /// Lossy Rust text (unpaired surrogates become U+FFFD).
    pub fn to_rust(&self) -> String {
        String::from_utf16_lossy(&self.units)
    }
}

/// An object handle.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Obj(pub(crate) u32);

/// An interned property name.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Atom(pub(crate) u32);

#[derive(Clone)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(Str),
    Object(Obj),
    /// An array hole; never visible to scripts (reads give undefined).
    Hole,
}

impl Value {
    pub fn is_undefined(&self) -> bool {
        matches!(self, Value::Undefined | Value::Hole)
    }

    pub fn as_object(&self) -> Option<Obj> {
        match self {
            Value::Object(o) => Some(*o),
            _ => None,
        }
    }
}

/// A property key: an interned name or an array index (`0 ..= 2^32 - 2`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Atom(Atom),
    Index(u32),
}

/// Property attributes (ES3).
pub const READ_ONLY: u8 = 1;
pub const DONT_ENUM: u8 = 2;
pub const DONT_DELETE: u8 = 4;
/// The value is a [`Kind::Accessor`] pair: reads call its getter, writes
/// its setter.
pub const ACCESSOR: u8 = 8;

#[derive(Clone)]
pub struct Prop {
    pub value: Value,
    pub flags: u8,
}

/// A fast hash for small integer keys (property keys are atom or index
/// numbers): a multiply and a rotate per word, as rustc's FxHasher.
#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.write_u64(u64::from_le_bytes(*w));
        }
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.write_u64(u64::from_le_bytes(last));
        }
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

pub(crate) type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

thread_local! {
    static SHAPES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Changes when an object others inherit from gains or loses a property,
/// a prototype is replaced or objects are collected: inline caches of
/// inherited properties are valid while it stays.
pub fn shape_epoch() -> u32 {
    SHAPES.with(std::cell::Cell::get)
}

pub(crate) fn new_shape_epoch() {
    SHAPES.with(|s| s.set(s.get().wrapping_add(1)));
}

/// Properties in insertion order; a hash index once there are many.
#[derive(Default)]
pub struct Props {
    keys: Vec<Key>,
    props: Vec<Prop>,
    index: Option<FxMap<Key, usize>>,
    /// One bit per key hash: a name whose bit is clear is not here, which
    /// most steps along a prototype chain find without a search.
    mask: u64,
    /// Some object inherits from this one: adding or removing keys changes
    /// the shape epoch.
    pub(crate) watched: bool,
}

const INDEX_FROM: usize = 12;

fn mask_bit(key: Key) -> u64 {
    let n = match key {
        Key::Atom(a) => a.0,
        Key::Index(i) => i ^ 0x5555_5555,
    };
    1 << (n.wrapping_mul(0x9E37_79B9) >> 26)
}

impl Props {
    /// The memory they take, about.
    fn bytes(&self) -> usize {
        let index = self.index.as_ref().map_or(0, HashMap::capacity);
        self.keys.capacity() * size_of::<Key>()
            + self.props.capacity() * size_of::<Prop>()
            + index * (size_of::<(Key, usize)>() + 4)
    }

    fn position(&self, key: Key) -> Option<usize> {
        if self.mask & mask_bit(key) == 0 {
            return None;
        }
        match &self.index {
            Some(index) => index.get(&key).copied(),
            None => self.keys.iter().position(|k| *k == key),
        }
    }

    /// The position of `key` (stable until a property is removed).
    pub fn find(&self, key: Key) -> Option<usize> {
        self.position(key)
    }

    /// The property at `i` when its key is `key` (an inline cache's check).
    pub fn at(&mut self, i: usize, key: Key) -> Option<&mut Prop> {
        (self.keys.get(i) == Some(&key)).then(|| &mut self.props[i])
    }

    /// [`Props::at`], to read.
    pub fn at_ref(&self, i: usize, key: Key) -> Option<&Prop> {
        (self.keys.get(i) == Some(&key)).then(|| &self.props[i])
    }

    pub fn get(&self, key: Key) -> Option<&Prop> {
        self.position(key).map(|i| &self.props[i])
    }

    pub fn get_mut(&mut self, key: Key) -> Option<&mut Prop> {
        self.position(key).map(|i| &mut self.props[i])
    }

    /// Sets the value (adding the property with `flags` when new).
    pub fn set(&mut self, key: Key, value: Value, flags: u8) {
        match self.position(key) {
            Some(i) => self.props[i].value = value,
            None => {
                if self.watched {
                    new_shape_epoch();
                }
                self.mask |= mask_bit(key);
                self.keys.push(key);
                self.props.push(Prop { value, flags });
                if let Some(index) = &mut self.index {
                    index.insert(key, self.keys.len() - 1);
                } else if self.keys.len() > INDEX_FROM {
                    self.index = Some(self.keys.iter().enumerate().map(|(i, k)| (*k, i)).collect());
                }
            }
        }
    }

    pub fn add_flags(&mut self, key: Key, flags: u8) {
        if let Some(i) = self.position(key) {
            self.props[i].flags |= flags;
        }
    }

    pub fn remove(&mut self, key: Key) -> bool {
        let Some(i) = self.position(key) else {
            return false;
        };
        if self.watched {
            new_shape_epoch();
        }
        self.keys.remove(i);
        self.props.remove(i);
        if self.index.is_some() {
            self.index = Some(self.keys.iter().enumerate().map(|(i, k)| (*k, i)).collect());
        }
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = (Key, &Prop)> {
        self.keys.iter().copied().zip(&self.props)
    }

    pub fn values(&self) -> impl Iterator<Item = &Prop> {
        self.props.iter()
    }
}

/// `Object.prototype.toString`'s class name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Object,
    Array,
    Function,
    Error,
    Boolean,
    Number,
    String,
    Math,
    Arguments,
    Global,
    Date,
    RegExp,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::Object => "Object",
            Class::Array => "Array",
            Class::Function => "Function",
            Class::Error => "Error",
            Class::Boolean => "Boolean",
            Class::Number => "Number",
            Class::String => "String",
            Class::Math => "Math",
            Class::Arguments => "Arguments",
            Class::Global => "global",
            Class::Date => "Date",
            Class::RegExp => "RegExp",
        }
    }
}

pub enum Kind {
    Ordinary,
    /// Elements `0 .. elems.len()` dense (holes allowed); `length` may be
    /// larger. A sparse array keeps its elements in the properties.
    Array {
        elems: Vec<Value>,
        length: u32,
        sparse: bool,
    },
    /// A script function and the environment it closes over.
    Closure {
        code: Rc<Code>,
        env: Option<Obj>,
    },
    Native {
        f: NativeFn,
        /// Called with `new` (a constructor), else not constructible.
        constructor: bool,
    },
    /// Captured variables of a function activation (or one captured catch
    /// parameter); `parent` is the enclosing environment. `names` are for
    /// lookups by name from `eval` code and `with` blocks inside.
    Env {
        slots: Vec<Value>,
        names: Rc<[Atom]>,
        parent: Option<Obj>,
    },
    /// A `with` object or a dynamic activation (functions using `eval` or
    /// `with` keep their variables as properties) on the scope chain.
    Scope {
        object: Obj,
        parent: Option<Obj>,
    },
    /// `arguments`: `mapped[i]` is the environment slot parameter `i`
    /// aliases.
    Arguments {
        env: Option<Obj>,
        mapped: Vec<Option<u32>>,
    },
    Boolean(bool),
    Number(f64),
    String(Str),
    /// A for-in walk: the keys left.
    Keys(Vec<Value>, usize),
    /// A regular expression (callable: `re(s)` is `re.exec(s)`).
    RegExp(Rc<Regex>),
    /// A Date's time value (ms since 1970 UTC, NaN when invalid).
    Date(f64),
    /// A getter and a setter (undefined when missing) held by an
    /// [`ACCESSOR`] property.
    Accessor {
        get: Value,
        set: Value,
    },
    /// A Map or Set (host code).
    Map(Box<crate::builtins::MapData>),
    /// `__lib.indexed(base, at)`: `o[i]` is `at(i)`; other names come from
    /// `base`, the prototype (host code's 1-based collections).
    Indexed(Value),
}

pub struct Object {
    pub proto: Option<Obj>,
    pub class: Class,
    pub props: Props,
    pub kind: Kind,
    /// `watch` handlers by property.
    pub watchers: Option<Box<Vec<(Key, Value)>>>,
    /// Some property of this object is an [`ACCESSOR`].
    pub has_accessors: bool,
    marked: bool,
}

impl Object {
    /// The memory it takes, about.
    fn bytes(&self) -> usize {
        let list = match &self.kind {
            Kind::Array { elems, .. } => elems.capacity(),
            Kind::Env { slots, .. } => slots.capacity(),
            Kind::Keys(keys, _) => keys.capacity(),
            Kind::Map(m) => 2 * m.entries.capacity(),
            _ => 0,
        };
        size_of::<Option<Self>>() + list * size_of::<Value>() + self.props.bytes()
    }

    pub fn new(proto: Option<Obj>, class: Class, kind: Kind) -> Self {
        Self {
            proto,
            class,
            props: Props::default(),
            kind,
            watchers: None,
            has_accessors: false,
            marked: false,
        }
    }
}

/// Interned property names.
#[derive(Default)]
pub struct Atoms {
    map: HashMap<Box<[u16]>, Atom>,
    names: Vec<Str>,
    /// Names the engine's Rust code looks up (`intern_str`), found without
    /// re-encoding them.
    rust: HashMap<String, Atom>,
}

impl Atoms {
    pub fn intern(&mut self, units: &[u16]) -> Atom {
        if let Some(a) = self.map.get(units) {
            return *a;
        }
        let a = Atom(self.names.len() as u32);
        self.names.push(JsString::new(units.to_vec()));
        self.map.insert(units.into(), a);
        a
    }

    pub fn intern_str(&mut self, s: &str) -> Atom {
        if let Some(a) = self.rust.get(s) {
            return *a;
        }
        let units: Vec<u16> = s.encode_utf16().collect();
        let a = self.intern(&units);
        self.rust.insert(s.to_owned(), a);
        a
    }

    /// The memory the names take besides the strings themselves, about.
    pub(crate) fn bytes(&self) -> usize {
        self.names.len() * 128
    }

    pub fn name(&self, a: Atom) -> &Str {
        &self.names[a.0 as usize]
    }
}

/// The key of property name `units`: an array index when it is one.
pub fn key_of(atoms: &mut Atoms, units: &[u16]) -> Key {
    match array_index(units) {
        Some(i) => Key::Index(i),
        None => Key::Atom(atoms.intern(units)),
    }
}

/// `units` as an array index: canonical decimal below 2^32 - 1.
pub fn array_index(units: &[u16]) -> Option<u32> {
    if units.is_empty() || units.len() > 10 || (units.len() > 1 && units[0] == u16::from(b'0')) {
        return None;
    }
    let mut v: u64 = 0;
    for &u in units {
        if !(u16::from(b'0')..=u16::from(b'9')).contains(&u) {
            return None;
        }
        v = v * 10 + u64::from(u - u16::from(b'0'));
    }
    (v < u64::from(u32::MAX)).then_some(v as u32)
}

pub struct Heap {
    objects: Vec<Option<Object>>,
    free: Vec<u32>,
    /// Objects allocated since the last collection.
    pub allocated: usize,
    pub live: usize,
    /// A collection was asked for (`$.gc()`).
    pub requested: bool,
    /// Tests: a collection wherever one may be.
    #[doc(hidden)]
    pub always: bool,
    /// Bytes a script may keep in memory: with more it ends in an error,
    /// before the computer runs out of it.
    #[doc(hidden)]
    pub most: usize,
    /// Bytes objects and lists took since the last collection.
    taken: usize,
    /// Bytes all that was in use took at the last collection.
    held: usize,
    /// Bytes the names of properties take (they stay).
    pub(crate) names: usize,
    /// Bytes of what the host is being given ([`crate::Vm::lend`]).
    pub(crate) lent: usize,
}

impl Default for Heap {
    fn default() -> Self {
        Heap {
            objects: Vec::new(),
            free: Vec::new(),
            allocated: 0,
            live: 0,
            requested: false,
            always: false,
            most: 2 << 30,
            taken: 0,
            held: 0,
            names: 0,
            lent: 0,
        }
    }
}

impl Heap {
    pub fn alloc(&mut self, object: Object) -> Obj {
        if let Some(p) = object.proto {
            self.get_mut(p).props.watched = true;
        }
        self.allocated += 1;
        self.taken += object.bytes();
        match self.free.pop() {
            Some(i) => {
                self.objects[i as usize] = Some(object);
                Obj(i)
            }
            None => {
                self.objects.push(Some(object));
                Obj(self.objects.len() as u32 - 1)
            }
        }
    }

    pub fn get(&self, o: Obj) -> &Object {
        self.objects[o.0 as usize].as_ref().expect("live object")
    }

    pub fn get_mut(&mut self, o: Obj) -> &mut Object {
        self.objects[o.0 as usize].as_mut().expect("live object")
    }

    /// A list grew by `items`.
    pub(crate) fn grew(&mut self, items: usize) {
        self.taken += items * size_of::<Value>();
    }

    /// Whether a collection is due.
    pub fn wants_gc(&self) -> bool {
        self.requested
            || self.allocated > 20_000.max(self.live)
            || self.taken > (self.most / 8).max(self.held)
            || self.always
    }

    /// Whether there may be more in memory than a script is given, which a
    /// collection has to tell.
    pub(crate) fn may_be_full(&self) -> bool {
        self.held + self.taken + self.names + self.lent + STRINGS.get() > self.most
    }

    /// Whether what is still in use is more than a script is given (after a
    /// collection).
    pub(crate) fn is_full(&self) -> bool {
        self.held + self.names + self.lent + STRINGS.get() > self.most
    }

    /// Marks everything reachable from `roots`, frees the rest.
    pub fn collect(&mut self, roots: impl Iterator<Item = Obj>) {
        // Object slots are reused: cached holders may change.
        new_shape_epoch();
        self.requested = false;
        let mut stack: Vec<Obj> = roots.collect();
        while let Some(o) = stack.pop() {
            let Some(object) = self.objects[o.0 as usize].as_mut() else {
                continue;
            };
            if object.marked {
                continue;
            }
            object.marked = true;
            let push_value = |v: &Value, stack: &mut Vec<Obj>| {
                if let Value::Object(o) = v {
                    stack.push(*o);
                }
            };
            if let Some(p) = object.proto {
                stack.push(p);
            }
            for prop in object.props.values() {
                push_value(&prop.value, &mut stack);
            }
            for (_, handler) in object.watchers.iter().flat_map(|w| w.iter()) {
                push_value(handler, &mut stack);
            }
            match &object.kind {
                Kind::Array { elems, .. } => elems.iter().for_each(|v| push_value(v, &mut stack)),
                Kind::Closure { env, .. } => stack.extend(env.iter().copied()),
                Kind::Env { slots, parent, .. } => {
                    slots.iter().for_each(|v| push_value(v, &mut stack));
                    stack.extend(parent.iter().copied());
                }
                Kind::Scope { object, parent } => {
                    stack.push(*object);
                    stack.extend(parent.iter().copied());
                }
                Kind::Arguments { env, .. } => stack.extend(env.iter().copied()),
                Kind::Keys(keys, _) => keys.iter().for_each(|v| push_value(v, &mut stack)),
                Kind::Accessor { get, set } => {
                    push_value(get, &mut stack);
                    push_value(set, &mut stack);
                }
                Kind::Map(m) => {
                    for (k, v) in m.entries.iter().flatten() {
                        push_value(k, &mut stack);
                        push_value(v, &mut stack);
                    }
                }
                Kind::Indexed(at) => push_value(at, &mut stack),
                Kind::Ordinary
                | Kind::Native { .. }
                | Kind::Boolean(_)
                | Kind::Number(_)
                | Kind::String(_)
                | Kind::RegExp(_)
                | Kind::Date(_) => {}
            }
        }
        let (mut live, mut held) = (0, 0);
        for (i, slot) in self.objects.iter_mut().enumerate() {
            match slot {
                Some(object) if object.marked => {
                    object.marked = false;
                    live += 1;
                    held += object.bytes();
                }
                Some(_) => {
                    *slot = None;
                    self.free.push(i as u32);
                }
                None => {}
            }
        }
        self.live = live;
        self.held = held;
        self.allocated = 0;
        self.taken = 0;
    }
}
