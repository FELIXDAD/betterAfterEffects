//! Keyboard lock states, which egui and winit do not report: the shell reads
//! them from the system every frame into this app resource.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, Default)]
pub struct KeyLocks(Arc<AtomicBool>);

impl KeyLocks {
    pub fn set_caps_lock(&self, on: bool) {
        self.0.store(on, Ordering::Relaxed);
    }

    pub fn caps_lock(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Whether Caps Lock is on (AE: the viewers stop refreshing).
pub fn caps_lock(resources: &bae_app::Resources) -> bool {
    resources.get::<KeyLocks>().is_some_and(KeyLocks::caps_lock)
}
