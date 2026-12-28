//! The lists of comp layers that BAE sent: kept as long as BAE counts on them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use bae_aex_host::ipc::CompLayer;
use bae_aex_host::layers::{ListTold, ListsHeld};

use super::{keys, tree};

#[derive(Default)]
struct Store {
    held: ListsHeld,
    lists: HashMap<u64, Arc<[CompLayer]>>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// The layers a message tells of. `None`: BAE counts on a list that is not here (it cannot be,
/// if both went through the same messages). All others are forgotten then, too, and BAE sends
/// everything again.
pub fn receive_list(told: &mut ListTold) -> Option<Arc<[CompLayer]>> {
    let mut store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    let store = store.get_or_insert_default();
    let ListTold { id, layers } = std::mem::take(told);
    if id == 0 {
        tree::receive_effects(&mut []);
        return Some(Arc::default());
    }
    let list = match layers {
        Some(mut layers) => {
            keys::receive_keys(&mut layers);
            tree::receive_effects(&mut layers);
            let list: Arc<[_]> = layers.into();
            store.lists.insert(id, list.clone());
            list
        }
        None => {
            let Some(list) = store.lists.get(&id).cloned() else {
                *store = Store::default();
                keys::forget_all();
                return None;
            };
            keys::name(&list);
            tree::now(&list);
            list
        }
    };
    if let Some(gone) = store.held.name(id) {
        store.lists.remove(&gone);
    }
    Some(list)
}
