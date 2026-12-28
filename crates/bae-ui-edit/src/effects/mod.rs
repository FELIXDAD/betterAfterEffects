//! The Effects panel: what can be put on clips and between them. The tree, its search and its
//! drags are everybody's ([`bae_ui_panels::catalog`]); here is what an editor's has in it, what a
//! double-click does and the default transition.

mod presets;

use std::sync::Arc;

use bae_app::Registry;
use bae_edit::{Edge, WhenShort};
use bae_effects::EffectInfo;
use bae_effects::premiere::{ClipEffect, SOUNDS, category_zh, is_sound, sound};
use bae_effects::transitions::TransitionInfo;
use bae_model::{EffectDef, EffectParamDef, ParamKind, PrimPath, Time};
use bae_ui::i18n::{Lang, lang};
use bae_ui::icons::{self, Icon};
use bae_ui::{Invocation, Panel, PanelContext, tr};
use bae_ui_panels::catalog::{Catalog, CatalogSide, Entry, Folder, Keys, Look, On, Rows, Tree};
use bae_ui_panels::effects::{What, listed_category};
use egui::{Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

pub(crate) use presets::{SAVE as SAVE_PRESET, name_now, put as put_preset, save as save_preset};

use crate::actions;
use crate::session::{EditSession, SharedEdit};

/// Every name there is, for what is still to be made.
const NAMES: &str = include_str!("names.txt");
/// The sounds' transitions: the mixer has them.
const FADES: [&str; 3] = ["Constant Power", "Constant Gain", "Exponential Fade"];

/// What there is to put on clips, as the app registered it.
#[derive(Clone)]
pub(crate) struct Lists {
    pub effects: Arc<Registry<ClipEffect>>,
    pub transitions: Arc<Registry<TransitionInfo>>,
    /// All the program has, plug-ins too, and what they are called.
    pub defs: Arc<Registry<EffectDef>>,
    pub infos: Arc<Registry<EffectInfo>>,
}

/// What After Effects has for a layer alone: with work of their own in its windows.
const NOT_ON_CLIPS: [&str; 5] = [
    "ADBE 3D Tracker",
    "ADBE FreePin3",
    "ADBE Paint",
    "ADBE Samurai",
    "ADBE Samurai2",
];

/// Whether an effect that is not in Premiere's panel is any use on a clip. One of ours that asks
/// for another layer first is none: there are no layers here.
fn is_for_clips(def: &EffectDef) -> bool {
    let asks = |p: &EffectParamDef| matches!(p.kind, ParamKind::Layer);
    let ours = bae_effects::get(&def.match_name).is_some();
    !matches!(
        def.category.as_str(),
        "Audio" | "Obsolete" | "Expression Controls"
    ) && !NOT_ON_CLIPS.contains(&def.match_name.as_str())
        && !(ours && def.params.iter().take(2).any(asks))
}

/// One line of [`NAMES`].
struct Named {
    kind: &'static str,
    category: [&'static str; 2],
    name: [&'static str; 2],
}

fn named() -> impl Iterator<Item = Named> {
    let lines = NAMES.lines().filter(|l| !l.starts_with('#'));
    lines.filter_map(|line| {
        let mut parts = line.split('|');
        let mut next = || parts.next();
        Some(Named {
            kind: next()?,
            category: [next()?, next()?],
            name: [next()?, next()?],
        })
    })
}

/// An entry of the tree before it is in it.
struct Listed {
    category: [String; 2],
    name: [String; 2],
    /// `None`: not made yet.
    what: Option<What>,
}

impl Listed {
    fn entry(self, folder: &str, zh: bool, marked: bool) -> Entry {
        let find = [&self.name[0], &self.name[1], folder].map(|s| s.to_lowercase());
        let [en, other] = self.name;
        let name = if zh && !other.is_empty() { other } else { en };
        let made = self.what.is_some();
        // (What cannot be used has no name of its own to be dragged by.)
        let what = self.what.unwrap_or_else(|| What::Effect(name.clone()));
        Entry {
            icon: Some(Icon::Fx),
            marked,
            badges: if made {
                vec![Icon::GpuAccelerated]
            } else {
                Vec::new()
            },
            why_not: (!made).then_some("Not made yet"),
            ..Entry::new(what, name, find.join("\n"))
        }
    }
}

pub(crate) struct EffectsPanel {
    catalog: Catalog,
    side: Side,
}

struct Side {
    session: SharedEdit,
    lists: Lists,
    tree: Option<(Made, Arc<Tree>)>,
    /// Only what runs on the graphics card.
    fast: bool,
}

/// What a tree was made of.
#[derive(Clone, PartialEq)]
struct Made {
    zh: bool,
    fast: bool,
    marked: [String; 2],
    presets: Vec<presets::Known>,
    /// Plug-ins are found while the program runs already.
    all: u64,
}

impl EffectsPanel {
    pub fn new(session: SharedEdit, lists: Lists) -> Self {
        EffectsPanel {
            catalog: Catalog::default(),
            side: Side {
                session,
                lists,
                tree: None,
                fast: false,
            },
        }
    }
}

impl Panel for EffectsPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.catalog.ui(&mut self.side, ui, cx);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.catalog.menu(&mut self.side, ui, cx);
    }

    fn on_action(&mut self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        self.catalog.on_action(&mut self.side, action, cx)
    }
}

impl Side {
    /// Everything of one kind: first what there is, then what is only named.
    fn all(&self, kind: &str) -> Vec<Listed> {
        let pair = |a: &str, b: &str| [a.to_owned(), b.to_owned()];
        let mut out = Vec::new();
        match kind {
            "V" => {
                for e in self.lists.effects.snapshot().iter() {
                    let info = &e.item().info;
                    out.push(Listed {
                        category: pair(&info.category, category_zh(&info.category)),
                        name: pair(&info.name, &info.name_zh),
                        what: Some(What::Effect(info.match_name.clone())),
                    });
                }
            }
            "T" => {
                for t in self.lists.transitions.snapshot().iter() {
                    let info = &t.item().info;
                    out.push(Listed {
                        category: pair(&info.category, category_zh(&info.category)),
                        name: pair(&info.name, &info.name_zh),
                        what: Some(What::Transition(info.match_name.clone())),
                    });
                }
            }
            "M" => {
                let own = self.lists.effects.snapshot();
                let between = self.lists.transitions.snapshot();
                let listed = |name: &str| {
                    own.iter().any(|e| e.item().info.match_name == name)
                        || between.iter().any(|t| t.item().info.match_name == name)
                };
                let infos = self.lists.infos.snapshot();
                for def in self.lists.defs.snapshot().iter() {
                    let def = def.item();
                    let name = def.match_name.as_str();
                    if listed(name) || !is_for_clips(def) || self.fast && !def.gpu {
                        continue;
                    }
                    let info = infos.iter().find(|i| i.item().match_name == name);
                    let zh = info.map_or("", |i| i.item().name_zh.as_str());
                    let category = listed_category(&def.category);
                    out.push(Listed {
                        category: pair(category, bae_effects::category_zh(category)),
                        name: pair(&def.name, zh),
                        what: Some(What::Effect(name.to_owned())),
                    });
                }
            }
            "A" => out.extend(SOUNDS.iter().map(|s| Listed {
                category: pair(s.category, category_zh(s.category)),
                name: pair(s.name, s.name_zh),
                what: Some(What::Effect(s.id.to_owned())),
            })),
            _ => {}
        }
        let known = |n: &Named, all: &[Listed]| all.iter().any(|l| l.name[0] == n.name[0]);
        let made = out.len();
        for n in named().filter(|n| n.kind == kind) {
            if known(&n, &out[..made]) {
                continue;
            }
            let fade = kind == "B" && FADES.contains(&n.name[0]);
            out.push(Listed {
                category: pair(n.category[0], n.category[1]),
                name: pair(n.name[0], n.name[1]),
                what: fade.then(|| What::Transition(n.name[0].to_owned())),
            });
        }
        // The same category may have been said in other words of Chinese.
        let words: Vec<[String; 2]> = out.iter().map(|l| l.category.clone()).collect();
        for l in &mut out[..made] {
            if l.category[1].is_empty() || l.category[1] == "其他" {
                let same = words.iter().rev().find(|w| w[0] == l.category[0]);
                l.category[1] = same.map(|w| w[1].clone()).unwrap_or_default();
            }
        }
        out
    }

    fn make(&self, of: &Made) -> Tree {
        let mut tree = Tree::default();
        let root = |id: &str, title: &str| Folder {
            id: id.to_owned(),
            title: tr(title).to_owned(),
            ..Folder::default()
        };
        let mut old = Vec::new();
        tree.folder(root("presets", "Presets"), |tree| {
            presets::fill(tree, "presets", tr("Presets"), &of.presets);
        });
        tree.folder(root("lumetri", "Lumetri Presets"), |_| {});
        for (kind, title) in [
            ("A", "Audio Effects"),
            ("B", "Audio Transitions"),
            ("V", "Video Effects"),
            ("T", "Video Transitions"),
            ("M", "BAE Effects"),
        ] {
            let (gone, now): (Vec<_>, Vec<_>) = self
                .all(kind)
                .into_iter()
                .filter(|l| !of.fast || (l.what.is_some() && matches!(kind, "V" | "T" | "M")))
                .partition(|l| l.category[0] == "Obsolete");
            old.extend(gone);
            tree.folder(root(kind, title), |tree| of.fill(tree, kind, now));
        }
        tree.folder(root("old", "Obsolete"), |tree| {
            for l in sorted(old, of.zh) {
                tree.entry(l.entry(tr("Obsolete"), of.zh, false));
            }
        });
        tree
    }
}

/// By their names, as they are shown.
fn sorted(mut all: Vec<Listed>, zh: bool) -> Vec<Listed> {
    all.sort_by(|a, b| {
        let key = |l: &Listed| l.name[usize::from(zh && !l.name[1].is_empty())].clone();
        key(a).cmp(&key(b))
    });
    all
}

impl Made {
    /// The categories of a root, and what is in each; what has none is behind them.
    fn fill(&self, tree: &mut Tree, root: &str, all: Vec<Listed>) {
        let mut names: Vec<[String; 2]> = Vec::new();
        for l in &all {
            if !names.iter().any(|n| n[0] == l.category[0]) {
                names.push(l.category.clone());
            }
        }
        names.sort();
        let mut all = sorted(all, self.zh);
        for name in names.iter().filter(|n| !n[0].is_empty()) {
            let (own, rest): (Vec<_>, Vec<_>) =
                all.into_iter().partition(|l| l.category[0] == name[0]);
            all = rest;
            let zh = self.zh && !name[1].is_empty();
            let title = name[usize::from(zh)].clone();
            let folder = Folder {
                id: format!("{root}/{}", name[0]),
                title: title.clone(),
                ..Folder::default()
            };
            tree.folder(folder, |tree| {
                for l in own {
                    self.add(tree, l, &title);
                }
            });
        }
        for l in all {
            self.add(tree, l, "");
        }
    }

    fn add(&self, tree: &mut Tree, l: Listed, folder: &str) {
        let marked = match &l.what {
            Some(What::Transition(name)) => self.marked.contains(name),
            _ => false,
        };
        tree.entry(l.entry(folder, self.zh, marked));
    }
}

/// The parameters of `effect.apply` for `clips`. Those only Premiere has bring their definition.
fn apply(lists: &Lists, name: &str, clips: &[PrimPath]) -> Option<Value> {
    if let Some(own) = sound(name) {
        let called = match lang() {
            Lang::Zh => own.name_zh,
            Lang::En => own.name,
        };
        // (One that is a setting of another one is called what it does.)
        let called = (own.id != own.match_name).then_some(called);
        return Some(json!({
            "layers": clips, "match_name": own.match_name, "values": own.values(), "name": called,
            "definition": own.definition(),
        }));
    }
    let all = lists.effects.snapshot();
    let own = all.iter().find(|e| e.item().info.match_name == name);
    let Some(own) = own else {
        let all = lists.defs.snapshot();
        let there = all.iter().any(|d| d.item().match_name == name);
        return there.then(|| json!({ "layers": clips, "match_name": name }));
    };
    let own = own.item();
    let always = own.always.iter();
    let values: serde_json::Map<_, _> = always
        .map(|(id, v)| (bae_model::effect::param_attr(*id), json!(v)))
        .collect();
    let theirs = bae_effects::get(name).is_some();
    Some(json!({
        "layers": clips, "match_name": name, "values": values,
        "definition": (!theirs).then_some(&own.def),
    }))
}

/// Whether an effect, as the panel names it, is one of sounds.
pub(crate) fn of_sounds(name: &str) -> bool {
    sound(name).is_some() || is_sound(name)
}

/// Puts an effect on those of `clips` it is for: pictures, or sounds.
pub(crate) fn put_effect(
    lists: &Lists,
    name: &str,
    session: &EditSession,
    clips: &[PrimPath],
    cx: &mut PanelContext<'_>,
) {
    let clips = of_kind(session, clips, of_sounds(name));
    match apply(lists, name, &clips) {
        Some(_) if clips.is_empty() && of_sounds(name) => cx.notice("No sound is selected."),
        Some(_) if clips.is_empty() => cx.notice("No clip is selected."),
        Some(params) => cx.invoke_with("effect.apply", params),
        None => cx.notice("This effect is not made yet."),
    }
}

/// Puts a transition on ends of clips.
pub(crate) fn put_transition(
    name: &str,
    of: &[(PrimPath, Edge)],
    long: Time,
    (align, group): (bae_edit::Align, bae_model::UndoGroup),
    cx: &mut PanelContext<'_>,
) {
    if of.is_empty() {
        return cx.notice("No edit point is selected.");
    }
    let end = |(clip, edge): &(PrimPath, Edge)| {
        let edge = if *edge == Edge::In { "in" } else { "out" };
        json!({ "clip": clip, "edge": edge })
    };
    let ends: Vec<_> = of.iter().map(end).collect();
    let params = json!({
        "ends": ends, "match_name": name, "duration": long, "align": align,
        "when_short": WhenShort::Repeat, (bae_model::UNDO_GROUP): group,
    });
    cx.invoke_with("transition.add", params);
    // (Premiere says so in a window; whichever way that is closed the transition is there:
    // PR-TIMELINE-052 and 053.)
    let short = |(clip, edge): &(PrimPath, Edge)| {
        let t = bae_edit::Timeline::read(cx.stage, &bae_edit::query::sequence_of(cx.stage, clip)?)?;
        let wish = bae_edit::Wish {
            long,
            align,
            when_short: WhenShort::Repeat,
            own: false,
            new: true,
        };
        Some(
            bae_edit::lay(cx.stage, &t, clip, *edge, &wish)
                .ok()?
                .repeats,
        )
    };
    if of.iter().any(|end| short(end) == Some(true)) {
        cx.notice(tr(
            "There is too little of the sources beyond the cut: frames of them are shown again.",
        ));
    }
}

/// Whether a transition is one of sounds.
pub(crate) fn is_fade(name: &str) -> bool {
    FADES.contains(&name)
}

/// How near the playhead has to be to a cut, in points (PR-TIMELINE-296 to 301).
const NEAR_CUT: f64 = 15.0;

/// The ends a transition goes on: the edit points that are selected, else ends of the clips that
/// are, else on each targeted track the cut that is near the playhead. `sound`: of sounds or of
/// pictures. `one`: of clips only the ends where no other clip is (PR-TIMELINE-291 to 293;
/// measured with sounds).
pub(crate) fn meant(session: &EditSession, sound: bool, one: bool) -> Vec<(PrimPath, Edge)> {
    use bae_edit::query::TrackKind;
    let Some(t) = session.timeline() else {
        return Vec::new();
    };
    let of_kind = |track: usize| (t.tracks[track].info.kind == TrackKind::Audio) == sound;
    let is = |clip: &PrimPath| t.clip(clip).is_some_and(|(track, _)| of_kind(track));
    if let Some(points) = &session.points {
        return points.ends.iter().filter(|(c, _)| is(c)).cloned().collect();
    }
    let chosen = session.chosen();
    if !chosen.is_empty() {
        let mut out = Vec::new();
        for clip in chosen {
            let Some((track, own)) = t.clip(&clip).filter(|(track, _)| of_kind(*track)) else {
                continue;
            };
            let (start, end) = (own.place.start(), own.place.end());
            let mut others = t.tracks[track].clips().iter().map(|c| &c.place);
            let met = others.clone().any(|p| p.end() == start);
            let meets = others.any(|p| p.start() == end);
            for (edge, taken) in [(Edge::In, met), (Edge::Out, meets)] {
                if !(one && taken) {
                    out.push((clip.clone(), edge));
                }
            }
        }
        return out;
    }
    let (now, targets) = (session.playhead(), session.targets());
    let off = |at: Time| (at - now).as_seconds().abs() * session.scale();
    let mut out = Vec::new();
    for (i, track) in t.tracks.iter().enumerate() {
        if !of_kind(i) || !targets.contains(&track.info.path) {
            continue;
        }
        // (A cut is one: the clip that comes says so for both.)
        let ends = track.clips().iter().flat_map(|c| {
            [
                (c.place.start(), &c.path, Edge::In),
                (c.place.end(), &c.path, Edge::Out),
            ]
        });
        let near = ends.filter(|(at, ..)| off(*at) <= NEAR_CUT + 1e-6);
        let nearest = near.min_by(|a, b| {
            let first = |edge: &Edge| *edge == Edge::Out;
            off(a.0)
                .total_cmp(&off(b.0))
                .then(first(&a.2).cmp(&first(&b.2)))
        });
        out.extend(nearest.map(|(_, clip, edge)| (clip.clone(), edge)));
    }
    out
}

impl CatalogSide for Side {
    fn tree(&mut self, cx: &PanelContext<'_>) -> Arc<Tree> {
        let of = Made {
            zh: lang() == Lang::Zh,
            fast: self.fast,
            marked: self.session.lock().fades.clone(),
            presets: presets::known(cx),
            all: self.lists.defs.generation(),
        };
        if let Some((made, tree)) = &self.tree
            && *made == of
        {
            return tree.clone();
        }
        let tree = Arc::new(self.make(&of));
        self.tree = Some((of, tree.clone()));
        tree
    }

    fn look(&self) -> Look {
        Look {
            rows: Some(Rows {
                height: 24.0,
                gap: 0.0,
                indent: 16.0,
            }),
            lines: false,
            folder_icons: Some([Icon::Folder, Icon::Folder]),
            folders_picked: true,
            entry_menus: true,
        }
    }

    fn use_it(&mut self, cx: &mut PanelContext<'_>, entry: &Entry) {
        let session = self.session.lock();
        match &entry.what {
            What::Effect(name) => {
                put_effect(&self.lists, name, &session, &session.chosen(), cx);
            }
            What::Transition(name) => {
                let ends = meant(&session, is_fade(name), false);
                let long = session.fade_long(is_fade(name));
                drop(session);
                let how = (bae_edit::Align::Center, bae_model::UndoGroup::new());
                put_transition(name, &ends, long, how, cx);
            }
            What::Preset(source) => put_preset(&session, &source.parts(), &session.chosen(), cx),
        }
    }

    fn beside_width(&self) -> f32 {
        108.0
    }

    /// Three filters: accelerated, in 32 bits, in YUV.
    fn beside(&mut self, ui: &mut Ui, _: &mut PanelContext<'_>) {
        let at = ui.available_rect_before_wrap();
        for (i, (icon, title)) in [
            (Some(Icon::GpuAccelerated), "Accelerated Effects"),
            (None, "32-bit Color"),
            (None, "YUV Effects"),
        ]
        .into_iter()
        .enumerate()
        {
            let middle = pos2(at.left() + 19.0 + 32.0 * i as f32, at.center().y);
            let cell = Rect::from_center_size(middle, vec2(26.0, 22.0));
            match icon {
                Some(icon) => {
                    let r = ui.put(cell, |ui: &mut Ui| icons::button(ui, icon, 22.0, self.fast));
                    r.widget_info(|| {
                        let kind = egui::WidgetType::Checkbox;
                        egui::WidgetInfo::selected(kind, true, self.fast, tr(title))
                    });
                    if r.on_hover_text(tr(title)).clicked() {
                        self.fast = !self.fast;
                    }
                }
                None => {
                    let text = if i == 1 { "32" } else { "YUV" };
                    let font = bae_ui::theme::font(9.0);
                    let ink = bae_ui::theme::color::TEXT_DISABLED;
                    let align = egui::Align2::CENTER_CENTER;
                    ui.painter().text(middle, align, text, font, ink);
                    let r = ui.interact(cell, ui.id().with(title), egui::Sense::hover());
                    r.on_hover_text(format!("{}: {}", tr(title), tr("Not made yet")));
                }
            }
        }
    }

    fn below_height(&self) -> f32 {
        28.0
    }

    /// Bins of one's own, still to be made.
    fn below(&mut self, ui: &mut Ui, _: &mut PanelContext<'_>, _: Option<On<'_>>) {
        let at = ui.available_rect_before_wrap();
        for (from_right, icon, title) in [
            (47.0, Icon::Folder, "New Custom Bin"),
            (18.0, Icon::Trash, "Delete Custom Items"),
        ] {
            let middle = pos2(at.right() - from_right, at.center().y);
            let cell = Rect::from_center_size(middle, vec2(16.0, 16.0));
            let ink = bae_ui::theme::color::TEXT_DISABLED;
            icons::paint(ui.painter(), cell, icon, ink);
            let r = ui.interact(cell, ui.id().with(title), egui::Sense::hover());
            r.on_hover_text(format!("{}: {}", tr(title), tr("Not made yet")));
        }
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, picked: Option<On<'_>>) {
        let later = |ui: &mut Ui, title: &str| {
            let r = ui.add_enabled(false, egui::Button::new(tr(title)));
            r.on_disabled_hover_text(tr("Not made yet"));
        };
        later(ui, "New Custom Bin");
        later(ui, "New Presets Bin");
        later(ui, "Delete Custom Items");
        ui.separator();
        self.default_item(ui, picked);
        later(ui, "Set Default Transition Duration...");
        ui.separator();
        if ui.button(tr("Import Presets...")).clicked() {
            ui.close();
            presets::import(cx);
        }
        later(ui, "Export Presets...");
        later(ui, "Preset Properties...");
        ui.separator();
        later(ui, "Audio Plug-in Manager...");
        later(ui, "Video Effect Manager...");
    }

    fn entry_menu(&mut self, ui: &mut Ui, _: &mut PanelContext<'_>, entry: &Entry) {
        self.default_item(ui, Some(On::Entry(entry)));
    }

    fn action(
        &mut self,
        action: &Invocation,
        cx: &mut PanelContext<'_>,
        keys: &mut Keys,
        _: Option<On<'_>>,
    ) -> bool {
        // Up and down go through the list, not to another cut.
        let word = |key: &str| action.params.get(key).and_then(Value::as_str);
        match (action.id.as_str(), word("to")) {
            (actions::GO, Some("next")) => keys.step += 1,
            (actions::GO, Some("previous")) => keys.step -= 1,
            _ => return actions::run(&self.session, action, cx),
        }
        true
    }
}

impl Side {
    fn default_item(&self, ui: &mut Ui, picked: Option<On<'_>>) {
        let name = match picked {
            Some(On::Entry(Entry {
                what: What::Transition(name),
                why_not: None,
                ..
            })) => Some(name),
            _ => None,
        };
        let title = tr("Set Selected as Default Transition");
        let r = ui.add_enabled(name.is_some(), egui::Button::new(title));
        if r.clicked()
            && let Some(name) = name
        {
            self.session.lock().fades[usize::from(is_fade(name))] = name.clone();
            ui.close();
        }
    }
}

/// Those of `clips` that are sounds, or pictures.
fn of_kind(session: &EditSession, clips: &[PrimPath], sound: bool) -> Vec<PrimPath> {
    use bae_edit::query::TrackKind;
    let Some(t) = session.timeline() else {
        return Vec::new();
    };
    let kind = match sound {
        true => TrackKind::Audio,
        false => TrackKind::Video,
    };
    let is = |c: &&PrimPath| {
        let track = t.clip(c).map(|(i, _)| t.tracks[i].info.kind);
        track == Some(kind)
    };
    clips.iter().filter(is).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything of Premiere's panel is there, once, and what is not made says so.
    #[test]
    fn all_of_them_are_listed() {
        let mut app = bae_app::AppBuilder::new();
        app.add_module(bae_effects::EffectsModule);
        let lists = Lists {
            effects: app.registry::<ClipEffect>(),
            transitions: app.registry::<TransitionInfo>(),
            defs: app.registry(),
            infos: app.registry(),
        };
        let side = Side {
            session: SharedEdit::default(),
            lists: lists.clone(),
            tree: None,
            fast: false,
        };
        let count = |kind: &str, made: bool| {
            let all = side.all(kind);
            all.iter().filter(|l| l.what.is_some() == made).count()
        };
        assert!(
            count("V", true) > 50 && count("T", true) > 40,
            "{} {}",
            count("V", true),
            count("T", true)
        );
        assert_eq!((count("B", true), count("B", false)), (3, 0));
        // The rest of what there is: none twice, and nothing that needs layers.
        let more = side.all("M");
        assert!(more.len() > 60, "{}", more.len());
        let has = |name: &str| {
            let is = |l: &&Listed| matches!(&l.what, Some(What::Effect(n)) if n == name);
            more.iter().filter(is).count()
        };
        assert_eq!((has("Keylight 906"), has("ADBE Glo2")), (1, 1));
        let not = [
            "ADBE Displacement Map",
            "ADBE Gaussian Blur 2",
            "ADBE 3D Tracker",
        ];
        assert_eq!(not.map(has), [0; 3]);
        assert_eq!(count("A", true), SOUNDS.len());
        for kind in ["V", "T", "A", "B"] {
            for l in side.all(kind) {
                assert!(!l.name[0].is_empty() && !l.name[1].is_empty());
                assert!(
                    l.category[0].is_empty() == l.category[1].is_empty(),
                    "{:?}",
                    l.category
                );
            }
        }
        // One of Premiere's own brings what it is made of; AE's do not need to.
        let clip = [PrimPath::new("/cut/v1/c").unwrap()];
        let own = bae_effects::premiere::own()[0].info.match_name.clone();
        assert!(apply(&lists, &own, &clip).unwrap()["definition"].is_object());
        let shared = apply(&lists, "ADBE Brightness & Contrast 2", &clip).unwrap();
        assert!(shared["definition"].is_null());
        assert_eq!(
            shared["values"]["param:0003"],
            json!(bae_model::Value::Bool(true))
        );
        assert!(apply(&lists, "no such", &clip).is_none());
        // One for sounds is another one, set so and called so.
        let swap = apply(&lists, "swap", &clip).unwrap();
        assert_eq!(swap["match_name"], "ADBE Aud Stereo Mixer");
        assert_eq!(
            swap["values"]["param:0003"],
            json!(bae_model::Value::Float(100.0))
        );
        assert!(swap["name"].is_string() && of_sounds("swap") && !of_sounds(&own));
        // The two that Premiere draws in its own way keep the `AE.` a project file has.
        for name in bae_interop_edit::AS_PREMIERE {
            let all = side.all("V").into_iter();
            let of = all.filter(|l| matches!(&l.what, Some(What::Effect(n)) if n == name));
            assert_eq!(of.count(), 1, "{name}");
            let params = apply(&lists, name, &clip).unwrap();
            assert!(params["definition"].is_object(), "{name}");
        }
    }
}
