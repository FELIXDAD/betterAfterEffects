#![allow(dead_code, unused_imports)]
use std::hint::black_box;
use std::time::Instant;
fn five() -> i32 { 5 }
fn dflt() -> String { "d".into() }
fn zero(v: &f64) -> bool { *v == 0.0 }
fn all<T>(_: &str, _: fn(&T) -> Box<serde_json::Result<serde_json::Value>>) -> String { String::new() }
mod new { use super::*; use serde::{self as s, Deserialize, Serialize}; include!("../src/types.rs"); }
mod old { use super::*; use serde_old::{self as s, Deserialize, Serialize}; include!("../src/types.rs"); }
macro_rules! defaults { ($m:ident) => {
    impl Default for $m::Unit { fn default() -> Self { Self::A } }
    impl Default for $m::Defaults { fn default() -> Self { Self { a: 7, b: "bee".into(), c: Some(vec!["x".into()]), d: vec![1, 2], e: $m::Unit::D, f: (1.0, 2.0) } } }
    impl $m::Own { pub fn own() -> Self { Self { p: 1, q: "q".into(), r: "r".into(), s: vec!["s".into(), "t".into()] } } }
} }
defaults!(new);
defaults!(old);
fn main() {
    let one = r#"{"t":{"type":"named","name":"n","tags":["t","u"]},"e":[{"New":{"only":"o"}},{"Rec":{"a":1,"b":"b","c":[3,4,5]}},"Nothing"],"l":{"x":1,"y":2},"u":{"k":"A","m":"D"},"a":{"x":1,"y":2.5,"z":3,"ww":null},"n":null,"o":{"p":3,"q":"qq","r":"rr","s":["one","two"]},"d":{"a":1,"b":"x","c":null,"e":"D","f":[1,2.5]}}"#;
    let many = format!("[{}]", vec![one; 20000].join(","));
    let plain = format!("[{}]", vec![r#"{"firstName":"abc","count":3,"on":true,"maybe":1.5,"list":[1,2,3]}"#; 100000].join(","));
    macro_rules! time { ($name:expr, $e:expr) => {{ let mut best = f64::MAX; for _ in 0..7 { let t = Instant::now(); black_box($e); best = best.min(t.elapsed().as_secs_f64() * 1000.0); } println!("{:28} {best:7.2} ms", $name); }} }
    macro_rules! each { ($m:ident, $label:literal) => {
        let v: Vec<$m::Deep> = serde_json::from_str(&many).unwrap(); let p: Vec<$m::Plain> = serde_json::from_str(&plain).unwrap();
        let val: serde_json::Value = serde_json::from_str(&many).unwrap();
        time!(concat!($label, " read nested"), serde_json::from_str::<Vec<$m::Deep>>(&many).unwrap());
        time!(concat!($label, " read plain"), serde_json::from_str::<Vec<$m::Plain>>(&plain).unwrap());
        time!(concat!($label, " from Value"), serde_json::from_value::<Vec<$m::Deep>>(val.clone()).unwrap());
        time!(concat!($label, " write nested"), serde_json::to_string(&v).unwrap());
        time!(concat!($label, " write plain"), serde_json::to_string(&p).unwrap());
    } }
    each!(old, "old"); each!(new, "new");
}
