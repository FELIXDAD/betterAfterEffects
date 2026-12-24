#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
pub enum Unit { A, BeeCee, #[serde(alias = "dee", alias = "d2")] D }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
#[serde(rename_all = "camelCase")]
pub struct Plain { pub first_name: String, pub count: u32, pub on: bool, pub maybe: Option<f64>, pub list: Vec<i64> }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
#[serde(default)]
pub struct Defaults { pub a: i32, pub b: String, pub c: Option<Vec<String>>, #[serde(skip)] pub d: Vec<u8>, pub e: Unit, pub f: (f32, f32) }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
#[serde(deny_unknown_fields)]
pub struct Strict { pub x: f64, #[serde(default)] pub y: f64, #[serde(default = "five")] pub z: i32, #[serde(alias = "ww", alias = "www")] pub w: Option<Box<Strict>> }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
#[serde(default = "Own::own")]
pub struct Own { pub p: i32, pub q: String, #[serde(default = "dflt")] pub r: String, pub s: Vec<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
pub struct One { pub only: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
pub struct Skips { #[serde(skip_serializing_if = "Option::is_none")] pub a: Option<i32>, #[serde(skip_serializing_if = "Vec::is_empty", default)] pub b: Vec<One>, #[serde(default, skip_serializing_if = "zero")] pub c: f64, #[serde(skip_deserializing)] pub d: i32, #[serde(skip_serializing)] pub e: Option<i32>, #[serde(rename = "Weird name")] pub f: Option<String> }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Tagged { Nothing, Point { x: f64, y: f64 }, Named { name: String, #[serde(default)] tags: Vec<String> }, Whole(Plain) }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
#[serde(tag = "t", content = "c")]
pub enum Adjacent { None, Two(i32, String), Rec { a: i32, #[serde(default)] b: Option<i32> }, New(One) }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
pub enum External { Nothing, New(One), Two(i32, bool), Rec { a: i32, b: String, #[serde(default)] c: Vec<i32> } }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
#[serde(untagged)]
pub enum Loose { N(f64), S(String), P { x: f64, y: f64 }, O { only: String, #[serde(default)] more: i32 }, L(Vec<Loose>) }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
pub struct Flat { pub id: u32, #[serde(flatten)] pub rest: Plain, #[serde(flatten)] pub more: std::collections::BTreeMap<String, serde_json::Value> }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
#[serde(expecting = "a very own thing")]
pub struct Text { pub a: i32, pub b: i32 }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
pub struct Deep { pub t: Tagged, pub e: Vec<External>, pub l: Option<Loose>, pub u: std::collections::BTreeMap<String, Unit>, pub a: std::sync::Arc<Strict>, pub n: Option<Box<Deep>>, pub o: Own, pub d: Defaults }
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(crate = "s")]
#[serde(tag = "kind")]
pub struct WithTag { pub a: i32, pub b: Option<String> }
pub fn names() -> &'static [&'static str] { &["Unit", "Plain", "Defaults", "Strict", "Own", "One", "Skips", "Tagged", "Adjacent", "External", "Loose", "Flat", "Text", "Deep", "WithTag"] }
pub fn check(i: usize, json: &str) -> String {
    match i {
        0 => super::all::<Unit>(json, |v| Box::new(serde_json::to_value(v))),
        1 => super::all::<Plain>(json, |v| Box::new(serde_json::to_value(v))),
        2 => super::all::<Defaults>(json, |v| Box::new(serde_json::to_value(v))),
        3 => super::all::<Strict>(json, |v| Box::new(serde_json::to_value(v))),
        4 => super::all::<Own>(json, |v| Box::new(serde_json::to_value(v))),
        5 => super::all::<One>(json, |v| Box::new(serde_json::to_value(v))),
        6 => super::all::<Skips>(json, |v| Box::new(serde_json::to_value(v))),
        7 => super::all::<Tagged>(json, |v| Box::new(serde_json::to_value(v))),
        8 => super::all::<Adjacent>(json, |v| Box::new(serde_json::to_value(v))),
        9 => super::all::<External>(json, |v| Box::new(serde_json::to_value(v))),
        10 => super::all::<Loose>(json, |v| Box::new(serde_json::to_value(v))),
        11 => super::all::<Flat>(json, |v| Box::new(serde_json::to_value(v))),
        12 => super::all::<Text>(json, |v| Box::new(serde_json::to_value(v))),
        13 => super::all::<Deep>(json, |v| Box::new(serde_json::to_value(v))),
        14 => super::all::<WithTag>(json, |v| Box::new(serde_json::to_value(v))),
        _ => unreachable!(),
    }
}
