//! Attribute values.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use crate::TextDocument;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::outline::Outline;
use crate::path::PrimPath;
use crate::tiles::Tiles;
use crate::time::{FrameRate, Time};

/// A value stored in an attribute or keyframe.
///
/// Serialized as `{"type": "<kind>", "value": ...}` so that JSON exported for agents
/// and diffs is self-describing (an `Int` never turns into a `Float`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Value {
    Float(f64),
    Int(i64),
    Bool(bool),
    String(String),
    Vec2([f64; 2]),
    Vec3([f64; 3]),
    /// Linear-light or display-referred RGBA, depending on the attribute; values may
    /// exceed 0..1 (32-bit float projects).
    Color([f64; 4]),
    /// A Bezier path (AE shape path / mask path, Ai path). Whoever has the same one shares it.
    Bezier(Arc<BezierPath>),
    /// The outline of a path of a drawing; several people can edit one at once.
    Outline(#[schemars(with = "Vec<crate::outline::ContourJson>")] Arc<Outline>),
    /// Which block is where: the pixels of a layer. Several people can paint at once.
    Tiles(#[schemars(with = "crate::tiles::TilesJson")] Arc<Tiles>),
    /// A token from a fixed set (blend mode, layer kind, popup menu entry …).
    Enum(String),
    /// Reference to an `Asset` prim.
    AssetRef(PrimPath),
    /// Reference to any prim (parent layer, track matte, layer parameter …).
    PrimRef(PrimPath),
    /// Opaque binary data (AE "arbitrary data" parameters, plugin state). Base64 in JSON.
    /// Whoever has the same one shares it.
    Bytes(#[schemars(with = "String")] Bytes),
    /// A list of numbers (dash pattern, gradient stops encoded flat, …).
    FloatList(Vec<f64>),
    /// A point in time or a duration (in/out points, start time, marker duration).
    Time(Time),
    /// A frame rate (comps, footage interpretation).
    FrameRate(FrameRate),
    /// A text layer's source text: one whole document per keyframe, as in AE.
    TextDocument(Box<TextDocument>),
}

/// The type of a [`Value`], used for schemas and validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    Float,
    Int,
    Bool,
    String,
    Vec2,
    Vec3,
    Color,
    Bezier,
    Outline,
    Tiles,
    Enum,
    AssetRef,
    PrimRef,
    Bytes,
    FloatList,
    Time,
    FrameRate,
    TextDocument,
}

impl Value {
    /// Scales a point or path: x by the first factor, y and z by the second
    /// (to a billionth, so that 150 of 300 is 250 of 500). Other values stay.
    pub fn scale_points(&mut self, [sx, sy]: [f64; 2]) {
        let scale = |v: &mut f64, by: f64| *v = (*v * by * 1e9).round() / 1e9;
        match self {
            Value::Vec2([x, y]) => {
                scale(x, sx);
                scale(y, sy);
            }
            Value::Vec3([x, y, z]) => {
                scale(x, sx);
                scale(y, sy);
                scale(z, sy);
            }
            Value::Bezier(path) => {
                let path = Arc::make_mut(path);
                for [x, y] in path
                    .vertices
                    .iter_mut()
                    .chain(&mut path.in_tangents)
                    .chain(&mut path.out_tangents)
                {
                    scale(x, sx);
                    scale(y, sy);
                }
            }
            Value::Outline(outline) => {
                let contours = &mut Arc::make_mut(outline).contours;
                for a in contours.iter_mut().flat_map(|c| &mut c.anchors) {
                    for [x, y] in [&mut a.at, &mut a.into, &mut a.out] {
                        scale(x, sx);
                        scale(y, sy);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn value_type(&self) -> ValueType {
        match self {
            Value::Float(_) => ValueType::Float,
            Value::Int(_) => ValueType::Int,
            Value::Bool(_) => ValueType::Bool,
            Value::String(_) => ValueType::String,
            Value::Vec2(_) => ValueType::Vec2,
            Value::Vec3(_) => ValueType::Vec3,
            Value::Color(_) => ValueType::Color,
            Value::Bezier(_) => ValueType::Bezier,
            Value::Outline(_) => ValueType::Outline,
            Value::Tiles(_) => ValueType::Tiles,
            Value::Enum(_) => ValueType::Enum,
            Value::AssetRef(_) => ValueType::AssetRef,
            Value::PrimRef(_) => ValueType::PrimRef,
            Value::Bytes(_) => ValueType::Bytes,
            Value::FloatList(_) => ValueType::FloatList,
            Value::Time(_) => ValueType::Time,
            Value::FrameRate(_) => ValueType::FrameRate,
            Value::TextDocument(_) => ValueType::TextDocument,
        }
    }

    pub fn as_time(&self) -> Option<Time> {
        match *self {
            Value::Time(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Value::Float(v) => Some(v),
            Value::Int(v) => Some(v as f64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Value::Bool(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) | Value::Enum(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_prim_ref(&self) -> Option<&PrimPath> {
        match self {
            Value::PrimRef(p) | Value::AssetRef(p) => Some(p),
            _ => None,
        }
    }

    /// Number of animatable scalar dimensions (AE keyframe ease has one entry per dimension
    /// for non-spatial properties).
    pub fn dimensions(&self) -> usize {
        match self {
            Value::Float(_) | Value::Int(_) | Value::Bool(_) => 1,
            Value::Vec2(_) => 2,
            Value::Vec3(_) => 3,
            Value::Color(_) => 4,
            Value::FloatList(v) => v.len(),
            _ => 1,
        }
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}
impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::String(v.to_owned())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::String(v)
    }
}
impl From<[f64; 2]> for Value {
    fn from(v: [f64; 2]) -> Self {
        Value::Vec2(v)
    }
}
impl From<[f64; 3]> for Value {
    fn from(v: [f64; 3]) -> Self {
        Value::Vec3(v)
    }
}

/// The data of a [`Value::Bytes`]. A frame hands its parameters on several times and asks
/// each time whether they are still the same: that copies nothing, and reads all of it only
/// once.
#[derive(Clone, Default)]
pub struct Bytes(Arc<Kept>);

#[derive(Default)]
struct Kept {
    data: Vec<u8>,
    /// [`Bytes::digest`], once it was asked for.
    digest: OnceLock<u64>,
}

impl Bytes {
    /// A number that is another one for other data. (Not to be stored: another version of
    /// BAE may have another one.)
    pub fn digest(&self) -> u64 {
        *self.0.digest.get_or_init(|| {
            let mut h = std::hash::DefaultHasher::new();
            self.0.data.hash(&mut h);
            h.finish()
        })
    }

    /// The data itself, copied only if somebody else has it too.
    pub fn into_vec(self) -> Vec<u8> {
        Arc::try_unwrap(self.0).map_or_else(|shared| shared.data.clone(), |own| own.data)
    }
}

impl std::ops::Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0.data
    }
}

impl From<Vec<u8>> for Bytes {
    fn from(data: Vec<u8>) -> Self {
        Bytes(Arc::new(Kept {
            data,
            digest: OnceLock::new(),
        }))
    }
}

impl PartialEq for Bytes {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

impl Hash for Bytes {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.digest().hash(h);
    }
}

impl std::fmt::Debug for Bytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.data.fmt(f)
    }
}

impl Serialize for Bytes {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        base64_bytes::serialize(self, s)
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        base64_bytes::deserialize(d).map(Bytes::from)
    }
}

/// `v` as a coordinate that can be drawn. In a damaged project, or out of an
/// expression, one can be infinite or 1e200, and cutting a curve of that
/// length into lines takes more memory than there is.
pub fn drawable(v: f64) -> f64 {
    const FARTHEST: f64 = 1e7;
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-FARTHEST, FARTHEST)
    }
}

/// A cubic Bezier path in AE's vertex + tangent form. Tangents are relative to their
/// vertex, as in AE `Shape.inTangents` / `outTangents`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BezierPath {
    pub vertices: Vec<[f64; 2]>,
    pub in_tangents: Vec<[f64; 2]>,
    pub out_tangents: Vec<[f64; 2]>,
    pub closed: bool,
    /// Mask feather points (AE variable-width mask feather); empty when unused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feather: Vec<FeatherPoint>,
}

/// One variable mask feather point (AE `MaskFeatherPoint` fields).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FeatherPoint {
    /// Path segment the point sits on (0-based).
    pub segment: u32,
    /// Position within the segment, 0..1.
    pub t: f64,
    /// Feather radius in pixels.
    pub radius: f64,
    /// Tension, 0..1.
    #[serde(default)]
    pub tension: f64,
    /// Hold interpolation to the next point instead of smooth.
    #[serde(default)]
    pub hold: bool,
    /// Inner feather (true) or outer (false).
    #[serde(default)]
    pub inner: bool,
    /// Relative corner angle in degrees.
    #[serde(default)]
    pub corner_angle: f64,
}

impl BezierPath {
    /// Whether vertex and tangent arrays agree in length.
    pub fn is_consistent(&self) -> bool {
        self.vertices.len() == self.in_tangents.len()
            && self.vertices.len() == self.out_tangents.len()
    }
}

pub mod base64_bytes {
    //! Minimal standard base64 (RFC 4648, padded) so `Bytes` values stay readable in JSON
    //! without another dependency.
    use serde::{Deserialize, Deserializer, Serializer};

    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    /// The value of each character, 64 for the others.
    const VALUES: [u8; 256] = {
        let mut values = [64; 256];
        let mut i = 0;
        while i < 64 {
            values[ALPHABET[i] as usize] = i as u8;
            i += 1;
        }
        values
    };

    pub fn encode(data: &[u8]) -> String {
        let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
        for chunk in data.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    pub fn decode(s: &str) -> Result<Vec<u8>, &'static str> {
        let s = s.trim_end_matches('=');
        let mut out = Vec::with_capacity(s.len() * 3 / 4);
        let mut acc = 0u32;
        let mut bits = 0;
        for c in s.bytes() {
            let v = VALUES[usize::from(c)];
            if v == 64 {
                return Err("invalid base64");
            }
            acc = (acc << 6) | u32::from(v);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
        Ok(out)
    }

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = std::borrow::Cow::<str>::deserialize(d)?;
        decode(&s).map_err(serde::de::Error::custom)
    }

    #[cfg(test)]
    #[test]
    fn roundtrip() {
        for data in [
            &b""[..],
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
            &[0, 255, 128, 7],
        ] {
            assert_eq!(decode(&encode(data)).unwrap(), data);
        }
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(encode(b"fo"), "Zm8=");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tagged_json() {
        let v = Value::Vec2([1.0, 2.5]);
        let json = serde_json::to_string(&v).unwrap();
        assert_eq!(json, r#"{"type":"vec2","value":[1.0,2.5]}"#);
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), v);
        // Int stays Int.
        let i: Value = serde_json::from_str(r#"{"type":"int","value":3}"#).unwrap();
        assert_eq!(i, Value::Int(3));
        let t = Value::Time(Time(705_600_000));
        assert_eq!(
            serde_json::to_string(&t).unwrap(),
            r#"{"type":"time","value":705600000}"#
        );
        let r = Value::FrameRate(FrameRate::FPS_29_97);
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"type":"frame_rate","value":{"num":30000,"den":1001}}"#
        );
        let doc = Value::TextDocument(Box::new(TextDocument::new("Hi", "ArialMT", 72.0)));
        let json = serde_json::to_string(&doc).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), doc);
        let b = Value::Bytes(vec![1, 2, 3].into());
        let json = serde_json::to_string(&b).unwrap();
        assert_eq!(json, r#"{"type":"bytes","value":"AQID"}"#);
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), b);
    }

    /// Handing bytes on copies nothing; the same ones made apart are still the same.
    #[test]
    fn bytes_are_shared() {
        let hash = |b: &Bytes| {
            let mut h = std::hash::DefaultHasher::new();
            b.hash(&mut h);
            h.finish()
        };
        let one = Bytes::from(vec![1, 2, 3]);
        let copy = one.clone();
        assert_eq!(copy.as_ptr(), one.as_ptr());
        let apart = Bytes::from(vec![1, 2, 3]);
        assert_eq!((&one, hash(&one)), (&apart, hash(&apart)));
        let other = Bytes::from(vec![1, 2, 4]);
        assert!(one != other && hash(&one) != hash(&other));
        let at = one.as_ptr();
        drop(copy);
        let alone = one.into_vec();
        assert_eq!(alone.as_ptr(), at);
    }
}
