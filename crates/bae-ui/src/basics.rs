//! The menu items and shortcuts a program needs whatever it is for: files, undo,
//! workspaces, preferences, help. The shell runs all of them.
//!
//! BAI and BPR start with these. BAE has After Effects' whole menus instead
//! (`bae-ui-motion`'s catalog).

use serde_json::json;

use crate::action::ids;
use crate::keymap::Binding;
use crate::menu::{APP_MENU, MenuItemSpec, MenuPos};

/// The items, with their registry ids. `workspace`: whose they are; `title`: its name in
/// Window ▸ Workspace. A module with an item of the same path and title of its own leaves
/// it out here.
pub fn menu_items(workspace: &str, title: &str) -> Vec<(String, MenuItemSpec)> {
    let at = |group, order| vec![MenuPos::new(group, order)];
    let item = |menu: &str, title: &str, action: &str, group: i32, order: i32| {
        MenuItemSpec::new(&[menu], title, action).at(at(group, order))
    };
    let space = |title: &str, action: &str, group: i32, order: i32| {
        MenuItemSpec::new(&["Window", "Workspace"], title, action)
            .at(vec![MenuPos::new(0, 1), MenuPos::new(group, order)])
    };
    let settings = json!({ "page": "startup_repair" });
    let mut items = vec![
        (
            "file.new",
            item("File", "New Project", ids::NEW_PROJECT, 0, 0),
        ),
        (
            "file.open",
            item("File", "Open Project...", ids::OPEN_PROJECT, 0, 1),
        ),
        // The shell lists the recent projects here.
        (
            "file.open_recent",
            MenuItemSpec::new(
                &["File", "Open Recent"],
                "(recent projects)",
                ids::OPEN_RECENT,
            )
            .at(vec![MenuPos::new(0, 2), MenuPos::new(0, 0)])
            .placeholder(),
        ),
        (
            "file.close",
            item("File", "Close Project", ids::CLOSE_PROJECT, 1, 0),
        ),
        ("file.save", item("File", "Save", ids::SAVE, 1, 1)),
        (
            "file.save_as",
            item("File", "Save As...", ids::SAVE_AS, 1, 2),
        ),
        (
            "file.save_a_copy",
            item("File", "Save a Copy...", ids::SAVE_A_COPY, 1, 3),
        ),
        ("file.revert", item("File", "Revert", ids::REVERT, 1, 4)),
        ("edit.undo", item("Edit", "Undo", ids::UNDO, 0, 0)),
        ("edit.redo", item("Edit", "Redo", ids::REDO, 0, 1)),
        // Of the panel in front, or of a text field.
        (
            "edit.cut",
            item("Edit", "Cut", "edit.cut", 1, 0).needs_handler(),
        ),
        (
            "edit.copy",
            item("Edit", "Copy", "edit.copy", 1, 1).needs_handler(),
        ),
        (
            "edit.paste",
            item("Edit", "Paste", "edit.paste", 1, 2).needs_handler(),
        ),
        (
            "edit.shortcuts",
            item("Edit", "Keyboard Shortcuts", ids::KEYBOARD_SHORTCUTS, 9, 0),
        ),
        ("window.workspace.own", {
            let own = workspace.to_owned();
            space(title, ids::SWITCH_WORKSPACE, 0, 0)
                .params(json!({ "id": workspace }))
                .checked_when(move |cx| cx.workspace == own)
        }),
        (
            "window.workspace.reset",
            space("Reset to Saved Layout", ids::RESET_WORKSPACE, 1, 0),
        ),
        (
            "window.workspace.save",
            space("Save Changes to this Workspace", ids::SAVE_WORKSPACE, 1, 1),
        ),
        (
            "window.workspace.new",
            space("Save as New Workspace...", ids::NEW_WORKSPACE, 1, 2),
        ),
        (
            "window.workspace.edit",
            space("Edit Workspaces...", ids::EDIT_WORKSPACES, 2, 0),
        ),
        ("help.help", item("Help", "BAE Help", ids::HELP, 0, 0)),
    ];
    // About, Preferences and Quit: in the application menu on macOS.
    items.extend(if cfg!(target_os = "macos") {
        vec![
            ("app.about", item(APP_MENU, "About BAE", ids::ABOUT, 0, 0)),
            (
                "app.settings",
                item(APP_MENU, "Settings...", crate::settings::ACTION, 1, 0).params(settings),
            ),
            (
                "app.services",
                item(APP_MENU, "Services", "app.services", 2, 0),
            ),
            ("app.hide", item(APP_MENU, "Hide BAE", "app.hide", 3, 0)),
            (
                "app.hide_others",
                item(APP_MENU, "Hide Others", "app.hide_others", 3, 1),
            ),
            (
                "app.show_all",
                item(APP_MENU, "Show All", "app.show_all", 3, 2),
            ),
            ("app.quit", item(APP_MENU, "Quit BAE", ids::QUIT, 4, 0)),
        ]
    } else {
        vec![
            ("file.exit", item("File", "Exit", ids::QUIT, 9, 0)),
            (
                "edit.preferences",
                item("Edit", "Preferences...", crate::settings::ACTION, 9, 1).params(settings),
            ),
            ("help.about", item("Help", "About BAE", ids::ABOUT, 1, 0)),
        ]
    });
    items
        .into_iter()
        .map(|(id, item)| (format!("{workspace}.{id}"), item.workspace(workspace)))
        .collect()
}

/// The shortcuts of [`menu_items`] that are the same in After Effects, Illustrator and
/// Premiere (Windows `Ctrl` = macOS `Cmd`).
pub fn bindings() -> Vec<Binding> {
    vec![
        Binding::new("Cmd+O", ids::OPEN_PROJECT),
        Binding::new("Cmd+S", ids::SAVE),
        Binding::new("Cmd+Shift+S", ids::SAVE_AS),
        Binding::new("Cmd+W", ids::CLOSE_PANEL),
        Binding::new("Cmd+Q", ids::QUIT),
        Binding::new("Cmd+Z", ids::UNDO),
        Binding::new("Cmd+Shift+Z", ids::REDO),
    ]
}

/// Their names in Chinese, for who has menus of its own and takes some of these.
pub fn names_in_chinese() {
    crate::i18n::register(ZH);
}

/// What the module of the workspace `id` registers to have them.
pub fn register(app: &mut bae_app::AppBuilder, id: &str, title: &str) {
    crate::i18n::register(ZH);
    let owner = app.current_owner();
    app.registry::<MenuItemSpec>().batch(|tx| {
        for (id, item) in menu_items(id, title) {
            if !tx.contains(&id) {
                let _ = tx.register(owner.clone(), id, item);
            }
        }
    });
}

const ZH: &[(&str, &str)] = &[
    ("File", "文件"),
    ("Edit", "编辑"),
    ("Window", "窗口"),
    ("Help", "帮助"),
    ("Workspace", "工作区"),
    ("Open Recent", "打开最近的文件"),
    ("Cut", "剪切"),
    ("Copy", "复制"),
    ("Paste", "粘贴"),
    ("Settings...", "设置..."),
    ("Preferences...", "首选项..."),
    ("Services", "服务"),
    ("Hide BAE", "隐藏 BAE"),
    ("Hide Others", "隐藏其他"),
    ("Show All", "全部显示"),
    ("Quit BAE", "退出 BAE"),
    ("Exit", "退出"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_a_chinese_title_and_an_id_of_its_own() {
        crate::i18n::register(ZH);
        let items = menu_items("draw", "Essentials");
        let ids: std::collections::HashSet<_> = items.iter().map(|(id, _)| id).collect();
        assert_eq!(ids.len(), items.len());
        for (id, item) in &items {
            assert_eq!(item.workspace.as_deref(), Some("draw"), "{id}");
            for text in item.path.iter().chain([&item.title]) {
                // (The workspace's title is its module's, the application menu has the
                // program's name, a placeholder is not shown.)
                if text == "Essentials" || text == APP_MENU || item.is_placeholder {
                    continue;
                }
                assert!(crate::i18n::has_translation(text), "{id}: {text}");
            }
        }
    }

    #[test]
    fn the_shortcuts_do_not_conflict() {
        let map = crate::Keymap::new("Basics", bindings());
        assert!(map.conflicts().is_empty(), "{:?}", map.conflicts());
    }
}
