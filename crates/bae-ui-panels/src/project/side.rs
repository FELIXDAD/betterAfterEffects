//! What the Project panel asks of the craft it is in, and of those whose items it lists.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use bae_app::Registry;
use bae_model::{FrameRate, PrimPath, PrimType, Stage, Time};
use bae_ui::icons::Icon;
use bae_ui::{Invocation, PanelContext};
use egui::{Color32, Rect, Ui};
use serde_json::{Map, Value, json};

use super::ProjectPanel;
use crate::columns::Column;
use crate::footage_status::Unavailable;

/// Shows something in the workspace it belongs to (`path`).
const SHOW: &str = "view.show";

/// What a craft adds to a project as items: compositions, drawings, sequences. Registered in
/// `Registry<dyn ItemKind>` under the prim type it is of (`"Comp"`, `"Drawing"`, `"Sequence"`).
/// Folders and footage are everybody's: the panel knows them itself.
pub trait ItemKind: Send + Sync {
    /// The Type column's text (English, for [`bae_ui::tr`]).
    fn type_name(&self) -> &'static str;

    fn icon(&self) -> Icon;

    /// For the columns; asked for each row that is on the screen, every frame.
    fn facts(&self, stage: &Stage, item: &PrimPath) -> Facts;

    /// The top-level folder of the project its new items go into (`"comps"`). The user does not
    /// see it: what is in it is shown at the top.
    fn home(&self) -> Option<&'static str> {
        None
    }

    /// A double-click where the panel's own side does not know what to do with it: in the
    /// workspace of the craft it is from.
    fn open(&self, cx: &mut PanelContext<'_>, item: &PrimPath) {
        cx.invoke_with(SHOW, json!({ "path": item }));
    }
}

/// What the columns say of an item; what it does not have is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    /// In pixels.
    pub size: Option<[f64; 2]>,
    pub rate: Option<FrameRate>,
    /// The timecode of its first frame.
    pub start: Option<Time>,
    pub duration: Option<Time>,
    /// The part that is used, where the item has one of its own; else all of it.
    pub used: Option<(Time, Time)>,
}

/// What an item is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    /// Files, placeholders, and what is made without one.
    Footage,
    Solid,
    /// A part of other footage.
    Subclip,
    /// Of an [`ItemKind`], by its prim type.
    Of(PrimType),
}

/// One item, as the panel shows it.
#[derive(Clone, Copy, Debug)]
pub struct Item<'a> {
    pub path: &'a PrimPath,
    pub kind: &'a Kind,
    /// Its file is not there, or cannot be read.
    pub unavailable: Option<&'a Unavailable>,
}

impl Item<'_> {
    pub fn is_missing(&self) -> bool {
        self.unavailable == Some(&Unavailable::Missing)
    }
}

/// How the items are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    #[default]
    List,
    Icons,
}

/// What a double-click on a folder does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenFolder {
    /// It opens or closes in its place.
    Twirls,
    /// Only what is in it is shown, with a way back.
    Enters,
}

/// Asked for by other panels, for the next frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    /// Its name is to be changed.
    pub rename: Option<PrimPath>,
    /// Search for this.
    pub search: Option<String>,
    /// Select it and bring it into view, the folders above it open.
    pub reveal: Option<PrimPath>,
}

/// What was chosen in a menu or clicked at the bottom, for the panel to do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Footer {
    pub new_folder: bool,
    /// Delete what is selected.
    pub delete: bool,
    pub view: Option<View>,
    /// Items dropped here make something new ([`ProjectSide::new_from`]).
    pub new_from: Option<Rect>,
}

/// Where a menu opens.
#[derive(Clone, Copy, Debug)]
pub enum On<'a> {
    Item(Item<'a>),
    /// Beside the items.
    Blank,
}

/// What of a menu is the panel's to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// The name of the item is changed in its row.
    Rename,
}

/// How the list looks. The default is After Effects' way.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// How high a row is, with the line under it (AE 26: 18 points, and 1).
    pub row: f32,
    /// The label's color is before the icon, not in a column of its own.
    pub labels_by_name: bool,
    /// Room right of the search field, for [`ProjectSide::beside`].
    pub beside: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            row: 19.0,
            labels_by_name: false,
            beside: 0.0,
        }
    }
}

/// What a craft answers its Project panel. All of it on the UI thread, much of it every frame.
pub trait ProjectSide: Send + Sync {
    // ---- what is selected: the craft's, whose commands go by it --------------------------

    fn selected(&self, cx: &PanelContext<'_>) -> Vec<PrimPath>;
    fn select(&self, cx: &PanelContext<'_>, items: Vec<PrimPath>);

    /// Before a frame of the panel.
    fn begin(&self, cx: &PanelContext<'_>) {
        let _ = cx;
    }

    /// What other panels asked for since the last frame.
    fn asked(&self, cx: &PanelContext<'_>) -> Asked {
        let _ = cx;
        Asked::default()
    }

    // ---- how it looks --------------------------------------------------------------------

    fn look(&self) -> Look {
        Look::default()
    }

    /// What the panel's tab says: “Project: Rough cut”. `None`: its title.
    fn title(&self, cx: &PanelContext<'_>) -> Option<String> {
        let _ = cx;
        None
    }

    /// The color of label number `label` (0: none).
    fn label_color(&self, label: usize) -> Color32 {
        bae_ui::theme::label_color(label)
    }

    /// All there are, in their order; the first is the name.
    fn columns(&self) -> &'static [Column];

    /// A click on a column's title sorts by it.
    fn sorts(&self) -> bool {
        false
    }

    /// More than a list ([`Footer::view`] changes it).
    fn views(&self) -> &'static [View] {
        &[View::List]
    }

    /// Above the search field: the picture of what is selected, say.
    fn head(
        &self,
        ui: &mut Ui,
        cx: &PanelContext<'_>,
        own: &Map<String, Value>,
        of: Option<Item<'_>>,
    ) {
        let _ = (ui, cx, own, of);
    }

    /// Right of the search field, where [`Look::beside`] leaves room. `shown`: how many items
    /// the list has.
    fn beside(&self, ui: &mut Ui, cx: &PanelContext<'_>, shown: usize) {
        let _ = (ui, cx, shown);
    }

    /// The buttons at the bottom, in `at`. Does itself what is the craft's.
    fn footer(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, at: Rect) -> Footer;

    /// The items of the panel's own menu after Columns. `own`: settings of the craft's, kept with
    /// the layout.
    fn panel_menu(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, own: &mut Map<String, Value>) {
        let _ = (ui, cx, own);
    }

    /// The picture of `item` in the view of icons. `false`: its icon is drawn.
    fn thumbnail(&self, ui: &mut Ui, cx: &PanelContext<'_>, item: Item<'_>, at: Rect) -> bool {
        let _ = (ui, cx, item, at);
        false
    }

    // ---- what happens --------------------------------------------------------------------

    /// A menu of the right mouse button is open there: its items.
    fn menu(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, on: On<'_>) -> Option<Chosen>;

    /// A double-click on anything but a folder. `false`: it opens as its [`ItemKind`] says.
    fn open(&self, cx: &mut PanelContext<'_>, item: Item<'_>) -> bool;

    fn open_folder(&self) -> OpenFolder {
        OpenFolder::Enters
    }

    /// Enter opens what is selected; else its name is changed (AE).
    fn enter_opens(&self) -> bool {
        false
    }

    /// A double-click beside the items.
    fn open_blank(&self, cx: &mut PanelContext<'_>) {
        let _ = cx;
    }

    fn new_folder(&self, cx: &mut PanelContext<'_>, into: Option<&PrimPath>) {
        let mut params = json!({ "name": bae_ui::tr("Untitled") });
        if let Some(folder) = into {
            params["parent"] = json!(folder);
        }
        cx.invoke_with("folder.create", params);
    }

    /// `ask`: first where that is usual.
    fn delete(&self, cx: &mut PanelContext<'_>, items: Vec<PrimPath>, ask: bool) {
        let _ = ask;
        if !items.is_empty() {
            cx.invoke_with("item.delete", json!({ "paths": items }));
            let mut left = self.selected(cx);
            left.retain(|p| !items.contains(p));
            self.select(cx, left);
        }
    }

    /// `items` are over [`Footer::new_from`], or let go there (`now`). Whether something can be
    /// made from them.
    fn new_from(&self, cx: &mut PanelContext<'_>, items: &[PrimPath], now: bool) -> bool {
        let _ = (cx, items, now);
        false
    }

    /// Files of the system let go over the panel, over the folder `into`.
    fn files_dropped(
        &self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        files: Vec<PathBuf>,
        into: Option<PrimPath>,
    );

    /// A search that is not for a name: what it finds.
    fn find(&self, cx: &PanelContext<'_>, needle: &str) -> Option<HashSet<PrimPath>> {
        let _ = (cx, needle);
        None
    }

    /// A shortcut or a menu item while the panel has the keys; `panel` has what they do to it
    /// ([`ProjectPanel::step`], [`ProjectPanel::twirl`], [`ProjectPanel::rename_selected`] …).
    fn action(
        &self,
        panel: &mut ProjectPanel,
        action: &Invocation,
        cx: &mut PanelContext<'_>,
    ) -> bool;
}

/// The kinds of items there are, looked up once a frame.
pub(super) struct Kinds(Vec<(PrimType, Arc<dyn ItemKind>)>);

impl Kinds {
    pub fn of(all: &Registry<dyn ItemKind>) -> Self {
        let all = all.snapshot();
        let one = |e: &bae_app::Entry<dyn ItemKind>| (PrimType::parse(e.id()), e.item().clone());
        Kinds(all.iter().map(one).collect())
    }

    pub fn get(&self, of: &PrimType) -> Option<&Arc<dyn ItemKind>> {
        self.0.iter().find(|(t, _)| t == of).map(|(_, kind)| kind)
    }

    /// Whether `t` is of one of them: nothing in it is an item.
    pub fn has(&self, t: &PrimType) -> bool {
        self.get(t).is_some()
    }

    /// The top-level folders their items are in.
    pub fn homes(&self) -> impl Iterator<Item = &'static str> {
        self.0.iter().filter_map(|(_, kind)| kind.home())
    }
}

/// What `path` is, when it is an item.
pub fn kind_of(
    stage: &Stage,
    path: &PrimPath,
    is_kind: &dyn Fn(&PrimType) -> bool,
) -> Option<Kind> {
    let v = stage.prim(path)?;
    let t = v.prim_type()?;
    if *t == PrimType::FOLDER {
        Some(Kind::Folder)
    } else if *t == PrimType::ASSET {
        let kind = v.static_value("kind");
        Some(match &kind {
            Some(bae_model::Value::Enum(k)) if k == "solid" => Kind::Solid,
            Some(bae_model::Value::Enum(k)) if k == "subclip" => Kind::Subclip,
            _ => Kind::Footage,
        })
    } else {
        is_kind(t).then(|| Kind::Of(t.clone()))
    }
}
