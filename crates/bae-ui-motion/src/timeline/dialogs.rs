//! Keyframe dialogs: Keyframe Interpolation (AE-ANI-048, Cmd/Ctrl+Alt+K) and
//! Keyframe Velocity (AE-ANI-047, Cmd/Ctrl+Shift+K), opened from the Animation menu
//! actions and the keyframe context menu. OK runs one `key.edit` (one undo step);
//! Esc or Cancel closes without a command.
//!
//! The Timeline draws them ([`show`]) in the dialogs' common window
//! (`bae_ui::dialog`).

use bae_model::{AttrSpec, Ease};
use bae_motion::KeyEdit;
use bae_ui::dialog::{self, Outcome};
use bae_ui::widgets::HotNumber;

use super::*;

/// An open keyframe dialog (held in the session, drawn by the Timeline).
#[derive(Clone, Debug)]
pub enum KeyDialog {
    Interpolation(InterpolationDialog),
    Velocity(VelocityDialog),
    TimeRemap { key: KeyRef, text: String },
    Marker(Box<super::markers::MarkerDialog>),
    Sequence(SequenceDialog),
}

// ---------------------------------------------------------------------------
// Keyframe Interpolation.

/// Temporal Interpolation menu, in AE's order.
pub(crate) const TEMPORAL: [&str; 6] = [
    "Current Settings",
    "Linear",
    "Bezier",
    "Continuous Bezier",
    "Auto Bezier",
    "Hold",
];
/// Spatial Interpolation menu.
pub(crate) const SPATIAL: [&str; 5] = [
    "Current Settings",
    "Linear",
    "Bezier",
    "Continuous Bezier",
    "Auto Bezier",
];
/// Roving menu.
pub(crate) const ROVING: [&str; 3] = ["Current Settings", "Rove Across Time", "Lock To Time"];

#[derive(Clone, Debug)]
pub struct InterpolationDialog {
    pub keys: Vec<KeyRef>,
    /// Index into [`TEMPORAL`].
    pub temporal: usize,
    /// Index into [`SPATIAL`].
    pub spatial: usize,
    /// Index into [`ROVING`].
    pub roving: usize,
}

impl InterpolationDialog {
    pub fn new(keys: Vec<KeyRef>) -> Self {
        Self {
            keys,
            temporal: 0,
            spatial: 0,
            roving: 0,
        }
    }
}

fn is_spatial(attr: &str, spec: &AttrSpec) -> bool {
    bae_anim::schema::curve_kind(attr, spec) == bae_anim::CurveKind::Spatial
}

/// The keys grouped by property, with each property's keyframes.
fn by_property<'a>(
    stage: &'a Stage,
    keys: &'a [KeyRef],
) -> Vec<(&'a PrimPath, &'a str, &'a AttrSpec, Vec<&'a KeyRef>)> {
    let mut out: Vec<(&PrimPath, &str, &AttrSpec, Vec<&KeyRef>)> = Vec::new();
    for k in keys {
        if let Some(entry) = out
            .iter_mut()
            .find(|(p, a, _, _)| **p == k.path && *a == k.attr)
        {
            entry.3.push(k);
        } else if let Some(spec) = query::attr_spec(stage, &k.path, &k.attr) {
            out.push((&k.path, k.attr.as_str(), spec, vec![k]));
        }
    }
    out
}

/// The `key.edit` edits for the dialog's choices. A method newly applied to a side
/// starts from AE's automatic values (Bezier from Linear keeps the curve of Auto
/// Bezier); "Current Settings" leaves that aspect alone. Spatial interpolation and
/// roving apply to spatial properties only; roving never to a property's first or
/// last keyframe.
pub(crate) fn interpolation_edits(stage: &Stage, d: &InterpolationDialog) -> Vec<KeyEdit> {
    let mut edits = Vec::new();
    for (_, attr, spec, keys) in by_property(stage, &d.keys) {
        let spatial = is_spatial(attr, spec);
        // AE's automatic values for these keys (temporal eases and spatial tangents).
        let auto = {
            let autos: Vec<KeyEdit> = keys
                .iter()
                .map(|k| {
                    let mut e = KeyEdit::new((*k).clone());
                    e.auto_bezier = Some(true);
                    if spatial {
                        e.spatial_auto_bezier = Some(true);
                    }
                    e
                })
                .collect();
            let refs: Vec<&KeyEdit> = autos.iter().collect();
            bae_motion::apply_key_edits(attr, spec, &refs).0
        };
        let first = spec.keyframes.keys().next().copied();
        let last = spec.keyframes.keys().next_back().copied();
        for k in keys {
            let (Some(kf), Some(akf)) = (spec.keyframes.get(&k.time), auto.keyframes.get(&k.time))
            else {
                continue;
            };
            let mut e = KeyEdit::new(k.clone());
            match TEMPORAL[d.temporal] {
                "Linear" | "Hold" => {
                    let i = if TEMPORAL[d.temporal] == "Hold" {
                        Interpolation::Hold
                    } else {
                        Interpolation::Linear
                    };
                    e.interp_in = Some(i);
                    e.interp_out = Some(i);
                    e.auto_bezier = Some(false);
                    e.continuous = Some(false);
                }
                "Bezier" | "Continuous Bezier" => {
                    e.interp_in = Some(Interpolation::Bezier);
                    e.interp_out = Some(Interpolation::Bezier);
                    e.auto_bezier = Some(false);
                    e.continuous = Some(TEMPORAL[d.temporal] == "Continuous Bezier");
                    if kf.interp_in != Interpolation::Bezier {
                        e.ease_in = Some(akf.ease_in.clone());
                    }
                    if kf.interp_out != Interpolation::Bezier {
                        e.ease_out = Some(akf.ease_out.clone());
                    }
                }
                "Auto Bezier" => e.auto_bezier = Some(true),
                _ => {}
            }
            if spatial {
                let zero = |t: Option<[f64; 3]>| t.is_none_or(|t| t == [0.0; 3]);
                match SPATIAL[d.spatial] {
                    "Linear" => {
                        e.spatial_in = Some([0.0; 3]);
                        e.spatial_out = Some([0.0; 3]);
                        e.spatial_auto_bezier = Some(false);
                        e.spatial_continuous = Some(false);
                    }
                    "Bezier" | "Continuous Bezier" => {
                        if zero(kf.spatial_in) && zero(kf.spatial_out) {
                            e.spatial_in = akf.spatial_in.or(Some([0.0; 3]));
                            e.spatial_out = akf.spatial_out.or(Some([0.0; 3]));
                        }
                        e.spatial_auto_bezier = Some(false);
                        e.spatial_continuous = Some(SPATIAL[d.spatial] == "Continuous Bezier");
                    }
                    "Auto Bezier" => e.spatial_auto_bezier = Some(true),
                    _ => {}
                }
                let ends = Some(k.time) == first || Some(k.time) == last;
                match ROVING[d.roving] {
                    "Rove Across Time" if !ends => e.roving = Some(true),
                    "Lock To Time" => e.roving = Some(false),
                    _ => {}
                }
            }
            edits.push(e);
        }
    }
    edits
}

/// Whether any of `keys` is on a spatial property (the Spatial and Roving menus
/// are enabled).
fn any_spatial(stage: &Stage, keys: &[KeyRef]) -> bool {
    by_property(stage, keys)
        .iter()
        .any(|(_, attr, spec, _)| is_spatial(attr, spec))
}

/// The line under a menu of the Keyframe Interpolation dialog, for its choice.
fn interpolation_note(choice: &str, roving: bool) -> &'static str {
    match (choice, roving) {
        ("Current Settings", false) => "Keeps the interpolation each selected keyframe has.",
        ("Current Settings", true) => "Keeps whether each selected keyframe roves.",
        ("Linear", _) => "Changes at a constant rate between keyframes.",
        ("Bezier", _) => "Curves you shape with separate incoming and outgoing handles.",
        ("Continuous Bezier", _) => "Smooth change through the keyframe; the handles stay joined.",
        ("Auto Bezier", _) => "Smooth change, recomputed when neighbouring keyframes change.",
        ("Hold", _) => "Keeps the value until the next keyframe.",
        ("Rove Across Time", _) => "Times the keyframe from its neighbours for an even speed.",
        ("Lock To Time", _) => "Keeps the keyframe at its current time.",
        _ => "",
    }
}

fn interpolation_body(ui: &mut Ui, stage: &Stage, d: &mut InterpolationDialog) {
    let spatial = any_spatial(stage, &d.keys);
    const LABELS: [&str; 3] = [
        "Temporal Interpolation:",
        "Spatial Interpolation:",
        "Roving:",
    ];
    let column = dialog::widest(ui, &LABELS.map(tr));
    let field = column + dialog::LABEL_GAP;
    ui.set_width(field + 180.0);
    let rows: [(&mut usize, &[&str], bool); 3] = [
        (&mut d.temporal, &TEMPORAL, true),
        (&mut d.spatial, &SPATIAL, spatial),
        (&mut d.roving, &ROVING, spatial),
    ];
    for (label, (selected, items, enabled)) in LABELS.into_iter().zip(rows) {
        let width = 180.0;
        dialog::enabled_ui(ui, enabled, |ui| {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                dialog::label_to(ui, column, tr(label));
                dialog::at_x(ui, field);
                let names: Vec<&str> = items.iter().map(|s| tr(s)).collect();
                widgets::dropdown(ui, label, selected, &names, width).labeled_value(
                    egui::WidgetType::ComboBox,
                    tr(label),
                    names[*selected],
                );
            });
            let note = interpolation_note(items[*selected], items.len() == ROVING.len());
            // Under the dropdown, ending with it (AE); room for two lines, so
            // the box keeps its size.
            let size = vec2(ui.available_width(), 36.0);
            let layout = egui::Layout::top_down(egui::Align::Max);
            ui.allocate_ui_with_layout(size, layout, |ui| {
                ui.set_min_size(size);
                ui.add(egui::Label::new(tr(note)).wrap());
            });
        });
    }
}

// ---------------------------------------------------------------------------
// Keyframe Velocity.

#[derive(Clone, Debug)]
pub struct VelocityDialog {
    pub keys: Vec<KeyRef>,
    /// Property the dialog names (the first key's).
    pub attr: String,
    /// Per dimension: incoming and outgoing ease (the first key's values).
    pub ease_in: Vec<Ease>,
    pub ease_out: Vec<Ease>,
    /// Continuous (Lock Outgoing to Incoming).
    pub continuous: bool,
    /// Lock Dimensions (several dimensions, not spatial): one edit sets them all.
    pub lock_dims: bool,
}

impl VelocityDialog {
    /// The dialog for `keys` (None when the first key is gone). A Bezier side shows
    /// its ease; a Linear or Hold side what AE shows for it: the segment's average
    /// speed and 16.667 % influence (R1 on AE 26).
    pub fn new(stage: &Stage, keys: Vec<KeyRef>) -> Option<Self> {
        let k = keys.first()?;
        let spec = query::attr_spec(stage, &k.path, &k.attr)?;
        let kf = spec.keyframes.get(&k.time)?;
        let n = query::ease_dimensions(&k.attr, spec, &kf.value);
        let spatial = is_spatial(&k.attr, spec);
        let a = crate::graph::comps(&kf.value).unwrap_or_default();
        let side = |bezier: bool, e: &[Ease], neighbour: Option<(&Time, &bae_model::Keyframe)>| {
            (0..n)
                .map(|i| {
                    if bezier && let Some(e) = e.get(i).or_else(|| e.first()) {
                        return *e;
                    }
                    let speed = neighbour.map_or(0.0, |(t, nk)| {
                        let dt = (*t - k.time).as_seconds();
                        let b = crate::graph::comps(&nk.value).unwrap_or_default();
                        let d = |j: usize| {
                            b.get(j).copied().unwrap_or(0.0) - a.get(j).copied().unwrap_or(0.0)
                        };
                        if dt.abs() < 1e-9 {
                            0.0
                        } else if spatial {
                            (0..a.len()).map(|j| d(j).powi(2)).sum::<f64>().sqrt() / dt.abs()
                        } else {
                            d(i) / dt
                        }
                    });
                    Ease {
                        speed,
                        influence: 100.0 / 6.0,
                    }
                })
                .collect::<Vec<_>>()
        };
        let next = spec.keyframes.range(k.time + Time(1)..).next();
        let prev = spec.keyframes.range(..k.time).next_back();
        Some(Self {
            attr: k.attr.clone(),
            ease_in: side(kf.interp_in == Interpolation::Bezier, &kf.ease_in, prev),
            ease_out: side(kf.interp_out == Interpolation::Bezier, &kf.ease_out, next),
            continuous: kf.flags.temporal_continuous,
            lock_dims: true,
            keys,
        })
    }
}

/// OK in Keyframe Velocity: every selected key of the same kind gets the entered
/// speeds and influences; both sides become Bezier and lose Auto Bezier.
pub(crate) fn velocity_edits(stage: &Stage, d: &VelocityDialog) -> Vec<KeyEdit> {
    let mut edits = Vec::new();
    for (_, attr, spec, keys) in by_property(stage, &d.keys) {
        for k in keys {
            let Some(kf) = spec.keyframes.get(&k.time) else {
                continue;
            };
            let n = query::ease_dimensions(attr, spec, &kf.value);
            let fit = |e: &[Ease]| -> Vec<Ease> {
                (0..n)
                    .map(|i| e.get(i).or_else(|| e.last()).copied().unwrap_or_default())
                    .collect()
            };
            let mut e = KeyEdit::new(k.clone());
            e.interp_in = Some(Interpolation::Bezier);
            e.interp_out = Some(Interpolation::Bezier);
            e.ease_in = Some(fit(&d.ease_in));
            e.ease_out = Some(fit(&d.ease_out));
            e.auto_bezier = Some(false);
            e.continuous = Some(d.continuous);
            edits.push(e);
        }
    }
    edits
}

/// AE's speed unit for a property.
fn speed_unit(attr: &str) -> &'static str {
    match attr {
        "transform:scale" | "transform:opacity" | "opacity" => "percent/sec",
        "time_remap" => "seconds/sec",
        a if a.contains("rotation") || a.contains("orientation") || a.contains("skew") => {
            "degrees/sec"
        }
        a if a.contains("position") || a.contains("anchor") => "pixels/sec",
        _ => "units/sec",
    }
}

/// "For keyframe #2 at time 0:00:01:00", and the property's name.
fn velocity_key(stage: &Stage, d: &VelocityDialog) -> Option<(String, String)> {
    let key = d.keys.first()?;
    let spec = query::attr_spec(stage, &key.path, &key.attr)?;
    let number = spec.keyframes.range(..=key.time).count();
    let info = query::comp_info(stage, &query::owning_comp(stage, &key.path)?)?;
    let time = common::timecode(&info, query::to_comp_time(stage, &key.path, key.time));
    let name = crate::props::prop_label(stage, &key.path, &key.attr).unwrap_or_default();
    let text = tr("For keyframe #{n} at time {time}")
        .replace("{n}", &number.to_string())
        .replace("{time}", &time);
    Some((text, name))
}

fn velocity_body(ui: &mut Ui, stage: &Stage, d: &mut VelocityDialog) {
    let unit = format!(" {}", tr(speed_unit(&d.attr)));
    let n = d.ease_in.len();
    ui.set_width(600.0);
    let key = velocity_key(stage, d);
    if let Some((_, name)) = &key {
        ui.label(tr("Keyframe Type: {name}").replace("{name}", name));
    }
    if n > 1 {
        widgets::checkbox(ui, &mut d.lock_dims, tr("Lock Dimensions"));
    }
    let lock = n > 1 && d.lock_dims;
    // (incoming side, dimension, new speed / influence)
    let mut speed_edit: Option<(bool, usize, f64)> = None;
    let mut influence_edit: Option<(bool, f64)> = None;
    let names: Vec<String> = match n {
        1 => vec![tr("Speed:").to_owned()],
        _ => ["X", "Y", "Z"]
            .iter()
            .take(n)
            .map(|axis| format!("{} {axis}", tr("Dimension:")))
            .collect(),
    };
    let mut labels: Vec<&str> = names.iter().map(String::as_str).collect();
    labels.push(tr("Influence:"));
    let column = dialog::widest(ui, &labels);
    // AE: incoming at the left, outgoing at the right.
    let column = column.max(74.0);
    ui.spacing_mut().item_spacing.x = 12.0;
    ui.columns(2, |sides| {
        for (ui, incoming) in sides.iter_mut().zip([true, false]) {
            let (title, eases) = if incoming {
                ("Incoming Velocity", &mut d.ease_in)
            } else {
                ("Outgoing Velocity", &mut d.ease_out)
            };
            dialog::group(ui, tr(title), |ui| {
                ui.set_width(ui.available_width());
                let number =
                    |ui: &mut Ui, label: &str, what: &'static str, value: HotNumber<'_>| {
                        let name = format!("{} {}", tr(title), tr(what));
                        dialog::row(ui, column, label, |ui| {
                            ui.add(value.decimals(2).label(&name)).changed()
                        })
                    };
                for (i, e) in eases.iter_mut().enumerate() {
                    let speed = HotNumber::new(&mut e.speed).suffix(&unit);
                    if number(ui, &names[i], "Speed:", speed) {
                        speed_edit = Some((incoming, i, e.speed));
                    }
                    let influence = HotNumber::new(&mut e.influence).range(0.1..=100.0);
                    let influence = influence.speed(0.1).suffix(" %");
                    if number(ui, tr("Influence:"), "Influence:", influence) {
                        influence_edit = Some((incoming, e.influence));
                    }
                }
            });
        }
    });
    // Lock Dimensions: one dimension's edit sets them all; Continuous: a speed
    // edit sets the other side too.
    if let Some((incoming, i, v)) = speed_edit {
        let dims: Vec<usize> = if lock { (0..n).collect() } else { vec![i] };
        for side in [incoming, !incoming] {
            if side != incoming && !d.continuous {
                continue;
            }
            let eases = if side {
                &mut d.ease_in
            } else {
                &mut d.ease_out
            };
            for j in &dims {
                eases[*j].speed = v;
            }
        }
    }
    if lock && let Some((incoming, v)) = influence_edit {
        let eases = if incoming {
            &mut d.ease_in
        } else {
            &mut d.ease_out
        };
        eases.iter_mut().for_each(|e| e.influence = v);
    }
    widgets::checkbox(
        ui,
        &mut d.continuous,
        tr("Continuous (Lock Outgoing to Incoming)"),
    );
    let text = match (d.keys.len(), key) {
        (0 | 1, key) => key.map(|(text, _)| text).unwrap_or_default(),
        (n, _) => tr("Sets the velocity of {n} keyframes").replace("{n}", &n.to_string()),
    };
    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
        ui.label(text)
    });
}

// ---------------------------------------------------------------------------
// Sequence Layers (Animation > Keyframe Assistant).

/// Transition menu, in AE's order, with the `layer.sequence` names.
pub(crate) const TRANSITIONS: [(&str, &str); 3] = [
    ("Off", "off"),
    ("Dissolve Front Layer", "dissolve_front"),
    ("Cross Dissolve Front and Back Layers", "cross_dissolve"),
];

#[derive(Clone, Debug)]
pub struct SequenceDialog {
    /// In playing order (the selection order).
    pub layers: Vec<PrimPath>,
    pub info: CompInfo,
    pub overlap: bool,
    /// The Duration field's text (timecode).
    pub duration: String,
    /// Index into [`TRANSITIONS`].
    pub transition: usize,
}

impl SequenceDialog {
    pub fn new(layers: Vec<PrimPath>, info: CompInfo) -> Self {
        let duration = common::duration_code(&info, Time::from_seconds(1.0));
        Self {
            layers,
            info,
            overlap: false,
            duration,
            transition: 0,
        }
    }

    fn command(&self) -> (&'static str, serde_json::Value) {
        let overlap = if self.overlap {
            bae_ui::widgets::TimeFormat::timecode(self.info.frame_rate.as_f64())
                .parse(&self.duration)
                .map_or(Time::ZERO, |f| self.info.frame_rate.frame_to_time(f.max(0)))
        } else {
            Time::ZERO
        };
        let transition = if self.overlap {
            TRANSITIONS[self.transition].1
        } else {
            "off"
        };
        (
            "layer.sequence",
            json!({"layers": self.layers, "overlap": overlap, "transition": transition}),
        )
    }
}

fn sequence_body(ui: &mut Ui, d: &mut SequenceDialog) {
    let labels = [tr("Duration:"), tr("Transition:")];
    let column = dialog::widest(ui, &labels).max(51.0);
    let names: Vec<&str> = TRANSITIONS.iter().map(|(t, _)| tr(t)).collect();
    let menu = bae_ui::form::dropdown_width(ui, &names).max(160.0);
    ui.set_width((column + menu + 28.0).max(385.0));
    let title = dialog::GroupTitle::Check(tr("Overlap"), &mut d.overlap);
    let fps = d.info.frame_rate.as_f64();
    dialog::group_box(ui, title, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 9.0;
        dialog::row(ui, column, labels[0], |ui| {
            let r = ui
                .add(dialog::text_edit(&mut d.duration, 80.0))
                .labeled(egui::WidgetType::TextEdit, labels[0]);
            dialog::select_on_entry(&r, &d.duration);
            let format = bae_ui::widgets::TimeFormat::timecode(fps);
            let frames = format.parse(&d.duration).unwrap_or(0).max(0);
            let base = bae_ui::widgets::timecode_base(fps).to_string();
            let read = tr("is {time}  Base {base}")
                .replace("{time}", &format.format(frames))
                .replace("{base}", &base);
            let ink = if ui.is_enabled() {
                color::TEXT
            } else {
                dialog::TEXT_DISABLED
            };
            ui.label(egui::RichText::new(read).color(ink));
        });
        dialog::row(ui, column, labels[1], |ui| {
            widgets::dropdown(ui, "sequence_transition", &mut d.transition, &names, menu)
                .labeled_value(egui::WidgetType::ComboBox, labels[1], names[d.transition]);
        });
    });
}

// ---------------------------------------------------------------------------
// Host.

// The remap value is a source position. The outer comp's start timecode
// does not shift it. Use the same display and parser for the row and dialog.
pub(super) fn remap_format(style: common::TimeStyle, info: &CompInfo) -> widgets::TimeFormat {
    let fps = info.frame_rate.as_f64();
    if style.frames {
        style.frame_format(fps, Some(0))
    } else {
        widgets::TimeFormat::timecode(fps)
    }
}

fn remap_info(stage: &Stage, key: &KeyRef) -> Option<(bae_model::FrameRate, widgets::TimeFormat)> {
    let comp = query::owning_comp(stage, &key.path)?;
    let info = query::comp_info(stage, &comp)?;
    Some((
        info.frame_rate,
        remap_format(common::TimeStyle::read(stage), &info),
    ))
}

impl KeyDialog {
    pub(crate) fn remap(stage: &Stage, key: &KeyRef) -> Option<Self> {
        if key.attr != "time_remap" || query::is_locked(stage, &key.path) {
            return None;
        }
        let source = query::sample_attr(stage, &key.path, &key.attr, key.time)?.as_time()?;
        let (rate, format) = remap_info(stage, key)?;
        Some(Self::TimeRemap {
            key: key.clone(),
            text: format.format(rate.time_to_frame(source)),
        })
    }

    fn title(&self) -> &'static str {
        match self {
            KeyDialog::Interpolation(_) => "Keyframe Interpolation",
            KeyDialog::Velocity(_) => "Keyframe Velocity",
            KeyDialog::TimeRemap { .. } => "Time Remap",
            KeyDialog::Marker(d) => d.title(),
            KeyDialog::Sequence(_) => "Sequence Layers",
        }
    }

    /// The command OK runs, if any.
    fn command(&self, stage: &Stage) -> Option<(&'static str, serde_json::Value)> {
        let edits = match self {
            KeyDialog::Interpolation(d) => interpolation_edits(stage, d),
            KeyDialog::Velocity(d) => velocity_edits(stage, d),
            KeyDialog::TimeRemap { key, text } => {
                if !query::is_remapped(stage, &key.path) || query::is_locked(stage, &key.path) {
                    return None;
                }
                let end = query::remap_duration(stage, &key.path)?;
                let (rate, format) = remap_info(stage, key)?;
                let frame = format.parse(text)?;
                let original =
                    query::sample_attr(stage, &key.path, &key.attr, key.time)?.as_time()?;
                if frame == rate.time_to_frame(original) {
                    // Closing without an edit preserves sub-frame source time.
                    return None;
                }
                let time = rate.frame_to_time(frame).clamp(Time::ZERO, end);
                return Some((
                    "attr.set_at",
                    json!({
                        "path": key.path, "attr": key.attr, "time": key.time, "exact": true,
                        "value": bae_model::Value::Time(time)
                    }),
                ));
            }
            KeyDialog::Marker(d) => return Some(d.command(stage)),
            KeyDialog::Sequence(d) => return Some(d.command()),
        };
        (!edits.is_empty()).then(|| ("key.edit", json!({ "edits": edits })))
    }
}

/// Draw the session's keyframe dialog, if any; OK runs its `key.edit`.
pub(super) fn show(ctx: &egui::Context, cx: &mut PanelContext<'_>, session: &SharedSession) {
    let Some(mut dialog) = session.lock().key_dialog.clone() else {
        return;
    };
    let stage = cx.stage;
    let id = Id::new("bae-motion-key-dialog");
    let shown = dialog::window(ctx, id, tr(dialog.title()), |ui| {
        dialog::tall(ui);
        let mut valid = true;
        match &mut dialog {
            KeyDialog::Interpolation(d) => interpolation_body(ui, stage, d),
            KeyDialog::Velocity(d) => velocity_body(ui, stage, d),
            KeyDialog::TimeRemap { key, text } => {
                let label = tr("Source Time:");
                dialog::row(ui, 95., label, |ui| {
                    let r = ui
                        .add(dialog::text_edit(text, 105.0))
                        .labeled(egui::WidgetType::TextEdit, label);
                    dialog::select_on_entry(&r, text);
                });
                valid =
                    remap_info(stage, key).is_some_and(|(_, format)| format.parse(text).is_some());
            }
            KeyDialog::Marker(d) => {
                super::markers::marker_body(ui, d, &crate::prefs::current(cx.resources))
            }
            KeyDialog::Sequence(d) => sequence_body(ui, d),
        }
        dialog::buttons(ui, valid)
    });
    match shown {
        Some(Outcome::Ok) => {
            if let Some((id, params)) = dialog.command(stage) {
                cx.invoke_with(id, params);
            }
            session.lock().key_dialog = None;
        }
        Some(Outcome::Cancel) => session.lock().key_dialog = None,
        None if dialog::closed_by_title_bar(ctx, id) => session.lock().key_dialog = None,
        _ => session.lock().key_dialog = Some(dialog),
    }
}
