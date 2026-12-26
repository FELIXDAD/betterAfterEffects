//! Marker commands: `marker.add`, `marker.edit`, `marker.move`, `marker.delete`.
//!
//! Markers are `Marker` prims in the `markers` folder of a comp (comp markers, comp
//! time) or of a layer (layer markers, layer time), as in AE; also of a sequence (its time)
//! or of a source (the source's time), as in Premiere.

use bae_model::ColdSort as _;
use std::collections::BTreeMap;

use bae_model::{Command, CommandError, PrimPath, PrimType, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::query::{self, MARKERS};
use crate::util::{child, create, ensure_folder, ensure_unlocked, fail, set};

/// Output of `marker.add`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MarkerOutput {
    /// The new marker (the first one when several owners got one).
    pub path: PrimPath,
    /// Every new marker, in owner order.
    pub paths: Vec<PrimPath>,
}

/// What a marker belongs to.
fn owner_of(path: &PrimPath) -> Option<PrimPath> {
    let folder = path.parent()?;
    (folder.name() == MARKERS)
        .then(|| folder.parent())
        .flatten()
}

fn check_owner(tx: &Transaction<'_>, owner: &PrimPath) -> Result<(), CommandError> {
    let ty = tx.stage().require_prim(owner)?.prim_type().cloned();
    let all = [
        PrimType::COMP,
        PrimType::LAYER,
        PrimType::SEQUENCE,
        PrimType::ASSET,
    ];
    if !ty.is_some_and(|ty| all.contains(&ty)) {
        return Err(fail(format!(
            "{owner} is not a comp, a layer, a sequence or footage"
        )));
    }
    Ok(())
}

/// Whether the markers of `owner` (a comp or layer) are locked (Lock Markers).
pub fn markers_locked(stage: &bae_model::Stage, owner: &PrimPath) -> bool {
    stage
        .prim(owner)
        .and_then(|v| query::static_value(&v, "markers_locked"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Refuses markers whose owner has its markers locked.
fn ensure_markers_unlocked<'a>(
    tx: &Transaction<'_>,
    markers: impl IntoIterator<Item = &'a PrimPath>,
) -> Result<(), CommandError> {
    for m in markers {
        if let Some(owner) = owner_of(m)
            && markers_locked(tx.stage(), &owner)
        {
            return Err(fail(format!("{owner}: its markers are locked")));
        }
    }
    Ok(())
}

fn check_marker(tx: &Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    let prim = tx.stage().require_prim(path)?;
    if prim.prim_type() != Some(&PrimType::MARKER) {
        return Err(fail(format!("{path} is not a marker")));
    }
    Ok(())
}

/// Marker fields that `marker.add` and `marker.edit` set (omitted = unchanged).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct MarkerFields {
    /// Duration in flicks (0 = a single-time marker).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<Time>,
    /// Sequences and sources: they have a name beside the comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Sequences and sources: comment, chapter, segmentation, web_link or flash_cue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Comment shown next to the marker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_point_name: Option<String>,
    /// Label colour index (0 = none, 1–16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protected_region: Option<bool>,
    /// Layer markers: a Segmentation Marker rather than a Comment Marker (AE 26).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<bool>,
    /// The cue point is an event, not a place to go to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_cue_point: Option<bool>,
    /// The cue point's parameters, instead of those there: values by name,
    /// a name encoded as in `ae:` attributes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<BTreeMap<String, String>>,
}

/// The attribute of [`MarkerFields::event_cue_point`].
pub const EVENT_CUE_POINT: &str = "ae:eventCuePoint";
/// Prefix of the attributes of [`MarkerFields::parameters`].
pub const PARAMETER: &str = "ae:param:";

impl MarkerFields {
    pub(crate) fn write(
        &self,
        tx: &mut Transaction<'_>,
        path: &PrimPath,
    ) -> Result<(), CommandError> {
        if let Some(d) = self.duration {
            set(tx, path, "duration", Value::Time(d.max(Time::ZERO)))?;
        }
        if let Some(kind) = &self.kind {
            set(tx, path, "marker:type", Value::Enum(kind.clone()))?;
        }
        for (attr, v) in [
            ("name", &self.name),
            ("comment", &self.comment),
            ("chapter", &self.chapter),
            ("url", &self.url),
            ("frame_target", &self.frame_target),
            ("cue_point_name", &self.cue_point_name),
        ] {
            if let Some(v) = v {
                set(tx, path, attr, Value::String(v.clone()))?;
            }
        }
        if let Some(l) = self.label {
            set(tx, path, "label", Value::Int(l.clamp(0, 16)))?;
        }
        if let Some(p) = self.protected_region {
            set(tx, path, "protected_region", Value::Bool(p))?;
        }
        if let Some(seg) = self.segment {
            set(tx, path, "segment", Value::Bool(seg))?;
        }
        if let Some(event) = self.event_cue_point {
            set(tx, path, EVENT_CUE_POINT, Value::Bool(event))?;
        }
        if let Some(parameters) = &self.parameters {
            let view = tx.stage().require_prim(path)?;
            let there = view.attr_names().into_iter();
            let there = there.filter(|a| a.starts_with(PARAMETER));
            for attr in there.map(str::to_owned).collect::<Vec<_>>() {
                tx.clear_attr(path, &attr)?;
            }
            for (name, value) in parameters {
                let attr = format!("{PARAMETER}{name}");
                set(tx, path, &attr, Value::String(value.clone()))?;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct AddMarker;

#[derive(Deserialize, JsonSchema)]
pub struct AddMarkerParams {
    /// The comp (comp marker), layer (layer marker), sequence or footage.
    #[serde(default)]
    pub owner: Option<PrimPath>,
    /// More owners: one marker each, in the same undo step (Add Marker with several
    /// layers selected).
    #[serde(default)]
    pub owners: Vec<PrimPath>,
    /// Marker time in flicks in the owner's time base: comp time for comp markers,
    /// layer time for layer markers, the source's own for footage.
    #[serde(default)]
    pub time: Option<Time>,
    /// Or a comp time, converted to each owner's time base.
    #[serde(default)]
    pub comp_time: Option<Time>,
    #[serde(flatten)]
    pub fields: MarkerFields,
}

impl Command for AddMarker {
    type Params = AddMarkerParams;
    type Output = MarkerOutput;
    const ID: &'static str = "marker.add";
    const TITLE: &'static str = "Add Marker";
    const DESCRIPTION: &'static str = "Add a comp marker (owner = comp), layer markers (owner / owners = layers), a sequence marker or a clip marker (owner = the sequence, or the footage the clip shows) at `time` (the owner's time base) or `comp_time`, optionally with a duration, comment, chapter, URL, cue point and label.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<MarkerOutput, CommandError> {
        let owners: Vec<PrimPath> = p.owner.into_iter().chain(p.owners).collect();
        if owners.is_empty() {
            return Err(fail("marker.add needs an owner"));
        }
        for o in &owners {
            check_owner(tx, o)?;
        }
        ensure_unlocked(tx.stage(), owners.iter())?;
        let mut paths = Vec::new();
        for owner in &owners {
            let time = match (p.time, p.comp_time) {
                (Some(t), _) => t,
                (None, Some(ct)) => query::to_key_time(tx.stage(), owner, ct),
                (None, None) => return Err(fail("marker.add needs time or comp_time")),
            };
            let folder = child(owner, MARKERS)?;
            ensure_folder(tx, &folder)?;
            let name = query::unique_child_name(tx.stage(), &folder, "Marker");
            let path = child(&folder, &name)?;
            create(tx, &path, PrimType::MARKER, None)?;
            set(tx, &path, "time", Value::Time(time))?;
            p.fields.write(tx, &path)?;
            paths.push(path);
        }
        Ok(MarkerOutput {
            path: paths[0].clone(),
            paths,
        })
    }
}

// ---------------------------------------------------------------------------

pub struct EditMarker;

#[derive(Deserialize, JsonSchema)]
pub struct EditMarkerParams {
    pub path: PrimPath,
    /// New time in flicks (same time base as `marker.add`).
    #[serde(default)]
    pub time: Option<Time>,
    #[serde(flatten)]
    pub fields: MarkerFields,
}

impl Command for EditMarker {
    type Params = EditMarkerParams;
    type Output = ();
    const ID: &'static str = "marker.edit";
    const TITLE: &'static str = "Edit Marker";
    const DESCRIPTION: &'static str = "Change a marker's time, duration, comment, chapter, URL, frame target, cue point name, label or protected region (the Marker dialog).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        check_marker(tx, &p.path)?;
        ensure_unlocked(tx.stage(), [&p.path])?;
        ensure_markers_unlocked(tx, [&p.path])?;
        if let Some(t) = p.time {
            set(tx, &p.path, "time", Value::Time(t))?;
        }
        p.fields.write(tx, &p.path)
    }
}

// ---------------------------------------------------------------------------

pub struct MoveMarkers;

#[derive(Deserialize, JsonSchema)]
pub struct MoveMarkersParams {
    pub markers: Vec<PrimPath>,
    /// Offset in flicks added to every marker time (may be negative).
    pub delta: Time,
}

impl Command for MoveMarkers {
    type Params = MoveMarkersParams;
    type Output = ();
    const ID: &'static str = "marker.move";
    const TITLE: &'static str = "Move Markers";
    const DESCRIPTION: &'static str =
        "Move markers in time by an offset (dragging markers in the timeline).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for m in &p.markers {
            check_marker(tx, m)?;
        }
        ensure_unlocked(tx.stage(), p.markers.iter())?;
        ensure_markers_unlocked(tx, p.markers.iter())?;
        for m in &p.markers {
            let t = marker_time(tx.stage(), m);
            set(tx, m, "time", Value::Time(t.saturating_add(p.delta)))?;
        }
        Ok(())
    }
}

/// A marker's time (its own time base).
pub fn marker_time(stage: &bae_model::Stage, path: &PrimPath) -> Time {
    stage
        .prim(path)
        .and_then(|v| query::static_value(&v, "time"))
        .and_then(|v| v.as_time())
        .unwrap_or(Time::ZERO)
}

// ---------------------------------------------------------------------------

pub struct DeleteMarkers;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteMarkersParams {
    pub markers: Vec<PrimPath>,
}

impl Command for DeleteMarkers {
    type Params = DeleteMarkersParams;
    type Output = ();
    const ID: &'static str = "marker.delete";
    const TITLE: &'static str = "Delete Markers";
    const DESCRIPTION: &'static str =
        "Delete comp or layer markers (Delete This Marker, Delete All Markers).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for m in &p.markers {
            check_marker(tx, m)?;
            if owner_of(m).is_none() {
                return Err(fail(format!("{m} is not in a markers folder")));
            }
        }
        ensure_unlocked(tx.stage(), p.markers.iter())?;
        ensure_markers_unlocked(tx, p.markers.iter())?;
        crate::layer::delete_prims(tx, &p.markers, Time::ZERO)
    }
}

// ---------------------------------------------------------------------------

pub struct LockMarkers;

#[derive(Deserialize, JsonSchema)]
pub struct LockMarkersParams {
    /// Comps (their own markers) or layers.
    pub owners: Vec<PrimPath>,
    pub locked: bool,
}

impl Command for LockMarkers {
    type Params = LockMarkersParams;
    type Output = ();
    const ID: &'static str = "marker.lock";
    const TITLE: &'static str = "Lock Markers";
    const DESCRIPTION: &'static str = "Lock or unlock the markers of comps or layers (AE: Layer > Markers > Lock Markers, the marker menu): locked markers cannot be moved, edited or deleted.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for o in &p.owners {
            check_owner(tx, o)?;
        }
        for o in &p.owners {
            set(tx, o, "markers_locked", Value::Bool(p.locked))?;
        }
        Ok(())
    }
}

/// The markers of a comp or layer, sorted by time.
pub fn markers_of(stage: &bae_model::Stage, owner: &PrimPath) -> Vec<(PrimPath, Time)> {
    let Ok(folder) = owner.child(MARKERS) else {
        return Vec::new();
    };
    let mut out: Vec<(PrimPath, Time)> = stage
        .children(&folder)
        .into_iter()
        .filter(|p| {
            stage
                .prim(p)
                .is_some_and(|v| v.prim_type() == Some(&PrimType::MARKER))
        })
        .map(|p| {
            let t = marker_time(stage, &p);
            (p, t)
        })
        .collect();
    out.cold_sort_by_key(|(_, t)| *t);
    out
}

// ---------------------------------------------------------------------------

pub struct UpdateMarkersFromSource;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateMarkersFromSourceParams {
    /// Layers with a source (a pre-comp's comp markers, a footage item's markers).
    pub layers: Vec<PrimPath>,
}

/// The source of `layer` when it has markers to copy.
pub fn marker_source(stage: &bae_model::Stage, layer: &PrimPath) -> Option<PrimPath> {
    let source = stage
        .prim(layer)?
        .value("source")
        .and_then(|v| v.as_prim_ref())
        .cloned()?;
    stage.has_prim(&source).then_some(source)
}

/// Copies `source`'s markers (a comp's comp markers, a footage item's file
/// markers) onto `layer` at the same source time (layer time); returns them.
pub(crate) fn copy_source_markers(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    source: &PrimPath,
) -> Result<Vec<PrimPath>, CommandError> {
    let copies: Vec<Vec<(String, Value)>> = markers_of(tx.stage(), source)
        .iter()
        .filter_map(|(m, _)| {
            let view = tx.stage().prim(m)?;
            Some(
                view.attr_names()
                    .into_iter()
                    // Protected regions are comp markers only.
                    .filter(|a| *a != "protected_region")
                    .filter_map(|a| Some((a.to_owned(), view.value(a)?.clone())))
                    .collect(),
            )
        })
        .collect();
    let mut paths = Vec::new();
    if copies.is_empty() {
        return Ok(paths);
    }
    let folder = child(layer, MARKERS)?;
    ensure_folder(tx, &folder)?;
    for attrs in copies {
        let name = query::unique_child_name(tx.stage(), &folder, "Marker");
        let path = child(&folder, &name)?;
        create(tx, &path, PrimType::MARKER, None)?;
        for (attr, value) in attrs {
            set(tx, &path, &attr, value)?;
        }
        paths.push(path);
    }
    Ok(paths)
}

impl Command for UpdateMarkersFromSource {
    type Params = UpdateMarkersFromSourceParams;
    type Output = MarkerOutput;
    const ID: &'static str = "marker.update_from_source";
    const TITLE: &'static str = "Update Markers From Source";
    const DESCRIPTION: &'static str = "AE Layer > Markers > Update Markers From Source: each layer's markers become copies of its source's markers (a pre-comp's comp markers, a footage item's file markers), at the same source time (layer time); the layer's own markers are replaced, as in AE 26.2.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<MarkerOutput, CommandError> {
        let layers: Vec<(PrimPath, PrimPath)> = p
            .layers
            .iter()
            .filter_map(|l| marker_source(tx.stage(), l).map(|s| (l.clone(), s)))
            .collect();
        if layers.is_empty() {
            return Err(fail("select a layer with a source"));
        }
        ensure_unlocked(tx.stage(), layers.iter().map(|(l, _)| l))?;
        if let Some((l, _)) = layers.iter().find(|(l, _)| markers_locked(tx.stage(), l)) {
            return Err(fail(format!("{l}: its markers are locked")));
        }
        let mut paths = Vec::new();
        for (layer, source) in &layers {
            let own: Vec<PrimPath> = markers_of(tx.stage(), layer)
                .into_iter()
                .map(|(m, _)| m)
                .collect();
            crate::layer::delete_prims(tx, &own, Time::ZERO)?;
            paths.extend(copy_source_markers(tx, layer, source)?);
        }
        let path = paths
            .first()
            .cloned()
            .unwrap_or_else(|| layers[0].0.clone());
        Ok(MarkerOutput { path, paths })
    }
}
