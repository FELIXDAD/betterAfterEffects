//! Windows that are written down, not programmed: panels, option bars and dialogs.
//!
//! What is in a window (its controls, their order, units, ranges, choices and names in both
//! languages) is a text in the `windows` folder of the crate it belongs to
//! (docs/spec/table-windows.md); one piece of code here draws them all. What a control changes
//! the craft says: a panel has a [`Side`], a dialog collects its values and runs a command
//! ([`TableDialogs`]). A control nobody knows is there and grey, and says so: a window can be
//! seen whole before any of it works.
//!
//! The texts are deflated in the program. A crate that has some has this in its build script:
//!
//! ```ignore
//! #[path = "../bae-gpu/build_pack.rs"]
//! mod build_pack;
//! let mut files = build_pack::Files::default();
//! files.add_texts("windows", |p| p.extension().is_some_and(|e| e == "txt"));
//! files.write("windows.bin");
//! ```
//!
//! and reads them with [`tables!`](crate::tables).

mod dialogs;
mod draw;
mod drawing;
mod list;
mod menus;
pub mod once;
mod panel;
pub mod pictures;
mod read;
#[cfg(test)]
mod tests;
mod tools;

use bae_ui::PanelContext;
use bae_ui::i18n::{Lang, lang};
use bae_ui::widgets::NumberKeys;
use egui::Ui;
use serde_json::{Value as Json, json};

pub use dialogs::{DialogSide, TableDialogs, Values};
pub use draw::{menu, show};
pub use drawing::{Drawing, Picture};
pub use list::{Cell, Listed, Row};
pub use menus::Menus;
pub use panel::TablePanel;
pub use tools::tool_keys;

/// Windows of the tables that nobody made yet: what would open one is grey, and says so. (A
/// resource of the app, of all crafts together. Without it each can be looked at.)
#[derive(Clone, Debug, Default)]
pub struct Unmade(std::sync::Arc<std::collections::HashSet<&'static str>>);

impl Unmade {
    pub fn add(app: &mut bae_app::AppBuilder, windows: impl IntoIterator<Item = &'static str>) {
        let known = app.resource::<Unmade>().map(|u| (*u.0).clone());
        let mut all = known.unwrap_or_default();
        all.extend(windows);
        app.insert_resource(Unmade(all.into()));
    }

    /// Whether `runs` opens one of them.
    fn has(cx: &PanelContext<'_>, runs: Runs) -> bool {
        let opens = runs.opens.map(|id| id.strip_prefix("panel:").unwrap_or(id));
        let all = cx.resources.get::<Unmade>();
        opens.zip(all).is_some_and(|(id, all)| all.0.contains(id))
    }
}

/// A name in both languages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub en: &'static str,
    pub zh: &'static str,
}

impl Names {
    /// In the language of the interface.
    pub fn get(self) -> &'static str {
        match lang() {
            Lang::Zh if !self.zh.is_empty() => self.zh,
            _ => self.en,
        }
    }

    pub fn is_empty(self) -> bool {
        self.en.is_empty()
    }
}

/// Where a window is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In the dock.
    Panel,
    /// Over everything, with OK and Cancel.
    Dialog,
    /// In one line: the options of a tool, of what is selected.
    Bar,
    /// The menu bar, with the shortcuts ([`Menus`]).
    Menus,
}

#[derive(Debug)]
pub struct Window {
    pub id: &'static str,
    pub place: Place,
    pub title: Names,
    /// The command that OK runs, with the controls as its parameters.
    pub runs: Option<&'static str>,
    /// It has a Preview checkbox.
    pub preview: bool,
    /// The width of its contents; 0: as the controls need.
    pub wide: f32,
    /// How far from one tool to the next, and a single column of them is in the middle; 0: as
    /// usual, from the left.
    pub cell: f32,
    /// What the keys do in its numbers.
    pub keys: NumberKeys,
    pub parts: Vec<Part>,
}

/// A control, or a group of them.
#[derive(Debug)]
pub struct Part {
    pub kind: Kind,
    /// What a [`Side`] and a command's parameters call it.
    pub id: &'static str,
    pub name: Names,
    /// Its name is not shown: it is for screen readers and for who points at it.
    pub bare: bool,
    /// The choices are under each other, as they are too where they do not fit side by side.
    pub down: bool,
    /// A button of a dialog that is an OK of its own: the command gets its id as `true` (Copy).
    pub ends: bool,
    /// The lines of this menu are by the alphabet of the language that is shown, between its
    /// separators.
    pub sorted: bool,
    /// It can be used only then.
    pub when: Option<When>,
    /// It is there only then.
    pub shown: Option<When>,
    /// What it is before somebody changes it (a dialog's).
    pub is: Option<Value>,
    pub icon: Option<Picture>,
    /// Its width, if it is not as the others'.
    pub wide: f32,
    /// How many steps it is further to the right: it belongs to what is above it.
    pub deep: f32,
    /// What a line of the menu bar does, or a tool.
    pub runs: Runs,
    /// What is in it; the choices of one.
    pub parts: Vec<Part>,
}

/// What a line of the menu bar does, or a tool that is clicked twice: it opens one of the table's
/// windows, or runs an action. With neither a line is an action of the craft's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Runs {
    /// `panel:history`: a panel that is not in the tables.
    pub opens: Option<&'static str>,
    pub action: Option<&'static str>,
    /// Its shortcut (`Cmd` is Ctrl on Windows).
    pub key: Option<&'static str>,
    /// It is there only on this system: `mac`, `windows`.
    pub on: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    // What is in others.
    /// Side by side.
    Row,
    /// Under each other, beside the next one of these.
    Column,
    /// In a frame with a title.
    Group,
    /// Under a title that opens and closes it; open at first or not.
    Fold(bool),
    /// One of its tabs is seen.
    Tabs,
    Tab,
    /// The menu of a panel, or one in it.
    Menu,
    /// A button for the tools in it, of which one is seen.
    Slot,
    // What is only seen.
    Line,
    Space,
    /// A text.
    Note,
    // Controls.
    Number(Number),
    Check,
    /// One of several: in a menu,
    Choice,
    /// as buttons with a text,
    Radio,
    /// as buttons with an icon.
    Icons,
    /// On or off, with an icon.
    Toggle,
    Button,
    Color,
    Text,
    /// A line of a menu.
    Item,
    /// One of the tools: [`Side::is`] says whether it is the one in use, [`Side::press`] chooses
    /// it.
    Tool,
    /// Something a choice can be.
    Option,
    /// Rows with a head ([`Side::rows`]); its columns are what a choice's options are for others.
    /// So high; 0: down to the end of the panel, with room for what follows.
    List(f32),
    /// The craft draws it: a picture, say. So high; 0: as much as there is.
    Own(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Number {
    pub from: f64,
    pub to: f64,
    pub decimals: u8,
    /// How far a point of dragging goes.
    pub by: f64,
    pub unit: &'static str,
    pub slider: bool,
    /// What is typed is seen at once, before it is entered.
    pub live: bool,
    /// When it is its turn with Tab, where that is not as they are drawn.
    pub turn: u8,
}

/// A control with this id is, or is not, on or this choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub id: &'static str,
    /// Any of these, with `|` between them. Empty: on.
    pub is: &'static str,
    pub not: bool,
}

/// What a control shows and gives. A choice is the text of its option's id.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    On(bool),
    Text(String),
    /// Red, green, blue and opacity, 0 to 1.
    Color([f64; 4]),
}

impl Value {
    pub fn json(&self) -> Json {
        match self {
            // (A command that wants whole numbers takes no 3.0.)
            Value::Number(v) if v.fract() == 0.0 && v.abs() < 1e15 => json!(*v as i64),
            Value::Number(v) => json!(v),
            Value::On(v) => json!(v),
            Value::Text(v) => json!(v),
            Value::Color(v) => json!(v),
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Number(v) => Some(*v),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(v) => Some(v),
            _ => None,
        }
    }
}

/// What a control has to show.
#[derive(Clone, Debug, PartialEq)]
pub enum Is {
    /// Nobody does anything with it yet: grey, and says so.
    NotDone,
    /// There is nothing to change, as when nothing is selected: grey, with the value it has.
    Idle(Option<Value>),
    /// Of what is selected not all have the same.
    Mixed,
    Now(Value),
}

/// Whether a value stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// It is being dragged or picked: only to be seen.
    Going,
    /// That is it: one step to undo.
    Done,
    /// None of the values since the last [`Step::Done`].
    Back,
}

/// How a number's unit is written, and how many of it are one of the model's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub times: f64,
    pub sign: &'static str,
}

/// What a window's controls work on.
pub trait Side {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is;

    /// Not called for [`Is::NotDone`] and [`Is::Idle`].
    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Value, step: Step);

    /// A button, a line of a menu, a tool.
    fn press(&mut self, _: &mut PanelContext<'_>, _: &Part) {}

    /// Draws a [`Kind::Own`]. `false`: nobody does yet.
    fn own(&mut self, _: &mut Ui, _: &mut PanelContext<'_>, _: &Part) -> bool {
        false
    }

    /// How many rows a [`Kind::List`] has.
    fn rows(&self, _: &PanelContext<'_>, _: &Part) -> usize {
        0
    }

    /// One of them, from 0. Only those that are seen are asked for, every frame.
    fn row(&self, _: &PanelContext<'_>, _: &Part, _: usize) -> Row {
        Row::default()
    }

    /// The user did something with a list.
    fn listed(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Listed) {}

    /// The choices of one that the table does not know (styles, printers): value and name.
    fn choices(&self, _: &PanelContext<'_>, _: &Part) -> Option<Vec<(String, String)>> {
        None
    }

    /// Whether anybody does something with this choice of `part`: it is grey where not.
    fn has_choice(&self, _: &Part, _: &str) -> bool {
        true
    }

    /// A length is shown in what the document has, for example.
    fn unit(&self, _: &PanelContext<'_>, name: &str) -> Unit {
        Unit::of(name)
    }
}

impl Unit {
    /// As the table names them, one to one.
    pub fn of(name: &str) -> Self {
        let sign = match name {
            "length" | "pt" => " pt",
            "px" => " px",
            "percent" => "%",
            "angle" => "°",
            "seconds" => " s",
            "ppi" => " ppi",
            _ => "",
        };
        Unit { times: 1.0, sign }
    }
}

/// All windows of a craft.
#[derive(Debug, Default)]
pub struct Tables {
    windows: Vec<Window>,
}

impl Tables {
    /// Out of the texts of files, each with its name for what is wrong in it.
    pub fn read(files: &[(&str, &'static str)]) -> Result<Self, String> {
        let mut drawn = read::Drawings::new();
        for (name, text) in files {
            read::drawings(text, &mut drawn).map_err(|e| format!("{name}:{e}"))?;
        }
        let mut windows: Vec<Window> = Vec::new();
        for (name, text) in files {
            for window in read::windows(text, &drawn).map_err(|e| format!("{name}:{e}"))? {
                if windows.iter().any(|w| w.id == window.id) {
                    return Err(format!("{name}: there are two windows `{}`", window.id));
                }
                windows.push(window);
            }
        }
        for (name, text) in files {
            if let Some(keys) = read::keys(text).map_err(|e| format!("{name}:{e}"))? {
                windows.iter_mut().for_each(|w| w.keys = keys);
            }
        }
        Ok(Tables { windows })
    }

    pub fn get(&self, id: &str) -> Option<&Window> {
        self.windows.iter().find(|w| w.id == id)
    }

    /// In the order of the files.
    pub fn all(&self) -> &[Window] {
        &self.windows
    }
}

impl Window {
    /// All parts of it, those in others after these.
    pub fn each<'a>(&'a self, see: &mut dyn FnMut(&'a Part)) {
        fn go<'a>(parts: &'a [Part], see: &mut dyn FnMut(&'a Part)) {
            for part in parts {
                see(part);
                go(&part.parts, see);
            }
        }
        go(&self.parts, see);
    }

    /// The control with this id; not the line of the menu that does the same.
    pub fn part(&self, id: &str) -> Option<&Part> {
        let mut found = None;
        self.each(&mut |p| {
            let other = matches!(p.kind, Kind::Option | Kind::Item | Kind::Menu);
            if p.id == id && !other && found.is_none() {
                found = Some(p);
            }
        });
        found
    }
}

/// The windows a build script has packed as `windows.bin`: a function that gives them, read once.
#[macro_export]
macro_rules! tables {
    ($name:ident) => {
        pub fn $name() -> &'static $crate::table::Tables {
            static PACK: $crate::table::Pack =
                $crate::table::Pack::new(include_bytes!(concat!(env!("OUT_DIR"), "/windows.bin")));
            static TABLES: std::sync::OnceLock<$crate::table::Tables> = std::sync::OnceLock::new();
            TABLES.get_or_init(|| $crate::table::unpack(&PACK))
        }
    };
}

pub use bae_gpu::wgsl_pack::Pack;

/// For [`tables!`](crate::tables). A test of the crate that has them reads them all, so here
/// nothing is wrong with them any more.
pub fn unpack(pack: &'static Pack) -> Tables {
    // While they are written a debug build takes them from a folder: no need to build it again.
    #[cfg(debug_assertions)]
    if let Some(folder) = std::env::var_os("BAE_WINDOWS") {
        return from_folder(folder.as_ref()).unwrap_or_else(|e| panic!("{e}"));
    }
    let files: Vec<_> = pack
        .files()
        .map(|(name, text)| (name, std::str::from_utf8(text).expect("a text")))
        .collect();
    Tables::read(&files).unwrap_or_else(|e| panic!("windows: {e}"))
}

#[cfg(debug_assertions)]
fn from_folder(folder: &std::path::Path) -> Result<Tables, String> {
    let entries = std::fs::read_dir(folder).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".txt") {
            let text = std::fs::read_to_string(entry.path()).map_err(|e| e.to_string())?;
            files.push((name, &*Box::leak(text.into_boxed_str())));
        }
    }
    files.sort_unstable();
    let files: Vec<_> = files.iter().map(|(name, text)| (&**name, *text)).collect();
    Tables::read(&files)
}
