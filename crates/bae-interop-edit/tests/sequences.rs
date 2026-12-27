//! Sequences as sequences (`docs/spec/pr/edit-model.md`): what a clip shows at
//! a time is what the file says, its keys are the file's, and what BAE cannot
//! draw yet is in its place and named.

mod common;

use bae_edit::Timeline;
use bae_edit::query::TrackKind;
use bae_interop_edit::{Choice, Make};
use bae_model::{FrameRate, PrimPath, PrimType, Time, Value};
use common::{Item, Made, import_as, linear, mask_path, number, project};

fn import(bytes: &[u8]) -> Made {
    let choice = Choice {
        make: Make::Sequences,
        ..Choice::default()
    };
    import_as(bytes, "/nowhere/edit.prproj", choice)
}

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

impl Made {
    fn read(&self, sequence: &str) -> Timeline {
        Timeline::read(&self.stage, &p(sequence)).unwrap()
    }

    fn value(&self, prim: &str, attr: &str) -> Option<Value> {
        self.stage.prim(&p(prim))?.value(attr).cloned()
    }

    fn number(&self, prim: &str, attr: &str) -> f64 {
        self.value(prim, attr).and_then(|v| v.as_f64()).unwrap()
    }

    fn word(&self, prim: &str, attr: &str) -> String {
        let v = self.value(prim, attr);
        v.as_ref().and_then(Value::as_str).unwrap().to_owned()
    }

    fn keys(&self, prim: &str, attr: &str) -> Vec<(f64, Value)> {
        let prim = p(prim);
        let view = self.stage.prim(&prim).unwrap();
        let keys = &view.attr(attr).unwrap().keyframes;
        let keys = keys.iter().map(|(t, k)| (t.as_seconds(), k.value.clone()));
        keys.collect()
    }

    fn said(&self, what: &str) -> bool {
        self.report.entries.iter().any(|e| e.what == what)
    }
}

/// `V1: start-end@what it shows first`, seconds; ×: another speed, <: backwards.
fn picture(t: &Timeline) -> Vec<String> {
    let round = |t: Time| (t.as_seconds() * 100.0).round() / 100.0;
    let clip = |c: &bae_edit::query::Clip| {
        let place = &c.place;
        let mut out = format!("{}-{}", round(place.start()), round(place.end()));
        out += &format!("@{}", round(place.clip_time(place.start())));
        if place.speed != 100.0 {
            out += &format!("×{}", place.speed);
        }
        if place.reverse {
            out.push('<');
        }
        out
    };
    let track = |t: &bae_edit::Track| {
        let kind = if t.info.kind == TrackKind::Video {
            'V'
        } else {
            'A'
        };
        let clips: Vec<_> = t.clips().iter().map(clip).collect();
        format!("{kind}{}: {}", t.info.number, clips.join(" "))
    };
    t.tracks.iter().map(track).collect()
}

#[test]
fn clips_are_where_they_were() {
    let xml = project(|p| {
        let a = p.media("a.mp4", 10.0);
        let still = p.media_of("s.png", "/footage/s.png", (640, 480), None, "");
        p.video(&[
            Item::clip(a, 0.0, 2.0, 1.0),
            Item::clip(a, 2.0, 3.0, 2.0).speed(2.0),
            // (1 s from the end of the ten.)
            Item::clip(a, 3.0, 5.0, 1.0).reversed(),
        ]);
        p.hidden_video(&[Item::clip(still, 1.0, 4.0, 3600.0).muted()]);
        p.muted_audio(&[Item::clip(a, 0.0, 2.0, 1.0)]);
        p.sequence_settings = "<Node><Properties><MZ.InPoint>-101606400000000000</MZ.InPoint>\
             <MZ.OutPoint>508032000000</MZ.OutPoint><MZ.WorkInPoint>0</MZ.WorkInPoint>\
             <MZ.WorkOutPoint>15239249625600</MZ.WorkOutPoint></Properties></Node>"
            .into();
    });
    let m = import(xml.as_bytes());
    assert_eq!(m.report.sequences, [p("/Edit")]);
    assert!(m.report.comps.is_empty());
    let t = m.read("/Edit");
    let s = &t.sequence;
    assert_eq!((s.name.as_str(), s.size), ("Edit", [1920, 1080]));
    assert_eq!(s.frame_rate, FrameRate::FPS_30);
    assert_eq!((s.audio_sample_rate, s.mark_in), (48_000, None));
    assert_eq!(s.mark_out, Some(Time::from_seconds(2.0)));
    // All of it is what a work area says that ends behind it.
    assert_eq!((s.work_in, s.work_out), (None, None));
    assert_eq!(
        picture(&t),
        ["V1: 0-2@1 2-3@2×200 3-5@8.97<", "V2: 1-4@3600", "A1: 0-2@1"]
    );
    let [v1, v2, a1] = &t.tracks[..] else {
        panic!()
    };
    assert!(v1.info.enabled && !v2.info.enabled && a1.info.muted);
    assert!(!v2.clips()[0].enabled);
    // The same frame Premiere shows, forwards and backwards.
    let frame = |at: f64| {
        let shown = t.frame_at(Time::from_seconds(at));
        let own = shown.video[0].clip_time;
        bae_edit::source_frame(own, FrameRate::FPS_30)
    };
    assert_eq!([0.0, 1.0, 2.5, 3.0, 4.0].map(frame), [30, 60, 90, 269, 239]);
}

/// Keys, Motion and masks stay as the file has them: in the source's time,
/// points in pixels, no key added or moved.
#[test]
fn what_a_clip_has() {
    let square = mask_path(&[[0.0, 0.0], [0.5, 0.0], [0.5, 1.0]]);
    let square = format!("<StartKeyframeValue Encoding=\"base64\">{square}</StartKeyframeValue>");
    let m = import(
        project(|p| {
            let a = p.media("a.mp4", 10.0);
            let opacity = linear(&[(1.0, 0.0), (3.0, 100.0)]);
            let point = "<StartKeyframe>0,0.25:0.5,0,0,0,0,0,0</StartKeyframe>";
            let clip = Item::clip(a, 0.0, 2.0, 1.0)
                .speed(2.0)
                .intrinsic(
                    "AE.ADBE Motion",
                    &[
                        (1, "PointComponentParam", point),
                        (2, "VideoComponentParam", &number(50.0)),
                        (3, "VideoComponentParam", &number(80.0)),
                        (
                            4,
                            "VideoComponentParam",
                            "<StartKeyframe>0,false</StartKeyframe>",
                        ),
                        (5, "VideoComponentParam", &number(30.0)),
                    ],
                )
                .intrinsic(
                    "AE.ADBE Opacity",
                    &[
                        (1, "VideoComponentParam", &opacity),
                        (2, "VideoComponentParam", &number(6.0)),
                    ],
                )
                .mask(&[(7, "ArbVideoComponentParam", &square)])
                .effect(
                    "AE.ADBE Gaussian Blur 2",
                    &[(1, "VideoComponentParam", &number(12.0))],
                )
                .effect(
                    "AE.ADBE Motion Blur",
                    &[(2, "VideoComponentParam", &number(40.0))],
                )
                .scaled_to_frame();
            p.video(&[clip]);
        })
        .as_bytes(),
    );
    let t = m.read("/Edit");
    let clip = t.tracks[0].clips()[0].path.to_string();
    assert_eq!(
        m.value(&clip, "transform:position"),
        Some(Value::Vec2([480.0, 540.0]))
    );
    assert_eq!(
        m.value(&clip, "transform:scale"),
        Some(Value::Vec2([80.0, 50.0]))
    );
    assert_eq!(
        m.value(&clip, "transform:uniform_scale"),
        Some(Value::Bool(false))
    );
    assert_eq!(m.number(&clip, "transform:rotation"), 30.0);
    assert_eq!(
        m.keys(&clip, "transform:opacity"),
        [(1.0, Value::Float(0.0)), (3.0, Value::Float(100.0))]
    );
    assert_eq!(m.word(&clip, "fit"), "scale_to_frame");
    assert_ne!(m.word(&clip, "blend_mode"), "normal");
    let mask = format!("{clip}/masks/mask_1");
    let Some(Value::Bezier(path)) = m.value(&mask, "path") else {
        panic!()
    };
    assert_eq!(path.vertices[2], [960.0, 1080.0]);
    let effects = m.stage.children(&p(&format!("{clip}/effects")));
    // (The file has the last one first.)
    let [older, effect] = [0, 1].map(|i| effects[i].to_string());
    assert_eq!(m.word(&effect, "match_name"), "ADBE Gaussian Blur 2");
    assert_eq!(m.number(&effect, "param:0001"), 12.0);
    // (One Premiere draws in another way than After Effects says so.)
    assert_eq!(m.word(&older, "match_name"), "AE.ADBE Motion Blur");
    assert_eq!(m.number(&older, "param:0002"), 40.0);
}

/// One side or two, where the cut is in it, and by Premiere's own name.
#[test]
fn transitions() {
    let m = import(
        project(|p| {
            let a = p.media("a.mp4", 20.0);
            let x = |name: &str, from: f64, to: f64, goes: bool, comes: bool| {
                Item::transition(name, "Shown", from, to, goes, comes)
            };
            p.video(&[
                x("AE.AE_Impact_Dissolve", 0.0, 1.0, false, true),
                Item::clip(a, 0.0, 4.0, 2.0),
                x("AE.ADBE Cross Dissolve New", 3.5, 4.2, true, true),
                Item::clip(a, 4.0, 6.0, 5.0),
                // The clip behind it takes no part.
                x("ADBE Dip To Black", 5.5, 6.0, true, false),
                Item::clip(a, 6.0, 9.0, 8.0),
                x("ADBE Unheard Of", 8.0, 9.0, true, false),
            ]);
            p.audio(&[
                x("Constant Power", 0.0, 0.5, false, true),
                Item::clip(a, 0.0, 9.0, 0.0),
            ]);
        })
        .as_bytes(),
    );
    let t = m.read("/Edit");
    let all = |track: usize| -> Vec<_> {
        let clips = t.tracks[track].clips().iter();
        let own = clips.flat_map(|c| [("in", &c.transition_in), ("out", &c.transition_out)]);
        own.filter_map(|(side, x)| {
            let x = x.as_ref()?;
            let [before, after] = [x.before, x.after].map(|t| (t.as_seconds() * 10.0).round());
            Some((side, x.match_name.as_str(), before, after, x.both))
        })
        .collect()
    };
    assert_eq!(
        all(0),
        [
            ("in", "AE_Impact_Dissolve", 0.0, 10.0, false),
            ("in", "ADBE Cross Dissolve New", 5.0, 2.0, true),
            ("out", "ADBE Dip To Black", 5.0, 0.0, false),
            ("out", "ADBE Unheard Of", 10.0, 0.0, false),
        ]
    );
    assert_eq!(all(1), [("in", "Constant Power", 0.0, 5.0, false)]);
    assert!(m.said("Shown"));
}

/// A transition that is only a part of itself, and one that runs backwards. The older ones say
/// so beside their name.
#[test]
fn parts_of_transitions() {
    let made = project(|p| {
        let a = p.media("a.mp4", 20.0);
        let x = |name, from, to| Item::transition(name, "Shown", from, to, true, true);
        p.video(&[
            Item::clip(a, 0.0, 4.0, 2.0),
            x("ADBE Band Wipe", 3.5, 4.5),
            Item::clip(a, 4.0, 6.0, 5.0),
            x("ADBE Cross Dissolve", 5.5, 6.5),
            Item::clip(a, 6.0, 9.0, 8.0),
        ]);
    });
    let name = "<MatchName>ADBE Band Wipe</MatchName>";
    let part =
        "<StartPercent>0.25</StartPercent><EndPercent>0.5</EndPercent><Reverse>true</Reverse>";
    let made = made.replacen(name, &format!("{name}{part}"), 1);
    assert!(made.contains(part));
    let m = import(made.as_bytes());
    let t = m.read("/Edit");
    let all: Vec<_> = t.tracks[0]
        .clips()
        .iter()
        .filter_map(|c| {
            let x = m.stage.prim(&c.path.child("transition_in").ok()?)?;
            // (What is usual is not written down.)
            let of = |attr: &str| x.value(attr).and_then(Value::as_f64);
            let back = x.value("reverse").and_then(Value::as_bool);
            Some((of("start_percent"), of("end_percent"), back))
        })
        .collect();
    assert_eq!(
        all,
        [(Some(25.0), Some(50.0), Some(true)), (None, None, None)]
    );
}

/// What a transition is set to, each as what it is; what BAE does not draw is named, one by one,
/// and the file's own text of it stays.
#[test]
fn settings_of_transitions() {
    const NUMBER: &str = "VideoComponentParam";
    const CHOICE: &str = "VideoComponentParam 6e02e8bb-2569-46b2-8ab1-4ab11c43e9c8";
    let key =
        |v: &str| format!("<StartKeyframe>-91445760000000000,{v},0,0,0,0,0,0</StartKeyframe>");
    let named = |v: &str, name: &str| format!("<Name>{name}</Name>{}", key(v));
    let (off, on) = (key("false"), key("true"));
    let push = [
        (2, NUMBER, key("20")),
        (3, NUMBER, key("100")),
        (5, CHOICE, key("0")),
        (6, NUMBER, key("26")),
        (38, NUMBER, named("40", "Stretch")),
        (36, NUMBER, named("0", "Chromatic Aberration")),
        (33, NUMBER, key("250000")),
    ];
    // (Where a push has its start and its end a wipe has its angle and its way.)
    let wipe = [
        (8122, NUMBER, key("10")),
        (8123, NUMBER, key("90")),
        (2, NUMBER, key("60")),
        (3, NUMBER, on),
        (4, "PointComponentParam", key("0.25:0.75")),
        (11, NUMBER, off),
    ];
    let of = |all: &[(u32, &'static str, String)], name: &str, from, to| {
        let all: Vec<_> = all.iter().map(|(id, e, x)| (*id, *e, x.as_str())).collect();
        Item::transition(name, name, from, to, true, true).effect(name, &all)
    };
    let m = import(
        project(|p| {
            let a = p.media("a.mp4", 40.0);
            let band = Item::transition("ADBE Band Wipe", "Bands", 5.5, 6.5, true, true)
                .setting("<Direction>5</Direction><BorderWidth>12.</BorderWidth>");
            let swing = Item::transition("ADBE Swing In", "Swing", 7.5, 8.5, true, true)
                .setting("<Direction>2</Direction>");
            p.video(&[
                Item::clip(a, 0.0, 2.0, 2.0),
                of(&push, "AE.AE_Impact_Push", 1.5, 2.5),
                Item::clip(a, 2.0, 4.0, 5.0),
                of(&wipe, "AE.AE_Impact_Linear_Wipe", 3.5, 4.5),
                Item::clip(a, 4.0, 6.0, 8.0),
                band,
                Item::clip(a, 6.0, 8.0, 11.0),
                swing,
                Item::clip(a, 8.0, 10.0, 14.0),
            ]);
        })
        .as_bytes(),
    );
    let t = m.read("/Edit");
    let clips = t.tracks[0].clips();
    let at = |i: usize| clips[i].path.child("transition_in").unwrap();
    let value = |i: usize, id: &str| m.stage.prim(&at(i)).unwrap().value(id).cloned();
    assert_eq!(value(1, "start_percent"), Some(Value::Float(20.0)));
    assert_eq!(value(1, "param:0002"), None);
    assert_eq!(value(2, "start_percent"), Some(Value::Float(10.0)));
    assert_eq!(value(2, "end_percent"), Some(Value::Float(90.0)));
    assert_eq!(value(2, "param:0002"), Some(Value::Float(60.0)));
    // An option counts from 1 here.
    assert_eq!(value(1, "param:0005"), Some(Value::Float(1.0)));
    assert_eq!(value(1, "param:0006"), Some(Value::Float(26.0)));
    assert_eq!(value(1, "param:0038"), None);
    assert_eq!(value(2, "param:0003"), Some(Value::Bool(true)));
    assert_eq!(value(2, "param:0004"), Some(Value::Vec2([0.25, 0.75])));
    // From top to bottom.
    assert_eq!(value(3, "param:0008"), Some(Value::Float(2.0)));
    let mut said: Vec<_> = (m.report.entries.iter())
        .filter(|e| e.detail.starts_with("not drawn yet"))
        .map(|e| (e.what.as_str(), e.detail.as_str()))
        .collect();
    said.sort_unstable();
    assert_eq!(
        said,
        [
            ("AE.AE_Impact_Push", "not drawn yet, kept: Stretch"),
            ("Bands", "not drawn yet, kept: Border Width"),
            ("Swing", "not drawn yet, kept: Direction"),
        ]
    );
    let has = |i: usize, text: &str| kept(&m, &at(i)).is_some_and(|raw| raw.contains(text));
    assert!(has(1, "Stretch"));
    assert_eq!(kept(&m, &at(2)), None);
    assert!(has(3, "<BorderWidth>12.</BorderWidth>"));
    assert!(has(4, "<Direction>2</Direction>"));
}

#[test]
fn sound_keeps_its_gain_and_its_keys() {
    let m = import(
        project(|p| {
            let a = p.media("a.wav", 20.0);
            // (0 dB is 0.1778 of the most there is.)
            let keys = linear(&[(0.0, 0.177_827_94), (3.0, 0.017_782_794)]);
            let volume = [
                (1, "AudioComponentParam", &number(0.0)[..]),
                (2, "AudioComponentParam", &keys),
            ];
            let clip = Item::clip(a, 0.0, 4.0, 0.0)
                .intrinsic("Internal Volume Stereo", &volume)
                .shown("<Gain>0.5</Gain>");
            p.audio(&[clip]);
        })
        .as_bytes(),
    );
    let clip = m.read("/Edit").tracks[0].clips()[0].path.to_string();
    assert!((m.number(&clip, "audio:gain") + 6.02).abs() < 0.01);
    let keys: Vec<_> = m.keys(&clip, "audio:level");
    let keys: Vec<_> = keys
        .iter()
        .map(|(t, v)| (*t, v.as_f64().unwrap().round()))
        .collect();
    assert_eq!(keys, [(0.0, 0.0), (3.0, -20.0)]);
}

#[test]
fn picture_and_sound_are_linked() {
    let xml = project(|p| {
        let a = p.media("a.mp4", 10.0);
        p.video(&[Item::clip(a, 0.0, 2.0, 0.0), Item::clip(a, 2.0, 4.0, 0.0)]);
        p.audio(&[Item::clip(a, 0.0, 2.0, 0.0)]);
        p.sequence_settings = "<PersistentGroupContainer><LinkContainer><Links>\
             <Link Index=\"0\" ObjectRef=\"900\"/></Links></LinkContainer>\
             </PersistentGroupContainer>"
            .into();
    });
    let item = |kind: &str| {
        let tag = format!("<{kind}ClipTrackItem ObjectID=\"");
        let id = xml.split(&tag).nth(1).unwrap().split('"').next().unwrap();
        format!("<TrackItem Index=\"0\" ObjectRef=\"{id}\"/>")
    };
    let link = format!(
        "<Link ObjectID=\"900\"><TrackItemGroup><TrackItems>{}{}</TrackItems></TrackItemGroup></Link>\
         </PremiereData>",
        item("Video"),
        item("Audio")
    );
    let m = import(xml.replace("</PremiereData>", &link).as_bytes());
    let t = m.read("/Edit");
    let [first, second] = [0, 1].map(|i| t.tracks[0].clips()[i].path.clone());
    assert_eq!((t.linked(&first).len(), t.linked(&second).len()), (2, 1));
    // And what both show is one item of the project.
    let source = |track: usize| t.tracks[track].clips()[0].source.clone().unwrap();
    assert_eq!(source(0), source(1));
}

/// A real project of Premiere 26.
#[test]
fn a_project_premiere_saved() {
    let m = import(include_bytes!("data/premiere_check.prproj"));
    let t = m.read(m.report.sequences[0].as_str());
    assert_eq!(
        (t.sequence.name.as_str(), t.sequence.frame_rate),
        ("Check", FrameRate::FPS_25)
    );
    let v1 = &picture(&t)[0];
    // Backwards from the third second of four on, its last frame first.
    assert!(
        v1.contains(" 12-13@2.96< 13-14@2.96×200< 14-16@1×50 "),
        "{v1}"
    );
    let all = t
        .clips()
        .flat_map(|(_, c)| [&c.transition_in, &c.transition_out]);
    let names: Vec<_> = all.flatten().map(|x| x.match_name.as_str()).collect();
    assert_eq!(names.len(), 8, "{names:?}");
    assert!(names.contains(&"AE_Impact_Dip_To_Black"), "{names:?}");
    // All the attributes are ones the schema has, of its types.
    for (_, clip) in t.clips() {
        let view = m.stage.prim(&clip.path).unwrap();
        for name in view.attr_names() {
            let def = bae_model::schema::attr_def(&bae_model::PrimType::CLIP, name);
            assert!(def.is_some(), "{name}");
        }
    }
}

/// What is kept of the file with `prim`, unpacked.
fn kept(m: &Made, prim: &PrimPath) -> Option<String> {
    let view = m.stage.prim(prim)?;
    let Some(Value::Bytes(packed)) = view.value("pr:raw") else {
        return None;
    };
    let mut text = String::new();
    let mut unpacked = flate2::read::ZlibDecoder::new(&packed[..]);
    std::io::Read::read_to_string(&mut unpacked, &mut text).unwrap();
    Some(text)
}

fn all(m: &Made, from: &PrimPath, out: &mut Vec<PrimPath>) {
    for child in m.stage.children(from) {
        all(m, &child, out);
        out.push(child);
    }
}

/// What BAE does not know is there word for word, with all it is made of, and
/// what BAE knows is not.
#[test]
fn what_is_not_understood_is_kept() {
    let m = import(include_bytes!("data/premiere_check.prproj"));
    let mut prims = Vec::new();
    all(&m, &PrimPath::root(), &mut prims);
    let effect = |prim: &PrimPath| {
        let view = m.stage.prim(prim)?;
        let name = view.value("match_name")?.as_str()?.to_owned();
        view.is_a(&PrimType::EFFECT).then_some(name)
    };
    let effects: Vec<_> = prims
        .iter()
        .filter_map(|p| Some((effect(p)?, kept(&m, p).is_some())))
        .collect();
    assert!(
        effects.contains(&("PR.ADBE Levels".into(), true)),
        "{effects:?}"
    );
    assert!(
        effects.contains(&("ADBE AECrop".into(), false)),
        "{effects:?}"
    );
    whole(&m, &prims);
}

/// Every object one of them refers to is in it, and every value.
fn whole(m: &Made, prims: &[PrimPath]) -> usize {
    let mut found = 0;
    for text in prims.iter().filter_map(|p| kept(m, p)) {
        let doc = roxmltree::Document::parse(&text).unwrap();
        let root = doc.root_element();
        assert_eq!(root.attribute("version"), Some("45"));
        let ids: std::collections::HashSet<_> = root
            .children()
            .filter_map(|n| n.attribute("ObjectID").or(n.attribute("ObjectUID")))
            .collect();
        let of = root.attribute("of").unwrap();
        assert!(of.split(' ').all(|id| ids.contains(id)));
        let values: std::collections::HashSet<_> = root
            .children()
            .filter_map(|n| n.attribute("hash"))
            .collect();
        for n in root.descendants() {
            if let Some(id) = n.attribute("ObjectRef") {
                assert!(ids.contains(id), "{id}");
            }
            if let Some(hash) = n.attribute("BinaryHash") {
                let here = n.text().is_some_and(|t| !t.trim().is_empty());
                assert!(here || values.contains(hash), "{hash}");
            }
        }
        found += 1;
    }
    found
}

/// Seven tracks of captions, one of each format Premiere has: they are where
/// they were (on a frame, as Premiere puts them), and their words are kept.
#[test]
fn captions_keep_their_places() {
    let m = import(include_bytes!("data/premiere_sample.prproj"));
    let loud = m
        .report
        .sequences
        .iter()
        .find(|s| m.word(s.as_str(), "name") == "Loud");
    let t = m.read(loud.unwrap().as_str());
    let tracks: Vec<_> = t
        .tracks
        .iter()
        .filter(|t| t.info.kind == TrackKind::Caption)
        .collect();
    assert_eq!(tracks.len(), 7);
    for track in tracks {
        let times = track
            .clips()
            .iter()
            .map(|c| [c.place.start(), c.place.end()].map(|t| t.as_seconds()));
        assert_eq!(times.collect::<Vec<_>>(), [[1.0, 2.0], [3.0, 4.48]]);
        let text = kept(&m, &track.info.path).unwrap();
        assert!(text.contains("<FormattedTextData") && text.contains("<binary hash="));
    }
    assert!(m.said("captions"));
    let mut prims = Vec::new();
    all(&m, &PrimPath::root(), &mut prims);
    assert_eq!(whole(&m, &prims), 7);
}
