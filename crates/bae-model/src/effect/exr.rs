//! Persisted source-channel selections, shared with the Effect Controls panel.
use crate::Value;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Default, Serialize, Deserialize)]
/// A Cryptomatte pass and its selected IDs.
pub struct CryptoSelection {
    /// Qualified pass name. An empty name selects the first pass.
    pub layer: String,
    /// Encoded EXR float bits of the selected IDs.
    pub objects: std::collections::BTreeSet<u32>,
}
/// One EXtractoR output component.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Route {
    Channel(String),
    Copy,
}

/// Source for each output component in RGBA order.
#[derive(Serialize, Deserialize)]
pub struct Routing {
    pub channels: [Route; 4],
}

impl Default for Routing {
    fn default() -> Self {
        use Route::{Channel, Copy};
        Self {
            channels: [
                Channel("R".into()),
                Channel("G".into()),
                Channel("B".into()),
                Copy,
            ],
        }
    }
}

/// The ID of a Cryptomatte name (the specification's MurmurHash3_x86_32,
/// seed 0), as the EXR float bits store it.
pub fn name_id(name: &str) -> u32 {
    encoded_id(murmur3(name.as_bytes()))
}

/// MurmurHash3 (32 bits, seed 0), Cryptomatte's.
pub fn murmur3(data: &[u8]) -> u32 {
    const C1: u32 = 0xcc9e_2d51;
    const C2: u32 = 0x1b87_3593;
    let mix = |k: u32| k.wrapping_mul(C1).rotate_left(15).wrapping_mul(C2);
    let (blocks, tail) = data.as_chunks::<4>();
    let mut h = 0u32;
    for block in blocks {
        h = (h ^ mix(u32::from_le_bytes(*block)))
            .rotate_left(13)
            .wrapping_mul(5)
            .wrapping_add(0xe654_6b64);
    }
    if !tail.is_empty() {
        let k = tail
            .iter()
            .rev()
            .fold(0u32, |k, &b| (k << 8) | u32::from(b));
        h ^= mix(k);
    }
    h ^= data.len() as u32;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// Convert a manifest identifier to the bits stored in an EXR float channel.
pub fn encoded_id(id: u32) -> u32 {
    if matches!((id >> 23) & 255, 0 | 255) {
        id ^ (1 << 23)
    } else {
        id
    }
}

#[derive(Default, Serialize, Deserialize)]
/// IDentifier input selection.
pub struct IdChannel {
    /// Qualified channel name; empty selects the object ID pass.
    pub name: String,
}

/// Decode a custom effect parameter, using defaults for an unset value.
pub fn read<T: Default + DeserializeOwned>(value: Option<&Value>) -> T {
    if let Some(Value::Bytes(data)) = value {
        crate::read_json(data).unwrap_or_default()
    } else {
        T::default()
    }
}
/// Encode the selection for an undoable project edit.
pub fn value<T: Serialize>(settings: &T) -> Value {
    Value::Bytes(
        serde_json::to_vec(settings)
            .expect("serializable channel selection")
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// IDs as Cryptomatte's sample images store them (bunny_CryptoObject.exr's
    /// manifest).
    #[test]
    fn names_hash_to_the_ids_renderers_store() {
        assert_eq!(name_id("bunny"), 0x1385_1a76);
        assert_eq!(name_id("bush"), 0xf763_d090);
        assert_eq!(name_id("flowerA.flowerA_petal1.:1015"), 0x9147_54e4);
    }
}
