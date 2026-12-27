//! The menu bar and its shortcuts, out of a table: all of the original's lines are there from the
//! start, and those nobody handles yet are grey.

use bae_app::AppBuilder;
use bae_ui::action::ids::OPEN_PANEL;
use bae_ui::menu::{MenuItemSpec, MenuPos};
use bae_ui::{Binding, Chord, Invocation};
use serde_json::json;

use super::{Kind, Names, Part, Place, Tables};

/// A craft's menu bar.
#[derive(Clone, Copy)]
pub struct Menus {
    pub tables: &'static Tables,
    /// The `menubar`'s.
    pub id: &'static str,
    /// The craft's workspace: the menus are there only in it.
    pub workspace: &'static str,
    /// Before the id of a line that is an action of the craft's own: `draw.` makes `draw.group`.
    pub prefix: &'static str,
}

/// A line of it.
struct Line {
    path: Vec<&'static str>,
    path_zh: Vec<&'static str>,
    levels: Vec<MenuPos>,
    part: &'static Part,
}

impl Menus {
    /// The lines from the first menu to the last, with those that only hold a place.
    fn lines(&self) -> Vec<Line> {
        let mut out = Vec::new();
        for menu in self.tables.get(self.id).iter().flat_map(|w| &w.parts) {
            go(menu, &[], &[], &mut out);
        }
        out
    }

    /// What a line does.
    pub fn invocation(&self, part: &Part) -> Invocation {
        let runs = part.runs;
        let panel = |id: &'static str| match id.strip_prefix("panel:") {
            Some(id) => Some(id),
            None => {
                let window = self.tables.get(id);
                window.filter(|w| w.place == Place::Panel).map(|w| w.id)
            }
        };
        if let Some(id) = runs.opens.and_then(panel) {
            return Invocation::with_params(OPEN_PANEL, json!({"id": id}));
        }
        match (runs.opens, runs.action) {
            (Some(id), _) => Invocation::new(id),
            (None, Some(action)) => Invocation::new(action),
            (None, None) => Invocation::new(format!("{}{}", self.prefix, part.id)),
        }
    }

    /// The menu items, by the ids they are registered with.
    pub fn items(&self) -> Vec<(String, MenuItemSpec)> {
        let lines = self.lines().into_iter();
        let item = |(i, line): (usize, Line)| {
            let part = line.part;
            let does = self.invocation(part);
            let mut item = MenuItemSpec::new(&line.path, part.name.en, does.id)
                .params(does.params)
                .at(line.levels)
                .workspace(self.workspace);
            item.title_zh = Some(part.name.zh.to_owned());
            item.path_zh = line.path_zh.iter().map(|zh| (*zh).to_owned()).collect();
            let item = match part.kind {
                Kind::Item => item.needs_handler(),
                // A title over the lines under it.
                Kind::Note => item.enabled_when(|_| false),
                _ => item.placeholder(),
            };
            let id = match part.kind {
                Kind::Item => format!("{}{}", self.prefix, part.id),
                _ => format!("{}{}.{i}", self.prefix, self.id),
            };
            (id, item)
        };
        lines.enumerate().map(item).collect()
    }

    /// The shortcuts.
    pub fn bindings(&self) -> Vec<Binding> {
        let keys = self.lines().into_iter().filter_map(|line| {
            let does = self.invocation(line.part);
            let binding = Binding::new(line.part.runs.key?, &does.id);
            Some(binding.params(does.params))
        });
        keys.collect()
    }

    /// The names of the menus in both languages, for what shows their paths.
    fn names(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        if let Some(window) = self.tables.get(self.id) {
            window.each(&mut |part| {
                if part.kind == Kind::Menu {
                    out.push((part.name.en, part.name.zh));
                }
            });
        }
        out
    }

    /// Registers the menus. (The shortcuts go into the craft's keymap.) `each` can say more of a
    /// line: when it is grey, whether it has a check mark.
    pub fn register(
        &self,
        app: &mut AppBuilder,
        each: &dyn Fn(&str, MenuItemSpec) -> MenuItemSpec,
    ) {
        // (Another craft can have another word for the same one: the first stays.)
        let new = self.names().into_iter();
        let new = new.filter(|(en, _)| !bae_ui::i18n::has_translation(en));
        bae_ui::i18n::register(&new.collect::<Vec<_>>());
        let owner = app.current_owner();
        app.registry::<MenuItemSpec>().batch(|tx| {
            for (id, item) in self.items() {
                let item = each(&id, item);
                if let Err(error) = tx.register(owner.clone(), id.clone(), item) {
                    debug_assert!(false, "{id}: {error}");
                }
            }
        });
    }

    /// What is wrong with it: a window that is not there, a key that is none or is there twice.
    pub fn check(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut keys: Vec<(Chord, &str)> = Vec::new();
        for Line { part, .. } in self.lines() {
            let id = part.id;
            if let Some(window) = part.runs.opens
                && !window.starts_with("panel:")
                && self.tables.get(window).is_none()
            {
                out.push(format!("`{id}` opens `{window}`, which is not there"));
            }
            let Some(key) = part.runs.key else { continue };
            match Chord::parse(key) {
                Err(error) => out.push(format!("`{id}`: {error}")),
                Ok(chord) => {
                    if let Some((_, other)) = keys.iter().find(|(k, _)| *k == chord) {
                        out.push(format!("`{id}` has the key of `{other}`: {key}"));
                    }
                    keys.push((chord, id));
                }
            }
        }
        out
    }
}

/// The lines of `menu` and of those in it.
fn go(menu: &'static Part, path: &[Names], above: &[MenuPos], out: &mut Vec<Line>) {
    let mut path = path.to_vec();
    path.push(menu.name);
    let mut group = 0;
    let mut line = |part: &'static Part, levels: Vec<MenuPos>| {
        out.push(Line {
            path: path.iter().map(|name| name.en).collect(),
            path_zh: path.iter().map(|name| name.zh).collect(),
            levels,
            part,
        });
    };
    let mut inside = Vec::new();
    let system = match cfg!(target_os = "macos") {
        true => "mac",
        false => "windows",
    };
    let here = |p: &&'static Part| p.runs.on.is_none_or(|on| on == system);
    let mut parts: Vec<&'static Part> = menu.parts.iter().filter(here).collect();
    if menu.sorted {
        for run in parts.split_mut(|p| p.kind == Kind::Line) {
            run.sort_by_key(|p| p.name.get());
        }
    }
    for (order, part) in parts.into_iter().enumerate() {
        let mut levels = above.to_vec();
        levels.push(MenuPos::new(group, order as i32));
        match part.kind {
            Kind::Line => group += 1,
            Kind::Menu => inside.push((part, levels)),
            _ => line(part, levels),
        }
    }
    // One that is filled while the program runs (the recent files).
    if menu.parts.is_empty() {
        let mut levels = above.to_vec();
        levels.push(MenuPos::new(0, 0));
        line(menu, levels);
    }
    for (part, levels) in inside {
        go(part, &path, &levels, out);
    }
}
