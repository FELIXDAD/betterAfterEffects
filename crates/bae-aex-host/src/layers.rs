//! The layers of a comp as an effect in it is told of them, once. A comp of a hundred layers
//! with a plug-in on each second one is a hundred times the same long list in every frame, and
//! as often again in the questions before it: BAE sends a list to a runner when it is another
//! one, and its number after that.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::ipc::CompLayer;
use crate::keys::each;

/// The layers of a comp at a time, the top one first. Whoever has the same list shares it.
#[derive(Clone, Default)]
pub struct CompList(Option<Arc<List>>);

struct List {
    id: u64,
    layers: Vec<CompLayer>,
}

impl CompList {
    /// `layers` at `time` (comp seconds). Two lists with one number are the same: it goes by
    /// all that is in them, their order and the time.
    pub fn new(layers: Vec<CompLayer>, time: f64) -> Self {
        if layers.is_empty() {
            return CompList(None);
        }
        // (Keyframes have a number of their own.)
        let mut bare = layers.clone();
        each(&mut bare, &mut |set| set.streams = None);
        let mut said = Said(DefaultHasher::new());
        time.to_bits().hash(&mut said.0);
        bare.len().hash(&mut said.0);
        if serde_json::to_writer(&mut said, &bare).is_err() {
            // Not to be told from others: a number nothing else has.
            static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let one = LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            ("no other", one).hash(&mut said.0);
        }
        let id = said.0.finish().max(1);
        CompList(Some(Arc::new(List { id, layers })))
    }

    /// Its number; 0: there are no layers.
    pub fn id(&self) -> u64 {
        self.0.as_ref().map_or(0, |list| list.id)
    }
}

impl Deref for CompList {
    type Target = [CompLayer];

    fn deref(&self) -> &[CompLayer] {
        self.0.as_ref().map_or(&[], |list| &list.layers)
    }
}

impl PartialEq for CompList {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl std::fmt::Debug for CompList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// Takes what is written as its number.
struct Said(DefaultHasher);

impl std::io::Write for Said {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.write(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A list in a message.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ListTold {
    /// [`CompList::id`].
    pub id: u64,
    /// Its layers; `None`: the runner has them, or there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layers: Option<Vec<CompLayer>>,
}

/// So many lists a runner has: those of the frames that are prepared at the same time.
const MOST: usize = 12;

/// Which lists a runner has, the last named one last. BAE and the runner each have one of
/// these and go through the same messages with it, so that they agree.
#[derive(Debug, Default)]
pub struct ListsHeld(VecDeque<u64>);

impl ListsHeld {
    /// Whether the list `id` is one of them.
    pub fn has(&self, id: u64) -> bool {
        self.0.contains(&id)
    }

    /// A message about the list `id`; the one the runner lets go for it.
    pub fn name(&mut self, id: u64) -> Option<u64> {
        self.0.retain(|held| *held != id);
        self.0.push_back(id);
        (self.0.len() > MOST).then(|| self.0.pop_front()).flatten()
    }

    /// As if none had been named.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layers(names: &[&str]) -> Vec<CompLayer> {
        let one = |(i, name): (usize, &&str)| {
            let mut layer = crate::ipc::layer_of(i as u32 + 1);
            layer.effects = vec![(*name).to_owned()];
            layer
        };
        names.iter().enumerate().map(one).collect()
    }

    /// Whatever is another one makes it another list: a layer more or less, another order,
    /// name, place or time.
    #[test]
    fn a_list_has_the_number_of_what_is_in_it() {
        let of = |layers: Vec<CompLayer>| CompList::new(layers, 1.5);
        let list = of(layers(&["a", "b", "c"]));
        assert_eq!(list, of(layers(&["a", "b", "c"])));
        assert_eq!(list.len(), 3);
        let mut moved = layers(&["a", "b", "c"]);
        moved[1].to_world = Some([[2.0; 4]; 4]);
        let mut later = layers(&["a", "b", "c"]);
        later[2].out_point += 1.0;
        let mut turned = layers(&["a", "b", "c"]);
        turned.reverse();
        let others = [
            of(layers(&["a", "b"])),
            of(layers(&["a", "b", "c", "d"])),
            of(layers(&["a", "b", "x"])),
            of(moved),
            of(later),
            of(turned),
            CompList::new(layers(&["a", "b", "c"]), 1.6),
            of(Vec::new()),
        ];
        for (i, other) in others.iter().enumerate() {
            assert_ne!(list, *other, "{i}");
        }
        assert_eq!(CompList::default(), of(Vec::new()));
    }

    /// Both sides let the same lists go, whatever they are named in.
    #[test]
    fn both_sides_hold_the_same_lists() {
        let (mut bae, mut runner) = (ListsHeld::default(), ListsHeld::default());
        let mut has = std::collections::HashSet::new();
        for step in 0..500u64 {
            let id = 1 + step * step % 23;
            let told = !bae.has(id);
            bae.name(id);
            // In the runner.
            if told {
                has.insert(id);
            }
            assert!(has.contains(&id), "step {step}: it has not {id}");
            if let Some(gone) = runner.name(id) {
                has.remove(&gone);
            }
            assert!(has.len() <= MOST);
        }
    }
}
