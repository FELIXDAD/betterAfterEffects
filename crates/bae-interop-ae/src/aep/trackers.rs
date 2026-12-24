//! Motion trackers (AE: the Tracker panel, a layer's `ADBE MTrackers`
//! group), read and written alike. A tracker is `tdmn` "ADBE MTracker", its
//! version (`tver`), what it does and the plug-in that tracks (`mtif`), what
//! the motion goes to (`mtpr`), the plug-in's options (`tpds` their size,
//! `mtpd`), then a group of `ADBE MTracker Pt` groups. Positions are pixels
//! of the source layer. Meanings read off AE 26.2.1's Tracker panel and
//! Options for projects differing in one value (2026-12-22).

use super::*;

/// What a tracker does, by `mtif`'s number: type, position, rotation, scale.
const KINDS: [(&str, bool, bool, bool); 17] = [
    ("stabilize", true, false, false),
    ("stabilize", false, true, false),
    ("stabilize", true, true, false),
    ("transform", true, false, false),
    ("transform", false, true, false),
    ("transform", true, true, false),
    ("parallel", true, false, false),
    ("perspective", true, false, false),
    ("raw", true, false, false),
    ("stabilize", false, false, true),
    ("stabilize", true, false, true),
    ("stabilize", false, true, true),
    ("stabilize", true, true, true),
    ("transform", false, false, true),
    ("transform", true, false, true),
    ("transform", false, true, true),
    ("transform", true, true, true),
];
/// AE's own tracking plug-in, the only one that comes with it.
const PLUG_IN: &str = "ADBE Motion Tracker";
const CHANNELS: [&str; 3] = ["rgb", "luminance", "saturation"];
/// What to do below the confidence threshold, from 1.
const LOW_CONFIDENCE: [&str; 4] = ["continue", "stop", "extrapolate", "adapt"];
/// AE's options as a new tracker has them.
pub(super) const OPTIONS: [u8; 20] = [0, 2, 0, 0, 0, 1, 0, 1, 0, 2, 0, 80, 0, 1, 0, 0, 4, 0, 0, 0];
/// The number of the effect a tracker's motion goes to, until [`targets`]
/// names it.
const TARGET_EFFECT: &str = "ae:trackerTargetEffect";
/// What a tracker's motion goes to: a layer's id, and the number of an effect
/// of it for a point of that effect.
pub(super) type Target = (u32, Option<u32>);
/// The layer's own group of trackers in BAE.
pub(super) const FOLDER: &str = "motion_trackers";

/// A track point's properties and AE's values for the ones a file leaves out
/// (at their default).
pub(super) const POINT: [(&str, Value); 7] = [
    ("ADBE MTracker Pt Feature Center", Value::Vec2([0.0; 2])),
    ("ADBE MTracker Pt Feature Size", Value::Vec2([20.0; 2])),
    ("ADBE MTracker Pt Search Ofst", Value::Vec2([0.0; 2])),
    ("ADBE MTracker Pt Search Size", Value::Vec2([40.0; 2])),
    ("ADBE MTracker Pt Confidence", Value::Float(100.0)),
    ("ADBE MTracker Pt Attach Pt", Value::Vec2([0.0; 2])),
    ("ADBE MTracker Pt Attach Pt Ofst", Value::Vec2([0.0; 2])),
];

/// The trackers of a layer's `ADBE MTrackers` group, named as BAE names them
/// (`tracker_1` …). `layer_ref` finds a layer of the comp by its id.
pub(super) fn read(
    group: &Chunk<'_>,
    cx: &PropContext<'_>,
    layer_ref: &dyn Fn(u32) -> Option<bae_model::PrimPath>,
    report: &mut Vec<ReportItem>,
) -> Vec<PrimTree> {
    let mut out: Vec<PrimTree> = Vec::new();
    let (mut info, mut target, mut options) = (None, None, None);
    for c in &group.children {
        if c.is(b"mtif") {
            info = Some(c.data);
        } else if c.is(b"mtpr") {
            target = Some(c.data);
        } else if c.is(b"mtpd") {
            options = Some(c.data);
        } else if c.is_list(b"tdgp") {
            let name = format!("tracker_{}", out.len() + 1);
            let settings = [info.take(), target.take(), options.take()];
            out.push(tracker(c, name, settings, cx, layer_ref, report));
        }
    }
    out
}

fn tracker(
    group: &Chunk<'_>,
    name: String,
    [info, target, options]: [Option<&[u8]>; 3],
    cx: &PropContext<'_>,
    layer_ref: &dyn Fn(u32) -> Option<bae_model::PrimPath>,
    report: &mut Vec<ReportItem>,
) -> PrimTree {
    let mut spec = PrimSpec::def(PrimType::MOTION_TRACKER);
    let s = &mut spec;
    let n = name.trim_start_matches("tracker_");
    set(s, "name", Value::String(given_name(group, "Tracker", n)));
    let info = Fields(info.unwrap_or(&[]));
    let kind = info.u32(0).map_or(0, |k| k as usize);
    // A tracker made by a script has no type yet: AE shows what the panel is
    // set to; Transform is its default.
    let (ty, position, rotation, scale) = KINDS.get(kind).copied().unwrap_or(KINDS[3]);
    set(s, "track_type", Value::Enum(ty.into()));
    for (key, on) in [
        ("position", position),
        ("rotation", rotation),
        ("scale", scale),
    ] {
        set(s, key, Value::Bool(on));
    }
    let path = format!("{}/motion_trackers/{name}", cx.path);
    let options = options
        .filter(|o| o.len() == OPTIONS.len())
        .unwrap_or(&OPTIONS);
    let o = Fields(options);
    let plug_in = info.cstr(8, 32);
    if !(plug_in.is_empty() || plug_in == PLUG_IN) {
        unsupported(
            report,
            &path,
            Some(&plug_in),
            "tracking plug-in BAE does not have: its options are left out",
        );
    } else {
        if let Some(c) = o.u16(4).and_then(|c| CHANNELS.get(usize::from(c))) {
            set(s, "channel", Value::Enum((*c).into()));
        }
        set(
            s,
            "threshold",
            Value::Float(f64::from(o.u16(10).unwrap_or(80))),
        );
        let enhance = if options[12] != 0 { "sharpen" } else { "none" };
        set(s, "enhance", Value::Enum(enhance.into()));
        set(s, "subpixel", Value::Bool(options[13] != 0));
        let low = u32::from_le_bytes([options[16], options[17], options[18], options[19]]);
        if let Some(l) = (low as usize)
            .checked_sub(1)
            .and_then(|l| LOW_CONFIDENCE.get(l))
        {
            set(s, "low_confidence", Value::Enum((*l).into()));
        }
    }
    // The motion target: a layer, or a point of one of its effects.
    let target = Fields(target.unwrap_or(&[]));
    if ty != "stabilize"
        && let Some(layer) = target.u32(0).filter(|id| *id != 0).and_then(layer_ref)
    {
        set(s, "target", Value::PrimRef(layer));
        if target.u32(4) == Some(1)
            && let (Some(effect), Some(param)) = (target.u32(8), target.u32(12))
        {
            // Named once the comp's layers are all read (`targets`).
            set(s, TARGET_EFFECT, Value::Int(i64::from(effect)));
            set(
                s,
                "target_property",
                Value::String(bae_model::effect::param_attr(param)),
            );
        }
    }
    let multi = rotation || scale;
    let mut points = Vec::new();
    let mut custom = 0;
    for (mn, c) in items(group) {
        if mn != "ADBE MTracker Pt" || !c.is_list(b"tdgp") {
            continue;
        }
        let n = points.len() + 1;
        let own = match ty {
            // The fourth corner follows from the three AE tracks.
            "parallel" | "perspective" => n <= 4,
            "raw" => n == 1,
            _ => n == 1 || n == 2 && multi,
        };
        let point = if own {
            format!("point_{n}")
        } else {
            custom += 1;
            format!("custom_point_{custom}")
        };
        points.push(track_point(c, point, n, &path, cx, report));
    }
    // Where BAE puts new points: the middle of the ones there are.
    let centers: Vec<[f64; 2]> = points.iter().filter_map(first_center).collect();
    if !centers.is_empty() {
        let n = centers.len() as f64;
        let sum = centers
            .iter()
            .fold([0.0; 2], |a, c| [a[0] + c[0], a[1] + c[1]]);
        set(s, "origin", Value::Vec2([sum[0] / n, sum[1] / n]));
    }
    PrimTree {
        name,
        spec,
        children: points,
    }
}

/// A group's name in AE, or `kind` and its number when it has none.
pub(super) fn given_name(group: &Chunk<'_>, kind: &str, n: &str) -> String {
    group
        .child(b"tdsn")
        .and_then(|n| nested_utf8(n.data))
        .filter(|n| !n.is_empty() && n != "-_0_/-")
        .unwrap_or_else(|| format!("{kind} {n}"))
}

fn track_point(
    group: &Chunk<'_>,
    name: String,
    n: usize,
    tracker: &str,
    cx: &PropContext<'_>,
    report: &mut Vec<ReportItem>,
) -> PrimTree {
    let mut spec = PrimSpec::def(PrimType::TRACK_POINT);
    let title = given_name(group, "Track Point", &n.to_string());
    set(&mut spec, "name", Value::String(title));
    let path = format!("{tracker}/{name}");
    for (mn, c) in items(group) {
        if !c.is_list(b"tdbs") || !POINT.iter().any(|(p, _)| *p == mn) {
            continue;
        }
        let a = raw_prop(c).into_attr(&mn, [1.0; 3], cx.clock, cx.layer, report, &path);
        if let Some(a) = a {
            let a = reshape(a, PARAM_POINT);
            spec.attrs.insert(names::encode_names(&[&mn]).into(), a);
        }
    }
    for (mn, value) in POINT {
        spec.attrs
            .entry(names::encode_names(&[mn]).into())
            .or_insert_with(|| AttrSpec::with_value(value));
    }
    PrimTree {
        name,
        spec,
        children: Vec::new(),
    }
}

/// Where a point's feature starts.
fn first_center(point: &PrimTree) -> Option<[f64; 2]> {
    let a = point.spec.attrs.get(&names::encode_names(&[POINT[0].0]))?;
    let first = a.keyframes.values().next().map(|k| &k.value);
    match first.or(a.value.as_ref())? {
        Value::Vec2(c) => Some(*c),
        _ => None,
    }
}

/// Points trackers whose motion goes to an effect's point at that effect, now
/// that the comp's `layers` are read.
pub(super) fn targets(layers: &mut [PrimTree]) {
    let effects: HashMap<String, Vec<String>> = layers
        .iter()
        .map(|l| {
            let named = children(l, "effects").map(|e| e.name.clone());
            (l.name.clone(), named.collect())
        })
        .collect();
    for layer in layers {
        let folder = layer.children.iter_mut().find(|c| c.name == FOLDER);
        for tracker in folder.into_iter().flat_map(|f| &mut f.children) {
            let attrs = &mut tracker.spec.attrs;
            let Some(Value::Int(n)) = attrs.remove(TARGET_EFFECT).and_then(|a| a.value) else {
                continue;
            };
            let target = attrs.get_mut("target").and_then(|a| a.value.as_mut());
            if let Some(Value::PrimRef(p)) = target
                && let Some(effect) = effects.get(p.name()).and_then(|e| e.get(n as usize))
                && let Ok(at) = bae_model::PrimPath::new(&format!("{p}/effects/{effect}"))
            {
                *p = at;
            }
        }
    }
}

fn children<'t>(t: &'t PrimTree, group: &str) -> impl Iterator<Item = &'t PrimTree> {
    let group = t.children.iter().find(|c| c.name == group);
    group.into_iter().flat_map(|g| &g.children)
}

/// A tracker's settings as AE stores them (`mtif`, `mtpr`, `mtpd`).
/// `target`: the id of the layer its motion goes to, and the effect's number
/// and parameter for an effect's point.
pub(super) fn settings(
    t: &PrimTree,
    layer: u32,
    target: Option<(u32, Option<(u32, u32)>)>,
) -> ([u8; 40], [u8; 20], [u8; 20]) {
    let string = |k: &str| t.spec.attrs.get(k)?.value.as_ref()?.as_str();
    let flag = |k: &str, unset: bool| match t.spec.attrs.get(k).and_then(|a| a.value.as_ref()) {
        Some(Value::Bool(b)) => *b,
        _ => unset,
    };
    let word = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_be_bytes());
    let ty = string("track_type").unwrap_or("transform");
    let on = (
        flag("position", true),
        flag("rotation", false),
        flag("scale", false),
    );
    let corner = matches!(ty, "parallel" | "perspective");
    let kind = KINDS
        .iter()
        .position(|k| k.0 == ty && (corner || ty == "raw" || (k.1, k.2, k.3) == on))
        // Neither position, rotation nor scale: AE has no such tracker.
        .unwrap_or(3);
    let mut info = [0; 40];
    word(&mut info, 0, kind as u32);
    word(&mut info, 4, if corner { 3 } else { u32::MAX });
    info[8..8 + PLUG_IN.len()].copy_from_slice(PLUG_IN.as_bytes());

    let mut to = [0; 20];
    word(&mut to, 8, 0x8000_0000);
    word(&mut to, 12, u32::MAX);
    match target {
        _ if ty == "stabilize" => word(&mut to, 0, layer),
        Some((layer, effect)) if ty != "raw" => {
            word(&mut to, 0, layer);
            if let Some((effect, param)) = effect {
                word(&mut to, 4, 1);
                word(&mut to, 8, effect);
                word(&mut to, 12, param);
            }
        }
        _ => word(&mut to, 4, u32::MAX),
    }

    let mut options = OPTIONS;
    let choice = |list: &[&str], key: &str, unset: usize| {
        let at = list.iter().position(|k| Some(*k) == string(key));
        at.unwrap_or(unset) as u8
    };
    options[5] = choice(&CHANNELS, "channel", 1);
    let threshold = t.spec.attrs.get("threshold").and_then(|a| a.value.as_ref());
    let threshold = threshold.and_then(Value::as_f64).unwrap_or(80.0);
    options[11] = threshold.round().clamp(0.0, 100.0) as u8;
    options[12] = (string("enhance").unwrap_or("none") != "none").into();
    options[13] = flag("subpixel", true).into();
    options[16] = choice(&LOW_CONFIDENCE, "low_confidence", 0) + 1;
    (info, to, options)
}

/// The points AE has for a tracker, in its order: the ones its type tracks
/// (BAE keeps the others for when the type changes back), then the user's.
/// AE's Parallel Corner Pin has the fourth corner too, which BAE works out.
pub(super) fn points(t: &PrimTree) -> Vec<std::borrow::Cow<'_, PrimTree>> {
    use std::borrow::Cow;
    let string = |k: &str| t.spec.attrs.get(k)?.value.as_ref()?.as_str();
    let on = |k: &str| {
        matches!(
            t.spec.attrs.get(k).and_then(|a| a.value.as_ref()),
            Some(Value::Bool(true))
        )
    };
    let own = match string("track_type") {
        Some("parallel" | "perspective") => 4,
        Some("raw") => 1,
        _ if on("rotation") || on("scale") => 2,
        _ => 1,
    };
    let find = |name: String| t.children.iter().find(|c| c.name == name);
    let mut out: Vec<Cow<'_, PrimTree>> = (1..=own)
        .filter_map(|n| find(format!("point_{n}")).map(Cow::Borrowed))
        .collect();
    if string("track_type") == Some("parallel")
        && let [a, b, c] = out.as_slice()
        && let (Some(p), Some(q), Some(r)) = (first_center(a), first_center(b), first_center(c))
    {
        let corner = Value::Vec2([q[0] + r[0] - p[0], q[1] + r[1] - p[1]]);
        let mut fourth = c.clone().into_owned();
        fourth.name = "point_4".into();
        set(
            &mut fourth.spec,
            "name",
            Value::String("Track Point 4".into()),
        );
        for mn in [
            "ADBE MTracker Pt Feature Center",
            "ADBE MTracker Pt Attach Pt",
        ] {
            let key = names::encode_names(&[mn]);
            fourth
                .spec
                .attrs
                .insert(key.into(), AttrSpec::with_value(corner.clone()));
        }
        fourth
            .spec
            .attrs
            .remove(&names::encode_names(&["ADBE MTracker Pt Confidence"]));
        out.push(Cow::Owned(fourth));
    }
    let number = |c: &PrimTree| c.name.strip_prefix("custom_point_")?.parse::<u32>().ok();
    let mut custom: Vec<_> = t
        .children
        .iter()
        .filter_map(|c| Some((number(c)?, c)))
        .collect();
    custom.cold_sort_by_key(|(n, _)| *n);
    out.extend(custom.into_iter().map(|(_, c)| Cow::Borrowed(c)));
    out
}
