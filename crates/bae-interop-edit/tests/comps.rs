//! Sequences as comps: where the layers are, what moves and what is said not
//! to have come over, after the import made BAE's attributes of it.

mod common;

use bae_interop_edit::{Choice, read_bytes, to_comps};
use bae_model::{FrameRate, Interpolation, PrimPath, Time, Value};
use common::{Item, Made, import_as, linear, mask_path, number, project};

fn import(xml: &str) -> Made {
    import_as(xml.as_bytes(), "/nowhere/edit.prproj", Choice::default())
}

impl Made {
    fn layers(&self, comp: &str) -> Vec<PrimPath> {
        let comp = PrimPath::new(comp).unwrap();
        self.stage.children(&comp.child("layers").unwrap())
    }

    fn value(&self, prim: &PrimPath, attr: &str) -> Option<Value> {
        self.stage.prim(prim)?.value(attr).cloned()
    }

    fn time(&self, prim: &PrimPath, attr: &str) -> f64 {
        match self.value(prim, attr) {
            Some(Value::Time(t)) => t.as_seconds(),
            None => 0.0,
            other => panic!("{attr}: {other:?}"),
        }
    }

    /// Start, in, out and stretch.
    fn timing(&self, layer: &PrimPath) -> [f64; 4] {
        let stretch = self.value(layer, "stretch").and_then(|v| v.as_f64());
        let [a, b, c] = ["start_time", "in_point", "out_point"].map(|a| self.time(layer, a));
        [a, b, c, stretch.unwrap_or(100.0)].map(|v| (v * 1e6).round() / 1e6)
    }

    /// Keys in the comp's time.
    fn keys(&self, layer: &PrimPath, attr: &str) -> Vec<(f64, Value)> {
        let [start, _, _, stretch] = self.timing(layer);
        let view = self.stage.prim(layer).unwrap();
        let keys = view.attr(attr).into_iter().flat_map(|a| &a.keyframes);
        let comp = |t: Time| ((start + t.as_seconds() * stretch / 100.0) * 1e4).round() / 1e4;
        let mut keys: Vec<_> = keys.map(|(t, k)| (comp(*t), k.value.clone())).collect();
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        keys
    }

    fn numbers(&self, layer: &PrimPath, attr: &str) -> Vec<(f64, f64)> {
        let round = |v: Value| (v.as_f64().unwrap() * 1e3).round() / 1e3;
        self.keys(layer, attr)
            .into_iter()
            .map(|(t, v)| (t, round(v)))
            .collect()
    }

    fn said(&self, what: &str) -> bool {
        self.report.entries.iter().any(|e| e.what == what)
    }
}

#[test]
fn layers_are_where_the_clips_are() {
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        let still = p.media_of("s.png", "/footage/s.png", (640, 480), None, "");
        p.video(&[
            Item::clip(a, 0.0, 2.0, 1.0),
            Item::clip(a, 2.0, 3.0, 2.0).speed(2.0),
            Item::clip(a, 3.0, 5.0, 0.0).reversed(),
        ]);
        p.video(&[Item::clip(still, 1.0, 4.0, 3600.0)]);
        p.audio(&[Item::clip(a, 0.0, 2.0, 1.0)]);
    }));
    let layers = m.layers("/Edit");
    let timing: Vec<_> = layers.iter().map(|l| m.timing(l)).collect();
    let frame = 1.0 / 30.0;
    assert_eq!(
        timing,
        [
            // The still, on the upper track, starts with its clip.
            [1.0, 1.0, 4.0, 100.0],
            // Backwards, from the end of its ten seconds, where Premiere counts
            // its in point from: the last frame of them comes first.
            [((13.0 - frame) * 1e6f64).round() / 1e6, 3.0, 5.0, -100.0],
            [1.0, 2.0, 3.0, 50.0],
            [-1.0, 0.0, 2.0, 100.0],
            // The sound, below.
            [-1.0, 0.0, 2.0, 100.0],
        ]
    );
    let on = |a: &str| -> Vec<bool> {
        let on = |l: &PrimPath| m.value(l, a).and_then(|v| v.as_bool()).unwrap_or(true);
        layers.iter().map(on).collect()
    };
    assert_eq!(on("enabled"), [true, true, true, true, false]);
    assert_eq!(on("audio_enabled"), [false, false, false, false, true]);
    let comp = PrimPath::new("/Edit").unwrap();
    assert_eq!(m.time(&comp, "duration"), 5.0);
    assert_eq!(
        m.value(&comp, "frame_rate"),
        Some(Value::FrameRate(FrameRate::FPS_30))
    );
}

#[test]
fn hidden_tracks_and_disabled_clips() {
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[
            Item::clip(a, 0.0, 2.0, 0.0),
            Item::clip(a, 2.0, 4.0, 0.0).muted(),
        ]);
        p.hidden_video(&[Item::clip(a, 0.0, 1.0, 0.0)]);
        p.muted_audio(&[Item::clip(a, 0.0, 1.0, 0.0)]);
    }));
    let layers = m.layers("/Edit");
    let on = |l: &PrimPath, a: &str| m.value(l, a).and_then(|v| v.as_bool()).unwrap_or(true);
    let shown: Vec<bool> = layers.iter().map(|l| on(l, "enabled")).collect();
    assert_eq!(shown, [false, false, true, false]);
    assert!(!on(&layers[3], "audio_enabled"));
}

const FLOAT: &str = "VideoComponentParam";
const POINT: &str = "PointComponentParam";

#[test]
fn motion_and_opacity() {
    let point =
        "<StartKeyframe>-91445760000000000,0.25:0.5,0,0,0,0,0,0,5,4,0,0,0,0</StartKeyframe>";
    let scale = linear(&[(1.0, 100.0), (2.0, 200.0)]);
    let m = import(&project(|p| {
        let a = p.media_of("a.mp4", "/footage/a.mp4", (1280, 720), Some(10.0), "");
        p.video(&[Item::clip(a, 0.0, 4.0, 1.0)
            .intrinsic(
                "AE.ADBE Opacity",
                &[
                    (1, FLOAT, &number(50.0)),
                    (
                        2,
                        "VideoComponentParam 6e02e8bb-2569-46b2-8ab1-4ab11c43e9c8",
                        &number(22.0),
                    ),
                ],
            )
            .intrinsic(
                "AE.ADBE Motion",
                &[
                    (1, POINT, point),
                    (2, FLOAT, &scale),
                    (
                        4,
                        FLOAT,
                        "<StartKeyframe>-91445760000000000,true,0,0,0,0,0,0</StartKeyframe>",
                    ),
                    (5, FLOAT, &number(30.0)),
                    (8, FLOAT, &number(10.0)),
                ],
            )]);
        // Fitted: 1280 × 720 in 1920 × 1080 is one and a half as large.
        p.video(&[Item::clip(a, 0.0, 1.0, 0.0).scaled_to_frame()]);
    }));
    let [fitted, layer] = &m.layers("/Edit")[..] else {
        panic!();
    };
    let value = |a: &str| m.value(layer, a);
    assert_eq!(
        value("transform:position"),
        Some(Value::Vec3([480.0, 540.0, 0.0]))
    );
    assert_eq!(
        value("transform:anchor_point"),
        Some(Value::Vec3([640.0, 360.0, 0.0]))
    );
    assert_eq!(value("transform:rotation"), Some(Value::Float(30.0)));
    assert_eq!(value("transform:opacity"), Some(Value::Float(50.0)));
    assert_eq!(value("blend_mode"), Some(Value::Enum("screen".into())));
    // The clip shows its source from 1 s on: the keys are at its start and a second later.
    assert_eq!(
        m.keys(layer, "transform:scale"),
        [
            (0.0, Value::Vec3([100.0, 100.0, 100.0])),
            (1.0, Value::Vec3([200.0, 200.0, 100.0])),
        ]
    );
    let mask = m.stage.children(&layer.child("masks").unwrap())[0].clone();
    let Some(Value::Bezier(path)) = m.value(&mask, "path") else {
        panic!("no crop");
    };
    assert_eq!(path.vertices[0], [128.0, 0.0]);
    assert_eq!(path.vertices[2], [1280.0, 720.0]);
    let scale = m.value(fitted, "transform:scale");
    assert_eq!(scale, Some(Value::Vec3([150.0, 150.0, 100.0])));
    assert!(
        m.report.entries.iter().all(|e| e.what.contains("mp4")),
        "{:?}",
        m.report.entries
    );
}

/// Some clips of a sequence: from the first of them on, with the dissolve
/// between two of them and not the one to a clip that stays behind.
#[test]
fn clips_that_are_selected() {
    use bae_interop_edit::{ClipKind, ClipPlace};
    let text = project(|p| {
        let a = p.media("shot 1.mp4", 20.0);
        let dissolve = |at: f64| {
            let name = "AE.ADBE Cross Dissolve New";
            Item::transition(name, "Cross Dissolve", at - 0.5, at + 0.5, true, true)
        };
        p.video(&[
            Item::clip(a, 0.0, 4.0, 2.0),
            dissolve(4.0),
            Item::clip(a, 4.0, 6.0, 5.0),
            dissolve(6.0),
            Item::clip(a, 6.0, 9.0, 8.0),
        ]);
        p.audio(&[Item::clip(a, 0.0, 9.0, 0.0)]);
    });
    let mut t = read_bytes(text.as_bytes()).unwrap();
    let place = |kind, seconds: i64| ClipPlace {
        kind,
        track: 0,
        start: (seconds * 254_016_000_000).to_string(),
    };
    let both = [place(ClipKind::Video, 4), place(ClipKind::Video, 6)];
    assert_eq!(t.clone().keep(0, &[place(ClipKind::Video, 5)]), 0);
    t.sequences[0].video[0].clips[1].name = "shot 1.mp4".into();
    assert_eq!(t.keep(0, &both), 2);
    let s = &t.sequences[0];
    assert_eq!(s.name, "shot 1");
    let at = |t: Time| t.as_seconds();
    let clips: Vec<_> = s
        .clips()
        .map(|c| (at(c.start), at(c.end), at(c.source_in)))
        .collect();
    assert_eq!(clips, [(0.0, 2.0, 5.0), (2.0, 5.0, 8.0)]);
    let between: Vec<_> = s.video[0].transitions.iter().map(|x| at(x.start)).collect();
    assert_eq!(between, [1.5]);
    assert!(s.audio.iter().all(|t| t.clips.is_empty()));
}

/// The speeds of a point are of its fractions: 0.4 a second is 768 pixels
/// across this frame and 432 down it. (Premiere's own keys say so: the speed
/// of evenly spaced ones is the difference of their fractions.)
#[test]
fn speeds_of_a_moving_point() {
    let second = 254_016_000_000i64;
    let key = |t: i64, at: &str, tangents: &str| {
        format!("{},{at},5,0,0.4,0.3,0.4,0.3,5,2,{tangents};", t * second)
    };
    let keys = [
        key(0, "0.5:0.5", "0,0,0,0"),
        key(1, "0.9:0.5", "0,0,0,0"),
        key(2, "0.9:0.1", "0,0,0,0"),
        // Leaves to the right, wherever it goes.
        key(3, "0.5:0.5", "0,0.1,0.1,0"),
        key(4, "0.5:0.9", "0,0,0,0"),
    ];
    let point = format!(
        "<StartKeyframe>-91445760000000000,0.5:0.5,0,0,0,0,0,0,5,4,0,0,0,0</StartKeyframe>\
         <IsTimeVarying>true</IsTimeVarying><Keyframes>{}</Keyframes>",
        keys.concat()
    );
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[Item::clip(a, 0.0, 5.0, 0.0).intrinsic("AE.ADBE Motion", &[(1, POINT, &point)])]);
    }));
    let layer = &m.layers("/Edit")[0];
    let view = m.stage.prim(layer).unwrap();
    let keys = &view.attr("transform:position").unwrap().keyframes;
    let speeds: Vec<[i64; 2]> = keys
        .values()
        .map(|k| [&k.ease_in, &k.ease_out].map(|e| e[0].speed.round() as i64))
        .collect();
    assert_eq!(speeds[0][1], 768);
    assert_eq!(speeds[1], [768, 432]);
    assert_eq!(speeds[2][0], 432);
    assert_eq!(speeds[3], [432, 768]);
}

const ARBITRARY: &str = "ArbVideoComponentParam";

#[test]
fn masks_of_the_opacity() {
    let square = [[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]];
    let path = mask_path(&square);
    let wide = mask_path(&square.map(|[x, y]| [if x > 0.5 { 1.0 } else { x }, y]));
    let start = format!("<StartKeyframeValue Encoding=\"base64\">{path}</StartKeyframeValue>");
    let second = 254_016_000_000i64;
    let keys = format!("<Keyframes>0,{path};{second},{wide};</Keyframes>");
    let point = |x: f64| {
        format!("<StartKeyframe>-91445760000000000,{x}:0.5,0,0,0,0,0,0,5,4,0,0,0,0</StartKeyframe>")
    };
    let inverted = "<StartKeyframe>-91445760000000000,true,0,0,0,0,0,0</StartKeyframe>";
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[Item::clip(a, 0.0, 4.0, 0.0)
            .intrinsic("AE.ADBE Opacity", &[(1, FLOAT, &number(100.0))])
            .mask(&[
                (7, ARBITRARY, &start),
                // Moved a tenth of the picture to the right.
                (9, POINT, &point(0.6)),
                (10, POINT, &point(0.5)),
                (14, FLOAT, &number(30.0)),
                (15, FLOAT, &number(50.0)),
                (17, FLOAT, inverted),
            ])
            .mask(&[(7, ARBITRARY, &keys)])]);
    }));
    let layer = &m.layers("/Edit")[0];
    let masks = m.stage.children(&layer.child("masks").unwrap());
    let value = |i: usize, a: &str| m.value(&masks[i], a);
    let corner = |v: Option<Value>, i: usize| match v {
        Some(Value::Bezier(p)) => p.vertices[i].map(f64::round),
        other => panic!("{other:?}"),
    };
    assert_eq!(corner(value(0, "path"), 0), [672.0, 270.0]);
    assert_eq!(value(0, "feather"), Some(Value::Vec2([30.0, 30.0])));
    assert_eq!(value(0, "opacity"), Some(Value::Float(50.0)));
    assert_eq!(value(0, "inverted"), Some(Value::Bool(true)));
    let keys = m.keys(&masks[1], "path");
    assert_eq!((keys.len(), keys[1].0), (2, 1.0));
    assert_eq!(corner(Some(keys[1].1.clone()), 1), [1920.0, 270.0]);
}

#[test]
fn a_track_matte_key_is_a_track_matte() {
    let choice = "VideoComponentParam 6e02e8bb-2569-46b2-8ab1-4ab11c43e9c8";
    let reverse = "<StartKeyframe>-91445760000000000,true,0,0,0,0,0,0</StartKeyframe>";
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        let key = |track: f64| {
            let params = [
                (1, choice, &*number(track)),
                (2, choice, &*number(1.0)),
                (3, FLOAT, reverse),
            ];
            Item::clip(a, 0.0, 2.0, 0.0).effect("AE.ADBE Legacy Key Track Matte", &params)
        };
        p.video(&[key(2.0)]);
        p.video(&[Item::clip(a, 0.0, 3.0, 0.0)]);
        // There is no fourth track.
        p.video(&[key(4.0)]);
    }));
    let [lost, matte, cut] = &m.layers("/Edit")[..] else {
        panic!();
    };
    assert_eq!(
        m.value(cut, "track_matte"),
        Some(Value::Enum("luma_inverted".into()))
    );
    assert_eq!(
        m.value(cut, "track_matte_layer"),
        Some(Value::PrimRef(matte.clone()))
    );
    assert_eq!(m.value(matte, "enabled"), Some(Value::Bool(false)));
    assert_eq!(m.value(lost, "track_matte"), None);
    assert!(m.said("Track Matte Key"));
}

/// Buttons and group titles are among an effect's parameters in the file;
/// they hold no value.
#[test]
fn effects_get_the_parameters_bae_has() {
    use bae_model::effect::{EffectDef, EffectParamDef, ParamKind};
    let xml = project(|p| {
        let a = p.media("a.mp4", 10.0);
        let off = "<StartKeyframe>-91445760000000000,false,0,0,0,0,0,0</StartKeyframe>";
        let params = [(1, FLOAT, &*number(60.0)), (2, FLOAT, off), (3, FLOAT, off)];
        p.video(&[Item::clip(a, 0.0, 1.0, 0.0).effect("AE.ADBE Tint", &params)]);
    });
    let timeline = read_bytes(xml.as_bytes()).unwrap();
    let param = |id: u32, kind: ParamKind| EffectParamDef {
        id,
        name: String::new(),
        match_name: None,
        kind,
        default: None,
        flags: Default::default(),
    };
    let json = serde_json::json!({ "match_name": "ADBE Tint", "name": "Tint", "params": [] });
    let mut def: EffectDef = serde_json::from_value(json).unwrap();
    def.params = vec![param(1, ParamKind::Angle), param(2, ParamKind::Button)];
    let known = |m: &str| (m == "ADBE Tint").then(|| def.clone());
    let doc = to_comps(&timeline, "x".as_ref(), &Choice::default(), &known);
    let layer = &doc.root("comps").unwrap().children[0].children[0].children[0];
    let effect = &layer.children[0].children[0];
    let own = effect.spec.attrs.keys().filter(|k| k.starts_with("param:"));
    let own: Vec<&str> = own.map(|k| &**k).collect();
    assert_eq!(own, ["param:0001"]);
}

const DISSOLVE: &str = "AE.ADBE Cross Dissolve New";

#[test]
fn a_cross_dissolve_is_the_next_clip_coming_in() {
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        let b = p.media("b.mp4", 10.0);
        p.video(&[
            Item::clip(a, 0.0, 2.0, 0.0),
            Item::clip(b, 2.0, 4.0, 1.0),
            Item::transition(DISSOLVE, "Cross Dissolve", 1.5, 2.5, true, true),
            Item::transition(DISSOLVE, "Cross Dissolve", 3.0, 4.0, true, false),
        ]);
        p.audio(&[
            Item::clip(a, 0.0, 2.0, 0.0),
            Item::clip(b, 2.0, 4.0, 1.0),
            Item::transition("Constant Gain", "Constant Gain", 1.5, 2.5, true, true),
        ]);
    }));
    let layers = m.layers("/Edit");
    // Above the one that goes, over the length of the transition.
    assert_eq!(m.timing(&layers[0]), [1.0, 1.5, 4.0, 100.0]);
    assert_eq!(m.timing(&layers[1]), [0.0, 0.0, 2.5, 100.0]);
    // In at its start and out at its end: two dissolves, straight lines both.
    let opacity = m.numbers(&layers[0], "transform:opacity");
    let at = |t: f64| opacity.iter().find(|k| k.0 == t).map(|k| k.1);
    assert_eq!(
        [1.5, 2.5, 3.0, 4.0].map(at),
        [0.0, 100.0, 100.0, 0.0].map(Some)
    );
    assert!(m.numbers(&layers[1], "transform:opacity").is_empty());
    // The sound: half as loud (−6 dB) in the middle.
    let level = |l: &PrimPath, t: f64| {
        let keys = m.keys(l, "audio:levels");
        match keys.iter().find(|k| k.0 == t).map(|k| &k.1) {
            Some(Value::Vec2([l, r])) if l == r => *l,
            other => panic!("{other:?} in {keys:?}"),
        }
    };
    for l in &layers[2..4] {
        assert!((level(l, 2.0) + 6.02).abs() < 0.01);
    }
    assert!(level(&layers[2], 1.5).abs() < 1e-6 && level(&layers[2], 2.5) <= -60.0);
    assert!(level(&layers[3], 1.5) <= -60.0 && level(&layers[3], 2.5).abs() < 1e-6);
}

#[test]
fn clips_with_transparency_dissolve_in_a_comp_of_their_own() {
    let m = import(&project(|p| {
        let a = p.media_of("a.png", "/footage/a.png", (640, 480), None, "");
        let b = p.media_of("b.png", "/footage/b.png", (640, 480), None, "");
        let c = p.media("c.mp4", 10.0);
        p.video(&[Item::clip(c, 0.0, 4.0, 0.0)]);
        p.video(&[
            Item::clip(a, 0.0, 2.0, 0.0),
            Item::clip(b, 2.0, 4.0, 0.0),
            Item::transition(DISSOLVE, "Cross Dissolve", 1.5, 2.5, true, true),
        ]);
    }));
    let layers = m.layers("/Edit");
    assert_eq!(layers.len(), 2);
    let Some(Value::PrimRef(inner)) = m.value(&layers[0], "source") else {
        panic!("not a pre-comp");
    };
    assert_eq!(m.timing(&layers[0]), [0.0, 0.0, 4.0, 100.0]);
    let [comes, goes] = &m.layers(inner.as_str())[..] else {
        panic!();
    };
    // The two add up: one is as much there as the other is not.
    assert_eq!(
        m.value(comes, "blend_mode"),
        Some(Value::Enum("alpha_add".into()))
    );
    assert_eq!(
        m.numbers(comes, "transform:opacity"),
        [(1.5, 0.0), (2.5, 100.0)]
    );
    assert_eq!(
        m.numbers(goes, "transform:opacity"),
        [(1.5, 100.0), (2.5, 0.0)]
    );
}

#[test]
fn a_dissolve_multiplies_the_opacity_a_clip_has() {
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[
            Item::clip(a, 0.0, 4.0, 0.0).intrinsic("AE.ADBE Opacity", &[(1, FLOAT, &number(50.0))]),
            Item::transition(DISSOLVE, "Cross Dissolve", 0.0, 1.0, false, true),
        ]);
        p.video(&[
            Item::clip(a, 0.0, 4.0, 0.0).intrinsic(
                "AE.ADBE Opacity",
                &[(1, FLOAT, &linear(&[(0.0, 100.0), (2.0, 0.0)]))],
            ),
            Item::transition(DISSOLVE, "Cross Dissolve", 0.0, 1.0, false, true),
        ]);
    }));
    let [keyed, still] = &m.layers("/Edit")[..] else {
        panic!();
    };
    assert_eq!(
        m.numbers(still, "transform:opacity"),
        [(0.0, 0.0), (1.0, 50.0)]
    );
    // Both move: a key a frame while they do. Half way in, and a quarter gone.
    let both = m.numbers(keyed, "transform:opacity");
    let at = |t: f64| both.iter().find(|k| k.0 == t).map(|k| k.1);
    assert_eq!(
        (at(0.5), at(1.0), at(2.0)),
        (Some(37.5), Some(50.0), Some(0.0))
    );
    assert_eq!(both.len(), 61);
}

#[test]
fn a_dip_to_black_is_a_solid_above() {
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[
            Item::clip(a, 0.0, 2.0, 0.0),
            Item::clip(a, 2.0, 4.0, 1.0),
            Item::transition("ADBE Dip To Black", "Dip to Black", 1.5, 2.5, true, true),
            Item::transition("ADBE Dip To Black", "Dip to Black", 3.0, 4.0, true, false),
        ]);
    }));
    let layers = m.layers("/Edit");
    let opacity = |i: usize| m.numbers(&layers[i], "transform:opacity");
    assert_eq!(m.timing(&layers[0]), [0.0, 3.0, 4.0, 100.0]);
    assert_eq!(opacity(0), [(3.0, 0.0), (4.0, 100.0), (5.0, 0.0)]);
    assert_eq!(opacity(1), [(1.5, 0.0), (2.0, 100.0), (2.5, 0.0)]);
    assert_eq!(
        (m.timing(&layers[2])[1], m.timing(&layers[3])[2]),
        (2.0, 2.0)
    );
}

#[test]
fn a_transition_bae_does_not_have_is_said_and_marked() {
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[
            Item::clip(a, 0.0, 2.0, 0.0),
            Item::clip(a, 2.0, 4.0, 1.0),
            Item::transition("ADBE Push", "Push", 1.5, 2.5, true, true),
        ]);
    }));
    assert!(m.said("Push"));
    let layers = m.layers("/Edit");
    assert_eq!(m.timing(&layers[0])[1], 2.0);
    let marker = m.stage.children(&layers[0].child("markers").unwrap())[0].clone();
    assert_eq!(
        m.value(&marker, "comment"),
        Some(Value::String("Push".into()))
    );
    assert_eq!(m.time(&marker, "duration"), 1.0);
}

#[test]
fn a_transition_past_the_end_of_the_media_holds_its_last_frame() {
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 2.0);
        let b = p.media("b.mp4", 10.0);
        p.video(&[
            Item::clip(a, 0.0, 2.0, 0.0),
            Item::clip(b, 2.0, 4.0, 0.0),
            Item::transition(DISSOLVE, "Cross Dissolve", 1.5, 2.5, true, true),
        ]);
    }));
    let layers = m.layers("/Edit");
    let frame = 1.0 / 30.0;
    let remap = |l: &PrimPath| -> Vec<(f64, f64)> {
        let seconds = |v: Value| match v {
            Value::Time(t) => (t.as_seconds() * 1e4).round() / 1e4,
            other => panic!("{other:?}"),
        };
        m.keys(l, "time_remap")
            .into_iter()
            .map(|(t, v)| (t, seconds(v)))
            .collect()
    };
    let last = ((2.0 - frame) * 1e4f64).round() / 1e4;
    assert_eq!(remap(&layers[1]), [(0.0, 0.0), (last, last)]);
    // And the next one its first.
    let end = m.numbers(&layers[0], "transform:opacity");
    assert_eq!(end, [(1.5, 0.0), (2.5, 100.0)]);
    assert_eq!(remap(&layers[0]), [(2.0, 0.0), (4.0, 2.0)]);
}

#[test]
fn time_remapping_with_a_change_of_speed() {
    let m = import(&project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[Item::clip(a, 1.0, 4.0, 0.0).remap(&[
            (0.0, 0.0, 6),
            (1.0, 1.0, 7),
            (2.0, 2.5, 8),
            (3.0, 4.5, 6),
        ])]);
    }));
    let layer = m.layers("/Edit")[0].clone();
    let view = m.stage.prim(&layer).unwrap();
    let keys: Vec<_> = view.attr("time_remap").unwrap().keyframes.iter().collect();
    let at: Vec<f64> = keys.iter().map(|(t, _)| t.as_seconds()).collect();
    assert_eq!(at, [0.0, 1.0, 2.0, 3.0]);
    // From one second a second to two, evenly.
    let (from, to) = (&keys[1].1, &keys[2].1);
    assert_eq!(
        (from.interp_in, from.interp_out),
        (Interpolation::Linear, Interpolation::Bezier)
    );
    assert!((from.ease_out[0].speed - 1.0).abs() < 1e-6);
    assert!((to.ease_in[0].speed - 2.0).abs() < 1e-6);
}

#[test]
fn only_the_sequences_asked_for_and_what_they_show() {
    const KINDS: &[u8] = include_bytes!("data/ae_main.prproj");
    let t = read_bytes(KINDS).unwrap();
    let index = |name: &str| t.sequences.iter().position(|s| s.name == name).unwrap();
    let choose = |name: &str, audio: bool| {
        let choice = Choice {
            sequences: Some(vec![index(name)]),
            audio,
            ..Choice::default()
        };
        import_as(KINDS, "/nowhere/x.prproj", choice)
    };
    assert_eq!(choose("Inner", true).report.comps.len(), 1);
    assert_eq!(choose("Main", true).report.comps.len(), 2);
    let silent = choose("Main", false);
    assert_eq!(silent.layers("/Main").len(), 8);
}

#[test]
fn a_linked_after_effects_comp_comes_from_its_project() {
    let folder = tempfile::tempdir().unwrap();
    // The project next to the timeline, as when both moved to another computer.
    let aep = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../bae-interop-ae/tests/aep/auto_orient.aep.gz"
    );
    let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(aep).unwrap());
    let mut unpacked = std::fs::File::create(folder.path().join("title.aep")).unwrap();
    std::io::copy(&mut packed, &mut unpacked).unwrap();
    let own = bae_interop_ae::read_project(&folder.path().join("title.aep")).unwrap();
    let comp = own.root("comps").unwrap().children[0].spec.attrs["name"]
        .value
        .clone();
    let name = comp.unwrap().as_str().unwrap().to_owned();
    let xml = |path: &str, comp: &str| {
        project(|p| {
            let linked = p.ae_comp(path, comp, 1);
            p.video(&[Item::clip(linked, 0.0, 2.0, 1.0)]);
        })
    };
    let file = folder.path().join("edit.prproj");
    let file = file.to_str().unwrap();
    let m = import_as(
        xml("C:/work/title.aep", &name).as_bytes(),
        file,
        Choice::default(),
    );
    let layer = &m.layers("/Edit")[0];
    assert_eq!(m.value(layer, "kind"), Some(Value::Enum("pre_comp".into())));
    assert_eq!(m.timing(layer), [-1.0, 0.0, 2.0, 100.0]);
    let Some(Value::PrimRef(inner)) = m.value(layer, "source") else {
        panic!();
    };
    assert_eq!(m.value(&inner, "name"), Some(Value::String(name.clone())));
    assert!(!m.layers(inner.as_str()).is_empty());
    // Not there: a placeholder, and a line that says so.
    let gone = import_as(
        xml("C:/work/other.aep", &name).as_bytes(),
        file,
        Choice::default(),
    );
    assert!(gone.said("C:/work/other.aep"));
}

/// A thousand clips, each with keys, a tenth with dissolves: well under the
/// second a sequence like that may take (this is without optimization).
#[test]
fn a_thousand_clips() {
    let xml = project(|p| {
        let sources: Vec<_> = (0..50)
            .map(|i| p.media(&format!("{i}.mp4"), 600.0))
            .collect();
        let keys = linear(&[(0.0, 100.0), (600.0, 150.0)]);
        for track in 0..4 {
            let mut items = Vec::new();
            for i in 0..250 {
                let at = f64::from(i) * 2.0;
                let source = sources[(i as usize * 7 + track) % 50];
                let motion = [(2, FLOAT, keys.as_str())];
                let clip = Item::clip(source, at, at + 2.0, 10.0);
                items.push(clip.intrinsic("AE.ADBE Motion", &motion));
                if i % 10 == 9 && i < 249 {
                    let (from, to) = (at + 1.5, at + 2.5);
                    let t = Item::transition(DISSOLVE, "Cross Dissolve", from, to, true, true);
                    items.push(t);
                }
            }
            p.video(&items);
        }
    });
    let start = std::time::Instant::now();
    let m = import(&xml);
    let took = start.elapsed();
    assert_eq!(m.report.counts.layers, 1000);
    eprintln!("1000 clips in {took:?}");
    assert!(took.as_secs() < 5, "{took:?}");
}
