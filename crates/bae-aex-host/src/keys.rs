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
/// ([`crate::ipc::stream_numbers`] of them is AE's); a marker's is a
/// [`crate::ipc::Marker`] as JSON.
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

/// And sooner, when there are more keyframes than these: dragging a layer that has
/// thousands makes a set at every step.
const MOST_KEYS: usize = 200_000;

/// Which sets a runner has. BAE and the runner each have one of these and go through the
/// same messages with it, so that they agree.
#[derive(Debug, Default)]
pub struct KeysHeld {
    message: u64,
    named: HashMap<u64, Named>,
}

#[derive(Clone, Copy, Debug)]
struct Named {
    /// The last message that did.
    last: u64,
    keys: usize,
}

impl KeysHeld {
    /// A message about `layers`: BAE leaves out what the runner has.
    pub fn leave_out(&mut self, layers: &mut [CompLayer]) {
        let mut has = Vec::new();
        each(layers, &mut |set| {
            if self.named.contains_key(&set.id) {
                has.push(set.id);
            }
        });
        self.name(layers);
        each(layers, &mut |set| {
            if has.contains(&set.id) {
                set.streams = None;
            }
        });
    }

    /// Whether the runner has all the sets of `layers`.
    pub fn has(&self, layers: &[CompLayer]) -> bool {
        let mut all = true;
        see(layers, &mut |set| all &= self.named.contains_key(&set.id));
        all
    }

    /// A message about `layers`; the sets the runner lets go after it.
    pub fn name(&mut self, layers: &[CompLayer]) -> Vec<u64> {
        self.message += 1;
        let now = self.message;
        see(layers, &mut |set| {
            let count = || {
                let streams = set.streams.as_deref().unwrap_or_default();
                streams.iter().map(|s| s.keys.len()).sum()
            };
            let named = self.named.entry(set.id);
            let named = named.or_insert_with(|| Named {
                last: now,
                keys: count(),
            });
            named.last = now;
        });
        // The longest unnamed first; both sides in the same order.
        let mut old: Vec<_> = (self.named.iter())
            .filter(|(_, n)| n.last < now)
            .map(|(id, n)| (n.last, *id, n.keys))
            .collect();
        old.sort_unstable();
        let mut all: usize = self.named.values().map(|n| n.keys).sum();
        let mut gone = Vec::new();
        for (last, id, keys) in old {
            if now - last <= KEPT_FOR && all <= MOST_KEYS {
                break;
            }
            all -= keys;
            self.named.remove(&id);
            gone.push(id);
        }
        gone
    }
}

/// `f` of the sets of `layers` and of the comps they show.
fn see(layers: &[CompLayer], f: &mut impl FnMut(&KeySet)) {
    for l in layers {
        l.keys.iter().for_each(&mut *f);
        if let Some(nested) = &l.nested {
            see(&nested.layers, f);
        }
    }
}

/// [`see`], to change them.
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

    /// Layers with `keys` keyframes each.
    fn layers(ids: &[u64], keys: usize) -> Vec<CompLayer> {
        let key = (Time::ZERO, Keyframe::linear(bae_model::Value::Float(0.0)));
        let stream = StreamKeys {
            which: 1,
            keys: vec![key; keys],
            spatial: false,
        };
        let streams: Arc<[StreamKeys]> = Arc::from([stream]);
        let one = |id: &u64| {
            let mut layer = crate::ipc::layer_of(*id as u32);
            layer.keys = Some(KeySet {
                id: *id,
                streams: Some(streams.clone()),
            });
            layer
        };
        ids.iter().map(one).collect()
    }

    /// Dragging a layer with 20,000 keyframes: a set at every step, few of them kept, on
    /// both sides the same.
    #[test]
    fn dragging_does_not_pile_them_up() {
        let (mut bae, mut runner) = (KeysHeld::default(), KeysHeld::default());
        for step in 0..60 {
            let mut message = layers(&[step + 100], 20_000);
            bae.leave_out(&mut message);
            assert!(message[0].keys.as_ref().unwrap().streams.is_some());
            runner.name(&message);
            assert!(runner.named.len() <= 10, "{}", runner.named.len());
            let ids = |k: &KeysHeld| {
                let mut ids: Vec<u64> = k.named.keys().copied().collect();
                ids.sort_unstable();
                ids
            };
            assert_eq!(ids(&bae), ids(&runner));
        }
    }

    /// Keyframes go to a runner once, until nobody named them for long: then it lets them
    /// go and BAE sends them again.
    #[test]
    fn keyframes_are_sent_once() {
        let (mut bae, mut runner) = (KeysHeld::default(), KeysHeld::default());
        let mut has = std::collections::HashSet::new();
        let mut sent = |ids: &[u64]| {
            let mut message = layers(ids, 3);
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
            for id in runner.name(&read) {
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
