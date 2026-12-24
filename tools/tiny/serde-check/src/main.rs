//! The same types read and written by serde_derive as it is and as patched, on the same
//! made-up inputs: every value, every error text and every output has to be the same.
#![allow(dead_code)]
use std::fmt::Debug;

mod new {
    use super::*;
    use serde::{self as s, Deserialize, Serialize};
    include!("types.rs");
}
mod old {
    use super::*;
    use serde_old::{self as s, Deserialize, Serialize};
    include!("types.rs");
}

fn five() -> i32 { 5 }
fn dflt() -> String { "d".into() }
fn zero(v: &f64) -> bool { *v == 0.0 }


impl Default for new::Unit { fn default() -> Self { Self::A } }
impl Default for old::Unit { fn default() -> Self { Self::A } }
macro_rules! defaults { ($m:ident) => {
    impl Default for $m::Defaults { fn default() -> Self { Self { a: 7, b: "bee".into(), c: Some(vec!["x".into()]), d: vec![1, 2], e: $m::Unit::D, f: (1.0, 2.0) } } }
    impl $m::Own { pub fn own() -> Self { Self { p: 1, q: "q".into(), r: "r".into(), s: vec!["s".into(), "t".into()] } } }
} }
defaults!(new);
defaults!(old);

type Ser<T> = fn(&T) -> Box<serde_json::Result<serde_json::Value>>;

/// Everything there is to see of reading `json` as a `T` from each kind of input, and of writing it.
fn all<T: Debug + serde::Serialize + serde::de::DeserializeOwned>(json: &str, value: Ser<T>) -> String {
    let mut out = String::new();
    let mut say = |kind: &str, r: Result<T, String>| {
        out += &format!("{kind}: {r:?}\n");
        if let Ok(v) = &r {
            out += &format!("  {:?}\n  {}\n  {:?}\n", serde_json::to_string(v).map_err(|e| e.to_string()), serde_json::to_string_pretty(v).unwrap_or_default(), value(v));
            out += &format!("  {:?}\n", toml::to_string(v).map_err(|e| e.to_string()));
        }
    };
    say("str", serde_json::from_str(json).map_err(|e| e.to_string()));
    say("slice", serde_json::from_slice(json.as_bytes()).map_err(|e| e.to_string()));
    say("reader", serde_json::from_reader(json.as_bytes()).map_err(|e| e.to_string()));
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(json) {
        say("&value", T::deserialize(&v).map_err(|e| e.to_string()));
        if let Ok(t) = toml::to_string(&v) {
            say("toml", toml::from_str(&t).map_err(|e| e.to_string()));
        }
        say("value", serde_json::from_value(v).map_err(|e| e.to_string()));
    }
    out
}

/// Bytes in use, to see that nothing is left behind.
struct Count;
static LIVE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
unsafe impl std::alloc::GlobalAlloc for Count {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, std::sync::atomic::Ordering::Relaxed);
        unsafe { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        LIVE.fetch_sub(l.size() as isize, std::sync::atomic::Ordering::Relaxed);
        unsafe { std::alloc::System.dealloc(p, l) }
    }
}
#[global_allocator]
static COUNT: Count = Count;
fn live() -> isize { LIVE.load(std::sync::atomic::Ordering::Relaxed) }

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
}

const KEYS: &[&str] = &["firstName", "first_name", "count", "on", "maybe", "list", "a", "b", "c", "d", "e", "f", "x", "y", "z", "w", "ww", "www", "p", "q", "r", "s", "only", "Weird name", "type", "t", "kind", "name", "tags", "id", "zzz", "l", "u", "n", "o", "more", "Nothing", "New", "Two", "Rec", "\u{e9}"];
const WORDS: &[&str] = &["A", "BeeCee", "D", "dee", "d2", "point", "nothing", "named", "whole", "Two", "Rec", "New", "None", "Nothing", "", "hello", "\u{4f60}"];

fn random(r: &mut Rng, depth: u32) -> serde_json::Value {
    use serde_json::{Value, json};
    match r.below(if depth == 0 { 7 } else { 11 }) {
        0 => Value::Null,
        1 => json!(r.below(2) == 0),
        2 => json!(r.below(6)),
        3 => json!(-(r.below(99999999999) as i64)),
        4 => json!(r.below(1000) as f64 / 8.0),
        5 | 6 => json!(WORDS[r.below(WORDS.len() as u64) as usize]),
        7 => (0..r.below(5)).map(|_| random(r, depth - 1)).collect(),
        _ => (0..r.below(7)).map(|_| (KEYS[r.below(KEYS.len() as u64) as usize].to_owned(), random(r, depth - 1))).collect::<serde_json::Map<_, _>>().into(),
    }
}

/// A right value for type `i`, to be damaged a little afterwards.
fn right(r: &mut Rng, i: usize, depth: u32) -> serde_json::Value {
    use serde_json::json;
    let name = new::names()[i];
    let at = |n: &str| new::names().iter().position(|x| *x == n).unwrap();
    let word = |r: &mut Rng| WORDS[r.below(WORDS.len() as u64) as usize];
    match name {
        "Unit" => json!(["A", "BeeCee", "D", "dee"][r.below(4) as usize]),
        "Plain" => json!({"firstName": word(r), "count": r.below(9), "on": true, "maybe": 1.5, "list": [1, -2]}),
        "Defaults" => json!({"a": 1, "b": word(r), "c": null, "e": right(r, at("Unit"), 0), "f": [1, 2.5]}),
        "Strict" => json!({"x": 1, "y": 2.5, "z": 3, "ww": if depth > 0 { right(r, i, depth - 1) } else { json!(null) }}),
        "Own" => json!({"p": 3, "q": "qq", "r": "rr", "s": [word(r)]}),
        "One" => json!({"only": word(r)}),
        "Skips" => json!({"a": 1, "b": [{"only": "x"}], "c": r.below(2), "d": 4, "e": 5, "Weird name": "w"}),
        "Tagged" => match r.below(4) { 0 => json!({"type": "nothing"}), 1 => json!({"type": "point", "x": 1, "y": 2}), 2 => json!({"type": "named", "name": "n", "tags": ["t"]}), _ => { let mut v = right(r, at("Plain"), 0); v["type"] = json!("whole"); v } },
        "Adjacent" => match r.below(4) { 0 => json!({"t": "None"}), 1 => json!({"t": "Two", "c": [1, "x"]}), 2 => json!({"c": {"a": 1, "b": 2}, "t": "Rec"}), _ => json!({"t": "New", "c": {"only": "o"}}) },
        "External" => match r.below(4) { 0 => json!("Nothing"), 1 => json!({"New": {"only": "o"}}), 2 => json!({"Two": [1, true]}), _ => json!({"Rec": {"a": 1, "b": "b", "c": [3]}}) },
        "Loose" => match r.below(5) { 0 => json!(1.5), 1 => json!("s"), 2 => json!({"x": 1, "y": 2}), 3 => json!({"only": "o"}), _ => json!([1, "s", {"x": 1, "y": 0}]) },
        "Flat" => { let mut v = right(r, at("Plain"), 0); v["id"] = json!(4); v["zzz"] = random(r, 1); v }
        "Text" => json!({"a": 1, "b": 2}),
        "WithTag" => json!({"kind": "WithTag", "a": 1, "b": "x"}),
        "Deep" => json!({"t": right(r, at("Tagged"), 0), "e": [right(r, at("External"), 0), right(r, at("External"), 0)], "l": right(r, at("Loose"), 0), "u": {"k": "A", "m": "D"}, "a": right(r, at("Strict"), 1), "n": if depth > 0 { right(r, i, depth - 1) } else { json!(null) }, "o": right(r, at("Own"), 0), "d": right(r, at("Defaults"), 0)}),
        _ => unreachable!("{name}"),
    }
}

/// One thing changed somewhere: a field gone, renamed, doubled or of another kind, or a struct given as a list.
fn damage(r: &mut Rng, v: &mut serde_json::Value) {
    use serde_json::Value;
    match v {
        Value::Object(m) if !m.is_empty() => {
            let k = m.keys().nth(r.below(m.len() as u64) as usize).unwrap().clone();
            match r.below(8) {
                0 => { m.remove(&k); }
                1 => { let x = m.remove(&k).unwrap(); m.insert(KEYS[r.below(KEYS.len() as u64) as usize].into(), x); }
                2 => { let x = random(r, 1); m.insert(KEYS[r.below(KEYS.len() as u64) as usize].into(), x); }
                3 => { m.insert(k, random(r, 1)); }
                4 => { let mut l: Vec<Value> = m.values().cloned().collect(); if r.below(2) == 0 { l.pop(); } *v = l.into(); }
                _ => damage(r, m.get_mut(&k).unwrap()),
            }
        }
        Value::Array(l) if !l.is_empty() => {
            let i = r.below(l.len() as u64) as usize;
            match r.below(4) { 0 => { l.remove(i); } 1 => { let x = l[i].clone(); l.push(x); } _ => damage(r, &mut l[i]) }
        }
        _ => *v = random(r, 1),
    }
}

#[cfg(any(feature = "only_new", feature = "only_old"))]
fn main() {
    #[cfg(feature = "only_new")] use new as m;
    #[cfg(feature = "only_old")] use old as m;
    let a: Vec<String> = std::env::args().collect();
    println!("{}", m::check(a[1].parse().unwrap(), &a[2]));
}

#[cfg(not(any(feature = "only_new", feature = "only_old")))]
fn main() {
    let mut r = Rng(0x1234_5678_9ABC_DEF1);
    let runs: usize = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(3000);
    let (mut ok, mut bad, mut distinct) = (0, 0, std::collections::BTreeSet::new());
    for i in 0..new::names().len() {
        for run in 0..runs {
            let mut v = if run % 10 == 9 { random(&mut r, 3) } else { right(&mut r, i, 2) };
            for _ in 0..r.below(4) { damage(&mut r, &mut v); }
            let mut text = v.to_string();
            // Double keys, and texts that end too early or have a wrong character in them.
            if run % 7 == 3 && let Some(at) = text.find('{') && text.len() > at + 2 && text.as_bytes()[at + 1] == b'"' {
                let end = text[at + 1..].find([',', '}']).map_or(text.len(), |e| at + 1 + e);
                let first = text[at + 1..end].to_owned();
                text.insert_str(at + 1, &format!("{first},"));
            }
            if run % 11 == 5 { let mut n = r.below(text.len() as u64 + 1) as usize; while !text.is_char_boundary(n) { n -= 1; } text.truncate(n); }
            let before = live();
            drop(new::check(i, &text));
            assert_eq!(live(), before, "left behind: {} of {text}", new::names()[i]);
            let (a, b) = (new::check(i, &text), old::check(i, &text));
            let b = b.replace("serde_old", "serde");
            assert_eq!(a, b, "{} of {text}", new::names()[i]);
            for l in a.lines() { if l.contains("Err(") { bad += 1; distinct.insert(l.split_once(": ").map_or(l, |x| x.1).chars().filter(|c| !c.is_ascii_digit()).collect::<String>()); } else if l.contains(": Ok(") { ok += 1; } }
        }
    }
    println!("{} types, {runs} inputs each: the same. {ok} read, {bad} refused with {} different texts", new::names().len(), distinct.len());
}
