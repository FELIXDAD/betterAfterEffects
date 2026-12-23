//! The keyframes of layers' own data for plug-ins that ask for them. A tracked camera has
//! hundreds: BAE sends them once in a state of the document, and their number after that.

use std::collections::HashMap;
use std::sync::Arc;

use bae_model::{Keyframe, Time};
use serde::{Deserialize, Serialize};

use crate::ipc::CompLayer;

/// The keyframes of a layer's own properties, and its markers. Two with one number are
/// the same.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KeySet {
    /// Of what is in it.
    pub id: u64,
    /// What is in it; `None`: the runner has it.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "shared")]
    pub streams: Option<Arc<[StreamKeys]>>,
}

impl PartialEq for KeySet {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// A layer stream's keyframes, by layer time, in BAE's values
/// ([`crate::ipc::stream_numbers`] of them is AE's); a marker's value says nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StreamKeys {
    /// The AEGP_LayerStream.
    pub which: i32,
    /// The keyframes in time order.
    pub keys: Vec<(Time, Keyframe)>,
    /// Interpolated along a spatial path (`bae_anim::CurveKind::Spatial`).
    pub spatial: bool,
}

mod shared {
    use super::*;

    pub fn serialize<S: serde::Serializer>(
        v: &Option<Arc<[StreamKeys]>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        v.as_deref().serialize(s)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Arc<[StreamKeys]>>, D::Error> {
        Ok(Option::<Vec<StreamKeys>>::deserialize(d)?.map(Arc::from))
    }
}

/// A set nobody named in this many messages is let go.
const KEPT_FOR: u64 = 64;

/// Which sets a runner has. BAE and the runner each have one of these and go through the
/// same messages with it, so that they agree.
#[derive(Debug, Default)]
pub struct KeysHeld {
    message: u64,
    named: HashMap<u64, u64>,
}

impl KeysHeld {
    /// A message about `layers`: BAE leaves out what the runner has.
    pub fn leave_out(&mut self, layers: &mut [CompLayer]) {
        each(layers, &mut |set| {
            if self.named.contains_key(&set.id) {
                set.streams = None;
            }
        });
        self.name(layers);
    }

    /// A message about `layers`; the sets the runner lets go after it.
    pub fn name(&mut self, layers: &mut [CompLayer]) -> Vec<u64> {
        self.message += 1;
        let now = self.message;
        each(layers, &mut |set| {
            self.named.insert(set.id, now);
        });
        let old = |last: &u64| now - last > KEPT_FOR;
        let gone: Vec<u64> = (self.named.iter())
            .filter(|(_, last)| old(last))
            .map(|(id, _)| *id)
            .collect();
        for id in &gone {
            self.named.remove(id);
        }
        gone
    }
}

/// `f` of the sets of `layers` and of the comps they show.
pub fn each(layers: &mut [CompLayer], f: &mut impl FnMut(&mut KeySet)) {
    for l in layers {
        if let Some(set) = &mut l.keys {
            f(set);
        }
        if let Some(nested) = &mut l.nested {
            each(&mut nested.layers, f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layers(ids: &[u64]) -> Vec<CompLayer> {
        let one = |id: &u64| {
            let mut layer = crate::ipc::tests::layer_of(*id as u32);
            layer.keys = Some(KeySet {
                id: *id,
                streams: Some(Arc::default()),
            });
            layer
        };
        ids.iter().map(one).collect()
    }

    /// Keyframes go to a runner once, until nobody named them for long: then it lets them
    /// go and BAE sends them again.
    #[test]
    fn keyframes_are_sent_once() {
        let (mut bae, mut runner) = (KeysHeld::default(), KeysHeld::default());
        let mut has = std::collections::HashSet::new();
        let mut sent = |ids: &[u64]| {
            let mut message = layers(ids);
            bae.leave_out(&mut message);
            let bytes = serde_json::to_vec(&message).unwrap();
            let mut read: Vec<CompLayer> = serde_json::from_slice(&bytes).unwrap();
            let mut new = 0;
            each(&mut read, &mut |set| {
                if set.streams.is_some() {
                    has.insert(set.id);
                    new += 1;
                }
                assert!(has.contains(&set.id), "{} is not there", set.id);
            });
            for id in runner.name(&mut read) {
                has.remove(&id);
            }
            new
        };
        assert_eq!(sent(&[1, 2]), 2);
        assert_eq!(sent(&[1, 2]), 0);
        assert_eq!(sent(&[1, 3]), 1);
        for _ in 0..KEPT_FOR + 2 {
            assert_eq!(sent(&[1]), 0);
        }
        assert_eq!(sent(&[1, 2, 3]), 2);
    }
}
