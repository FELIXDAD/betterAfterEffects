//! JSON in bytes.

use serde::de::{DeserializeOwned, Error as _};

/// `serde_json::from_slice`, by way of the text. Reading a type from bytes and reading it
/// from text are two programs in the executable, and most types are read from both: this
/// way there is one.
pub fn read_json<T: DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<T> {
    match std::str::from_utf8(bytes) {
        Ok(text) => serde_json::from_str(text),
        Err(e) => Err(serde_json::Error::custom(e)),
    }
}
