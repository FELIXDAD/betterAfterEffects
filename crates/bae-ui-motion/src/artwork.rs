//! Edit ▸ Paste of vector artwork another program copied (Illustrator's Edit ▸ Copy):
//! its objects as editable layers in the comp.

use std::fmt;
use std::sync::Arc;

use bae_motion::query;
use bae_platform::clipboard::Artwork;
use bae_ui::PanelContext;
use serde_json::json;

use crate::common;
use crate::session::{Pending, Session, SharedSession};

/// The system clipboard, as far as artwork goes.
pub trait Source: Send + Sync {
    /// Changes whenever any program copies something.
    fn sequence(&self) -> Option<u64>;
    fn has_artwork(&self) -> bool;
    /// The artwork and the text copied with it.
    fn read(&self) -> Option<(Artwork, Option<String>)>;
}

/// The one of this computer.
struct System;

impl Source for System {
    fn sequence(&self) -> Option<u64> {
        bae_platform::clipboard::sequence()
    }
    fn has_artwork(&self) -> bool {
        bae_platform::clipboard::has_artwork()
    }
    fn read(&self) -> Option<(Artwork, Option<String>)> {
        let artwork = bae_platform::clipboard::artwork()?;
        Some((artwork, crate::text_outlines::clipboard_text()))
    }
}

/// Which copy is the last one: BAE's own are not on the system clipboard.
#[derive(Default)]
pub struct Clipboard {
    /// Only in the app's window: `None` without one (exports, scripts, tests).
    pub source: Option<Arc<dyn Source>>,
    /// The system clipboard's number at the last Copy in BAE.
    own: Option<u64>,
}

impl fmt::Debug for Clipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Clipboard({:?})", self.own)
    }
}

impl Clipboard {
    /// Reads the system clipboard.
    pub fn system() -> Self {
        Self {
            source: Some(Arc::new(System)),
            own: None,
        }
    }

    /// Something was copied in BAE: Paste pastes that until another program copies.
    pub(crate) fn copied_here(&mut self) {
        self.own = self.source.as_ref().and_then(|s| s.sequence());
    }

    /// Whether Paste pastes another program's artwork.
    pub(crate) fn is_last(&self) -> bool {
        self.source.as_ref().is_some_and(|s| {
            let now = s.sequence();
            now.is_some() && now != self.own && s.has_artwork()
        })
    }
}

/// Edit ▸ Paste. False: another program's artwork is not what was copied last, or there is
/// nothing in it.
pub(crate) fn paste(cx: &mut PanelContext<'_>, session: &SharedSession) -> bool {
    let Some(source) = ({
        let s = session.lock();
        s.artwork.is_last().then(|| s.artwork.source.clone())
    })
    .flatten() else {
        return false;
    };
    let Some(info) = common::active_comp(cx.stage, session) else {
        return false;
    };
    let Some((copied, text)) = source.read() else {
        return false;
    };
    let size = [f64::from(info.width), f64::from(info.height)];
    let native = copied.native.as_deref();
    let artwork = bae_interop_ai::read_clipboard(&copied.pdf, native, text.as_deref())
        .and_then(|c| bae_interop_ai::artwork_layers(&c, size));
    let artwork = match artwork {
        Ok(a) => a,
        Err(error) => {
            tracing::warn!(%error, "the copied artwork could not be read");
            return false;
        }
    };
    for warning in &artwork.warnings {
        tracing::info!(%warning, "pasting artwork");
    }
    if artwork.layers.is_empty() {
        return false;
    }
    let folder = query::layers_folder(&info.path);
    let layers: Vec<_> = (artwork.layers.into_iter())
        .filter_map(|tree| {
            Some(bae_motion::CopiedLayer {
                path: folder.child(&tree.name).ok()?,
                tree,
                parent: None,
            })
        })
        .collect();
    let before = query::comp_layers(cx.stage, &info.path);
    let mut s = session.lock();
    let above = before.iter().find(|l| s.selected_layers.contains(l));
    cx.invoke_with(
        "layer.paste",
        json!({"comp": info.path, "layers": layers, "above": above}),
    );
    s.expect(Pending::NewLayers {
        comp: info.path.clone(),
        before,
    });
    true
}

impl Session {
    /// Paste reads what other programs copy, too.
    pub fn use_system_clipboard(&mut self) {
        self.artwork = Clipboard::system();
    }
}
