//! Effect Controls: every effect of a layer or a clip with its header (twirl, fx switch, name,
//! Reset, Options), and its parameters drawn from the effect's definition — sliders with their
//! range and precision, angles, checkboxes, colors, popups, points, layer pickers, groups, and
//! the controls some effects draw themselves (curves, levels, Lumetri, plug-ins' own).
//!
//! What is fixed on a clip (Motion, Opacity, Volume) is shown the same way: the craft says what
//! it consists of with a definition of category [`FIXED`], whose parameters name the attributes
//! they are.
//!
//! The craft gives the panel a [`ControlsSide`]: what a value is now, what happens to an edit,
//! what is selected, what else is in a row.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bae_model::effect::{ParamKind, param_attr};
use bae_model::{EffectDef, EffectParamDef, PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_render::probe::Histogram;
use bae_ui::{PanelContext, theme, tr, widgets};
use egui::{Color32, Modifiers, Rect, Response, Ui, pos2};
use serde_json::json;

use crate::effects::{EffectDrag, EffectRegistries, clip_only, instance_name, shown_name};
use crate::values::Edit;

mod colorama;
mod curves;
mod eq_response;
mod greyed;
mod header;
mod hue_range;
mod levels;
mod lumetri;
mod lumetri_curve;
pub mod plugin_ui;
mod rows;
#[cfg(test)]
mod tests;
mod value;
mod warp_grid;

pub use header::show;
pub use rows::{
    GREYED_TEXT, GUTTER, GroupEdit, ROW_H, STEP, Stored, ae_row, group_edit, row_param,
    short_of_memory, stored_edit, stored_shown, value_x,
};

/// The category of a definition that describes what is fixed on a clip. Each parameter's
/// `match_name` is the attribute it is, `transform:position`. No two parameters of what is fixed
/// on one clip have the same number.
pub const FIXED: &str = "* Fixed";

/// Whether `def` describes something fixed: it is not removed, moved, renamed or dragged.
pub fn is_fixed(def: &EffectDef) -> bool {
    def.category == FIXED
}

/// The attribute parameter `id` of `def` is.
pub fn attr_of(def: &EffectDef, id: u32) -> String {
    if is_fixed(def)
        && let Some(attr) = def.param(id).and_then(|p| p.match_name.clone())
    {
        return attr;
    }
    param_attr(id)
}

/// One property a row shows.
#[derive(Clone, Copy, Debug)]
pub struct At<'a> {
    pub prim: &'a PrimPath,
    pub attr: &'a str,
    pub now: Time,
}

/// The controls of one thing: an effect, or what is fixed on a clip.
#[derive(Clone, Debug)]
pub struct Controls {
    pub prim: PrimPath,
    pub match_name: String,
    /// `None`: its plug-in is not here.
    pub def: Option<Arc<EffectDef>>,
    pub enabled: bool,
    /// What it has inside it, under its parameters: the masks of an effect.
    pub inside: Vec<Controls>,
}

impl Controls {
    /// The effect at `prim`.
    pub fn effect(stage: &Stage, prim: PrimPath, registries: Option<&EffectRegistries>) -> Self {
        let view = stage.prim(&prim);
        let value = |attr| view.as_ref().and_then(|v| query::static_value(v, attr));
        let match_name = value("match_name")
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        Controls {
            def: registries.and_then(|r| r.def(&match_name)),
            enabled: value("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
            match_name,
            inside: Vec::new(),
            prim,
        }
    }

    /// Names it among all in a panel: what is fixed on a clip is one prim.
    fn key(&self) -> String {
        match self.is_fixed() {
            true => format!("{}#{}", self.prim, self.match_name),
            false => self.prim.to_string(),
        }
    }

    fn is_fixed(&self) -> bool {
        self.def.as_deref().is_some_and(is_fixed)
    }

    fn name(&self, stage: &Stage) -> String {
        match self.def.as_deref().filter(|def| is_fixed(def)) {
            Some(def) => tr(&def.name).to_owned(),
            None => instance_name(stage, &self.prim),
        }
    }

    /// [`Controls::name`], and that its plug-in is missing.
    fn shown_name(&self, stage: &Stage) -> String {
        match self.is_fixed() {
            true => self.name(stage),
            false => shown_name(stage, &self.prim),
        }
    }
}

/// A part of the panel: Premiere's Video and Audio. After Effects has one, without a title.
/// One with a title opens and closes.
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub title: Option<String>,
    pub all: Vec<Controls>,
}

impl Part {
    /// (No path starts like this.)
    fn key(&self) -> Option<String> {
        Some(format!("part#{}", self.title.as_deref()?))
    }
}

/// What the panel shows.
#[derive(Clone, Debug)]
pub struct Shown {
    /// What the effects are on.
    pub owner: PrimPath,
    /// The playhead, in the time of what is open.
    pub now: Time,
    pub parts: Vec<Part>,
}

/// What a click on a header or a row does, besides changing a value.
#[derive(Clone, Copy, Debug)]
pub enum Do<'a> {
    /// The fx switch.
    Enable {
        of: &'a Controls,
        on: bool,
    },
    Rename {
        of: &'a Controls,
        name: &'a str,
    },
    /// The stopwatch.
    Animate {
        at: At<'a>,
        on: bool,
    },
    /// Makes a keyframe with this value now, or takes the one that is there away.
    Key {
        at: At<'a>,
        to: Option<&'a Value>,
    },
    /// To the keyframe after or before now.
    ToKey {
        at: At<'a>,
        forward: bool,
    },
    ResetValue {
        at: At<'a>,
        to: &'a Value,
    },
    Reset {
        of: &'a Controls,
        now: Time,
    },
    Duplicate {
        of: &'a Controls,
    },
    Remove {
        of: &'a Controls,
    },
    /// Moves effects of `on` before `before`, else after the last one.
    Move {
        on: &'a PrimPath,
        moved: &'a [PrimPath],
        before: Option<&'a PrimPath>,
    },
}

/// How the panel is laid out. The default is After Effects' way.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// How high a row is, a header with the line under it.
    pub row: f32,
    /// The dark line under each row, that much higher. 0: rows touch.
    pub line: f32,
    /// Where the values start in a panel this wide.
    pub value_x: fn(f32) -> f32,
    /// How much of the panel's right is the craft's: the little timeline. 0: nothing.
    /// [`ControlsSide::row`] and [`ControlsSide::header`] draw there.
    pub beside: f32,
    /// Each animated row has arrows to the keyframes before and after and a button for one now.
    pub key_buttons: bool,
    /// Each row can be reset; Reset in a header is the same button, not a word.
    pub reset_buttons: bool,
    /// Sliders and dials are closed until they are opened, whatever the effect says.
    pub starts_closed: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            row: ROW_H,
            line: 1.0,
            value_x: |width| (width / 2.0 + 15.0).round(),
            beside: 0.0,
            key_buttons: false,
            reset_buttons: false,
            starts_closed: false,
        }
    }
}

/// What the panel asks its craft.
pub trait ControlsSide {
    fn look(&self) -> Look {
        Look::default()
    }

    /// `attr` of `prim` at `now`, its keyframes and expression counted, as it is in the project.
    fn value(&mut self, stage: &Stage, prim: &PrimPath, attr: &str, now: Time) -> Option<Value>;

    /// What it is dragged to and is not in the project yet.
    fn preview(&self, prim: &PrimPath, attr: &str) -> Option<Value>;

    /// `now` in the time the keyframes of `prim` are in.
    fn key_time(&self, stage: &Stage, prim: &PrimPath, now: Time) -> Time {
        query::to_key_time(stage, prim, now)
    }

    /// The user changes a value, or is about to.
    fn edit(
        &mut self,
        cx: &mut PanelContext<'_>,
        prim: &PrimPath,
        attr: &str,
        now: Time,
        edit: Edit,
    );

    /// What is dragged is written another way: forget the preview.
    fn let_go(&mut self);

    fn act(&mut self, cx: &mut PanelContext<'_>, act: Do<'_>) {
        let key = self.key(cx, &act);
        do_it(cx, key, act);
    }

    /// The key time of what `act` is about.
    fn key(&self, cx: &PanelContext<'_>, act: &Do<'_>) -> Time {
        match act {
            Do::Animate { at, .. }
            | Do::Key { at, .. }
            | Do::ToKey { at, .. }
            | Do::ResetValue { at, .. } => self.key_time(cx.stage, at.prim, at.now),
            Do::Reset { of, now } => self.key_time(cx.stage, &of.prim, *now),
            _ => Time::ZERO,
        }
    }

    fn is_selected(&self, of: &Controls) -> bool;

    /// The name of `of` was clicked.
    fn click(&mut self, cx: &mut PanelContext<'_>, of: &Controls, modifiers: Modifiers);

    /// An empty place was clicked.
    fn click_empty(&mut self) {}

    /// Whether what is selected can be saved as an animation preset, and with which command.
    /// `None`: the craft does not save any.
    fn saves_preset(&self, stage: &Stage) -> Option<(&'static str, bool)> {
        let _ = stage;
        None
    }

    /// Gives `effect` what `preset`, one for effects of its kind, has.
    fn put_preset(
        &mut self,
        cx: &mut PanelContext<'_>,
        effect: &PrimPath,
        now: Time,
        preset: &crate::presets::PresetSource,
    ) {
        let time = self.key_time(cx.stage, effect, now);
        let parts = preset.parts();
        let values = parts.content.effects.iter().flat_map(|e| &e.values);
        let edits: Vec<_> = values
            .map(
                |(attr, value)| json!({"path": effect, "time": time, "attr": attr, "value": value}),
            )
            .collect();
        if !edits.is_empty() {
            cx.invoke_with("attr.set_many", json!({"edits": edits}));
        }
    }

    /// What dragging `effect` takes.
    fn dragged(&self, stage: &Stage, effect: &PrimPath) -> EffectDrag {
        EffectDrag::of(stage, &[], effect)
    }

    /// Draws the name of a row in `rect`, which `response` is of: menus, marks.
    fn name(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        at: At<'_>,
        rect: Rect,
        text: (&str, Color32),
        response: &Response,
    ) {
        let _ = (cx, at, response);
        let place = pos2(rect.left(), rect.center().y);
        let (text, ink) = text;
        widgets::clipped_text(ui.painter(), place, text, theme::body(), ink, rect.width());
    }

    /// A row whose name is beside its box: the empty column of names is `rect`.
    fn no_name(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, at: At<'_>, rect: Rect) {
        let _ = (ui, cx, at, rect);
    }

    /// The row is drawn. `beside`: the craft's part of it ([`Look::beside`]).
    fn row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        at: At<'_>,
        row: &Response,
        beside: Rect,
    ) {
        let _ = (ui, cx, at, row, beside);
    }

    /// The header of `of` is drawn, whether it is open or not. `beside`: as in
    /// [`ControlsSide::row`].
    fn header(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, of: &Controls, beside: Rect) {
        let _ = (ui, cx, of, beside);
    }

    /// Above the parameters of an open one.
    fn above(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, of: &Controls) {
        let _ = (ui, cx, of);
    }

    /// Draws the whole row of `param` another way. `false`: as usual.
    fn own_row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        row: OwnRow<'_>,
        look: &Look,
    ) -> bool {
        let _ = (ui, cx, row, look);
        false
    }

    /// Draws the value of `param` another way. `None`: as usual.
    fn own_value(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        row: OwnRow<'_>,
        value: Option<&Value>,
    ) -> Option<Edit> {
        let _ = (ui, cx, row, value);
        None
    }

    /// Whether `param` cannot be changed now, for a reason only the craft knows.
    fn is_off(&self, stage: &Stage, of: &PrimPath, def: &EffectDef, param: u32) -> bool {
        let _ = (stage, of, def, param);
        false
    }

    /// The histogram of what goes into `effect`, as it is taken again while it is asked for.
    /// `newest`: only one of the project as it is now, at this time.
    fn histogram(
        &mut self,
        ui: &Ui,
        stage: &Stage,
        effect: &PrimPath,
        newest: Option<Time>,
    ) -> Option<Arc<Histogram>> {
        let _ = (ui, stage, effect, newest);
        None
    }

    /// The next one is to be a new one.
    fn forget_histogram(&mut self) {}

    /// A plug-in wrote this for the Info panel, for where the pointer is in its control.
    fn inform(&mut self, info: bae_aex::effect::drawn::Info) {
        let _ = info;
    }

    /// Whether the next click in the picture places point `id` of `effect`. `None`: there is no
    /// such button.
    fn is_placing(&self, effect: &PrimPath, id: u32) -> Option<bool> {
        let _ = (effect, id);
        None
    }

    fn place(&mut self, effect: &PrimPath, id: u32, on: bool) {
        let _ = (effect, id, on);
    }

    /// The layers a parameter of `effect` can name, as its menu shows them.
    fn layers(&self, stage: &Stage, effect: &PrimPath) -> Vec<(PrimPath, String)> {
        let _ = (stage, effect);
        Vec::new()
    }

    /// Loads a table for Lumetri (`choice` `None`: the user looks for a file).
    fn lut(
        &mut self,
        cx: &mut PanelContext<'_>,
        effect: &PrimPath,
        slot: bae_effects::LumetriLut,
        choice: Option<i64>,
    ) {
        let _ = (cx, effect, slot, choice);
    }

    fn is_playing(&self) -> bool {
        false
    }

    /// Samples of sound a second, for what depends on it.
    fn sample_rate(&self) -> u32 {
        48_000
    }
}

/// A row the craft may draw itself.
#[derive(Clone, Copy, Debug)]
pub struct OwnRow<'a> {
    pub of: &'a Controls,
    pub def: &'a EffectDef,
    pub param: &'a EffectParamDef,
    /// How many groups it is in, and one.
    pub depth: usize,
    pub now: Time,
}

/// `act` with the commands for effects of layers. `key`: its time ([`ControlsSide::key`]).
pub fn do_it(cx: &mut PanelContext<'_>, key: Time, act: Do<'_>) {
    match act {
        Do::Enable { of, on } => cx.invoke_with(
            "effect.set_enabled",
            json!({"effects": [of.prim], "enabled": on}),
        ),
        Do::Rename { of, name } => cx.invoke_with(
            "attr.set",
            json!({"path": of.prim, "attr": "name", "value": Value::String(name.to_owned())}),
        ),
        Do::Animate { at, on } => cx.invoke_with(
            "attr.set_animated",
            json!({"path": at.prim, "attr": at.attr, "animated": on, "time": key}),
        ),
        Do::ResetValue { at, to } => cx.invoke_with(
            "attr.set_at",
            json!({"path": at.prim, "attr": at.attr, "time": key, "value": to}),
        ),
        Do::Reset { of, .. } => {
            let mut params = json!({"effects": [of.prim], "time": key});
            if let Some(def) = clip_only(&of.match_name) {
                params["definition"] = json!(def);
            }
            cx.invoke_with("effect.reset", params);
        }
        Do::Duplicate { of } => cx.invoke_with("effect.duplicate", json!({"effects": [of.prim]})),
        Do::Remove { of } => cx.invoke_with("effect.remove", json!({"effects": [of.prim]})),
        Do::Move { on, moved, before } => {
            let index = crate::effects::reorder_index(cx.stage, on, moved, before);
            cx.invoke_with("effect.reorder", json!({"effects": moved, "index": index}));
        }
        Do::Key { at, to: Some(to) } => cx.invoke_with(
            "attr.set_at",
            json!({"path": at.prim, "attr": at.attr, "time": key, "value": to}),
        ),
        Do::Key { at, to: None } => cx.invoke_with(
            "key.remove",
            json!({"path": at.prim, "attr": at.attr, "time": key}),
        ),
        // (Where the playhead is is the craft's.)
        Do::ToKey { .. } => {}
    }
}

/// What is open and closed in a panel, from one frame to the next.
#[derive(Default)]
pub struct ControlsState {
    rename: Option<(PrimPath, String)>,
    /// Collapsed effects (AE shows new effects expanded), by [`Controls::key`], and parts of
    /// the panel, by [`Part::key`].
    collapsed: HashSet<String>,
    pub show_presets: bool,
    /// Parameters whose slider / dial row is shown.
    open_params: HashSet<String>,
    /// Parameter groups twirled away from their default (open, or closed for
    /// AE's start-collapsed groups).
    toggled_groups: HashSet<String>,
    /// AE plug-ins asked which controls to show (an effect from an After
    /// Effects project, or of a BAE before it asked), at which revision:
    /// another project starts again.
    asked: HashMap<PrimPath, (u64, plugin_ui::Pass)>,
    /// The controls plug-ins draw themselves, by effect and parameter.
    own: HashMap<(PrimPath, u32), plugin_ui::Own>,
    /// [`Look::starts_closed`], also for what opens and closes rows from outside.
    starts_closed: bool,
    /// Where the rows end and [`Look::beside`] starts.
    edge: f32,
}

impl ControlsState {
    /// Twirls an effect open or closed (AE: Right / Left in Effect Controls).
    pub fn set_open(&mut self, effect: &PrimPath, open: bool) {
        if open {
            self.collapsed.remove(effect.as_str());
        } else {
            self.collapsed.insert(effect.as_str().to_owned());
        }
    }

    pub fn is_open(&self, effect: &PrimPath) -> bool {
        !self.collapsed.contains(effect.as_str())
    }

    fn set_key_open(&mut self, key: String, open: bool) {
        if open {
            self.collapsed.remove(&key);
        } else {
            self.collapsed.insert(key);
        }
    }

    /// Opens or closes `effect` with all its groups and twirled rows (AE:
    /// Cmd+` on the selected effects, Cmd-clicking the effect's twirl).
    pub fn twirl_all(&mut self, effect: &PrimPath, def: &EffectDef, open: bool) {
        self.set_open(effect, open);
        self.twirl_params(effect, def, &def.params, open);
    }

    /// Opens or closes the group at `def.params[index]` with everything in
    /// it (AE: Cmd-clicking the group's twirl).
    pub fn twirl_group(&mut self, effect: &PrimPath, def: &EffectDef, index: usize, open: bool) {
        self.twirl_params(effect, def, rows::group_tree(&def.params, index), open);
    }

    /// Whether the group `group` shows its contents (AE's START_COLLAPSED
    /// groups open only when twirled).
    pub fn group_open(&self, effect: &PrimPath, group: &EffectParamDef) -> bool {
        group.flags.collapsed == self.toggled_groups.contains(&param_key(effect, group))
    }

    /// Whether `param`'s row is twirled open (its slider, dial or area shown).
    pub fn row_open(&self, effect: &PrimPath, def: &EffectDef, param: &EffectParamDef) -> bool {
        self.row_twirl(def, param)
            .is_some_and(|default| default != self.open_params.contains(&param_key(effect, param)))
    }

    /// [`rows::row_twirl`] in this panel.
    fn row_twirl(&self, def: &EffectDef, param: &EffectParamDef) -> Option<bool> {
        let open = rows::row_twirl(def, param)?;
        let range = matches!(param.kind, ParamKind::Slider { .. } | ParamKind::Angle);
        Some(open && !(self.starts_closed && range))
    }

    /// Opens or closes every group and twirled row in `params`.
    fn twirl_params(
        &mut self,
        effect: &PrimPath,
        def: &EffectDef,
        params: &[EffectParamDef],
        open: bool,
    ) {
        for p in params {
            let row = self.row_twirl(def, p);
            // Both sets hold what is twirled away from its default.
            let (toggled, default) = if matches!(p.kind, ParamKind::GroupStart) {
                (&mut self.toggled_groups, !p.flags.collapsed)
            } else if let Some(default) = row {
                (&mut self.open_params, default)
            } else {
                continue;
            };
            let key = param_key(effect, p);
            if open == default {
                toggled.remove(&key);
            } else {
                toggled.insert(key);
            }
        }
    }
}

fn param_key(effect: &PrimPath, param: &EffectParamDef) -> String {
    format!("{effect}#{}", param.id)
}
