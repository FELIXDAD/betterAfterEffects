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
        serde_json::from_slice(data).unwrap_or_default()
    } else {
        T::default()
    }
}
/// Encode the selection for an undoable project edit.
pub fn value<T: Serialize>(settings: &T) -> Value {
    Value::Bytes(serde_json::to_vec(settings).expect("serializable channel selection"))
}
