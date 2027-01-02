//! Items this program has no workspace for: drawings in BAE, compositions in BPR. They are in the
//! list, for the project shows them; a double-click has their own program open them.

use std::sync::Arc;

use bae_app::AppBuilder;
use bae_model::{PrimPath, PrimType, Stage};
use bae_ui::icons::Icon;

use super::{Facts, ItemKind};

struct Elsewhere {
    name: &'static str,
    icon: Icon,
    home: &'static str,
}

impl ItemKind for Elsewhere {
    fn type_name(&self) -> &'static str {
        self.name
    }

    fn icon(&self) -> Icon {
        self.icon
    }

    fn facts(&self, stage: &Stage, item: &PrimPath) -> Facts {
        let Some(comp) = bae_motion::query::comp_info(stage, item) else {
            return Facts {
                size: bae_model::document::still(stage, item),
                ..Facts::default()
            };
        };
        Facts {
            size: Some([f64::from(comp.width), f64::from(comp.height)]),
            rate: Some(comp.frame_rate),
            start: Some(comp.display_start),
            duration: Some(comp.duration),
            used: None,
        }
    }

    fn home(&self) -> Option<&'static str> {
        Some(self.home)
    }
}

/// Adds the kinds no module of this program has. After all of them.
pub fn register(app: &mut AppBuilder) {
    // (The programs that have them say so themselves.)
    bae_ui::i18n::register_base([
        ("Sequence", "序列"),
        ("BAI Document", "BAI 文档"),
        ("BPS Document", "BPS 文档"),
    ]);
    let kinds = app.registry::<dyn ItemKind>();
    for (kind, name, icon, home) in [
        (
            PrimType::COMP,
            "Composition",
            Icon::Composition,
            bae_motion::query::COMPS_FOLDER,
        ),
        (
            PrimType::SEQUENCE,
            "Sequence",
            Icon::FilmStrip,
            "/sequences",
        ),
        (PrimType::DRAWING, "BAI Document", Icon::Pen, "/drawings"),
        (PrimType::PHOTO, "BPS Document", Icon::Brush, "/photos"),
    ] {
        if !kinds.contains(kind.as_str()) {
            let home = home.trim_start_matches('/');
            let of: Arc<dyn ItemKind> = Arc::new(Elsewhere { name, icon, home });
            let _ = app.register_arc(kind.as_str().to_owned(), of);
        }
    }
}
