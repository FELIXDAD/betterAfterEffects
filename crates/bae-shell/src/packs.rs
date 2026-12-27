//! The packs in this program (`docs/packs.md`): libraries with a workspace of their own that
//! come along with BAE, and are part of it only when the user wants them. One that is off is not
//! asked for anything: no menu, panel, tool or command of it is there, and nothing of it runs.

use bae_app::AppBuilder;
use bae_platform::{AppDirs, Product};
use bae_prefs::{Preferences, PrefsStore};

/// Its page in Preferences.
pub const PAGE: &str = "packs";

/// A library with a workspace of its own.
#[derive(Debug, Clone, Copy)]
pub struct Pack {
    /// The program it is on its own.
    pub product: &'static Product,
    pub module: fn(&mut AppBuilder),
}

impl Pack {
    /// Its setting.
    fn key(&self) -> String {
        format!("{PAGE}.{}", self.product.binary)
    }

    /// Whether the user wants it.
    fn is_on(&self, prefs: &Preferences) -> bool {
        prefs.bool(&self.key())
    }
}

/// The packs that came along, whether they are on or not.
#[derive(Debug, Clone, Copy, Default)]
pub struct Packs(pub &'static [Pack]);

/// Adds those of `packs` that are on. (The program is put together before it reads its
/// preferences: the file is only looked at.)
pub(crate) fn add(packs: &'static [Pack], prefs: &Preferences, builder: &mut AppBuilder) {
    builder.insert_resource(Packs(packs));
    for pack in packs.iter().filter(|pack| pack.is_on(prefs)) {
        // (Its words are its own: Illustrator's Chinese is not After Effects'.)
        bae_ui::i18n::register_for(pack.product.workspace, || (pack.module)(builder));
    }
}

/// The preferences as they are before the program starts.
pub(crate) fn preferences(packs: &[Pack], dirs: &AppDirs) -> Preferences {
    if packs.is_empty() {
        return Preferences::default();
    }
    PrefsStore::peek(dirs.config_file(bae_prefs::FILE_NAME))
}

/// Preferences with all of `packs` on.
#[cfg(any(windows, test))]
pub(crate) fn every(packs: &[Pack]) -> Preferences {
    let mut prefs = Preferences::default();
    for pack in packs {
        prefs.set(&pack.key(), true);
    }
    prefs
}

#[cfg(test)]
mod tests {
    use bae_app::App;
    use bae_ui::craft::{Craft, has};
    use bae_ui::workspace::MOTION;
    use bae_ui::{ActionHandler, MenuItemSpec, WorkspacePreset};

    use super::*;

    const PACKS: &[Pack] = &[
        Pack {
            product: &bae_platform::BAI,
            module: |app| {
                app.add_module(bae_ui_draw::DrawUiModule);
            },
        },
        Pack {
            product: &bae_platform::BPR,
            module: |app| {
                app.add_module(bae_ui_edit::EditUiModule);
            },
        },
        Pack {
            product: &bae_platform::BPS,
            module: |app| {
                app.add_module(bae_ui_photo::PhotoUiModule);
            },
        },
    ];

    fn bae(prefs: &Preferences) -> App {
        let program = crate::Program {
            packs: PACKS,
            ..crate::BAE
        };
        crate::assemble(program, prefs, AppBuilder::new()).build()
    }

    /// The menu items and the actions there are in BAE's own workspaces, but for the way to the
    /// other workspaces.
    fn in_front(app: &mut App) -> (Vec<String>, Vec<String>) {
        let menu = app.registry::<MenuItemSpec>().snapshot();
        let items = menu.iter().filter(|e| {
            let item = e.item();
            has(item.workspace.as_deref(), MOTION) && item.path[..] != ["Window", "Workspace"]
        });
        let items = items.map(|e| format!("{:?} {}", e.item().path, e.item().title));
        let mut items: Vec<_> = items.collect();
        let handlers = app.registry::<dyn ActionHandler>().snapshot();
        let handlers = handlers
            .iter()
            .filter(|e| has(e.item().workspace(), MOTION));
        let mut actions: Vec<_> = handlers.flat_map(|e| e.item().actions()).collect();
        items.sort();
        actions.sort();
        (items, actions)
    }

    /// In one program the packs get along with BAE and with each other, and BAE's own workspaces
    /// are what they are without them.
    #[test]
    fn packs_leave_baes_own_workspaces_as_they_are() {
        let crafts = |app: &mut App| -> Vec<String> {
            let crafts = app.registry::<dyn Craft>().snapshot();
            crafts.iter().map(|e| e.id().to_string()).collect()
        };
        let mut plain = crate::assemble_modules(AppBuilder::new()).build();
        let own = in_front(&mut plain);

        let mut off = bae(&Preferences::default());
        assert_eq!(crafts(&mut off), [MOTION]);
        assert_eq!(in_front(&mut off), own);

        let words = bae_ui::i18n::all_pairs();
        let mut on = bae(&every(PACKS));
        let mut all = crafts(&mut on);
        all.sort();
        assert_eq!(all, ["draw", "edit", MOTION, "photo"]);
        assert_eq!(in_front(&mut on), own);
        // BAE's Chinese stays as it was, whatever a pack calls the same thing.
        for (en, zh) in words {
            assert_eq!(bae_ui::i18n::translation(en), Some(zh), "{en}");
        }
        let own_words = || bae_ui::i18n::has_translation("Object");
        assert!(bae_ui::i18n::register_for(
            bae_ui::workspace::DRAW,
            own_words
        ));
        // Each brings a workspace to switch to, and none takes the place of BAE's.
        let presets = on.registry::<WorkspacePreset>().snapshot();
        let of = |app: &mut App| app.registry::<WorkspacePreset>().snapshot().iter().count();
        assert!(presets.iter().count() >= of(&mut plain) + PACKS.len());
    }

    /// Every pack there is has its setting, and is off until the user asks for it.
    #[test]
    fn packs_are_off_until_they_are_wanted() {
        for pack in PACKS {
            let mut prefs = Preferences::default();
            assert!(!pack.is_on(&prefs), "{}", pack.product.name);
            assert!(prefs.set(&pack.key(), true));
            assert!(pack.is_on(&prefs), "{}", pack.product.name);
        }
    }
}
