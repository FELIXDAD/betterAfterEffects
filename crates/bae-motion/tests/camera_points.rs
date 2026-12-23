//! How a project keeps what the 3D Camera Tracker found: projects of 0.2.3 and
//! older, new ones, and new ones an older version changed.
use bae_anim::camera_points::{LINK, MEASURED, Marks, Samples, check, marks, measured_attr};
use bae_anim::glam::{DAffine2, DVec2};
use bae_model::effect::camera_tracks::{self, DISPLAY_POINTS, Shot, TrackPoint};
use bae_model::{
    AttrSpec, AuthorId, CommandRegistry, Keyframe, PrimPath, Stage, SublayerId, Time, Value,
};
use bae_motion::camera_track::{
    Frame, Landmark, MATCH_NAME, Method, Pose, Recording, SOLUTION, Sample, Settings, Solution,
    attach,
};
use serde_json::json;

/// A composition with an analyzed layer, open at someone's.
struct Shown {
    stage: Stage,
    registry: CommandRegistry,
    author: AuthorId,
    comp: PrimPath,
    layer: PrimPath,
    effect: PrimPath,
}
impl Shown {
    fn new(who: &str) -> Self {
        let mut registry = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut registry);
        let path = |p: &str| PrimPath::new(p).unwrap();
        Self {
            stage: Stage::new(),
            registry,
            author: AuthorId::new(&format!("user:{who}")).unwrap(),
            comp: path("/"),
            layer: path("/"),
            effect: path("/"),
        }
    }
    fn filmed() -> Self {
        let mut s = Self::new("a");
        let film = json!({"width": 1920, "height": 1080, "fps": 30, "name": "Film"});
        let made = s.run("comp.create", film);
        s.comp = serde_json::from_value(made["path"].clone()).unwrap();
        let plate = json!({"comp": s.comp, "kind": "solid", "name": "plate"});
        let made = s.run("layer.create", plate);
        s.layer = serde_json::from_value(made["path"].clone()).unwrap();
        let effects = s.layer.child("effects").unwrap();
        s.effect = effects.child("tracker").unwrap();
        for (path, kind) in [(effects, "Scope"), (s.effect.clone(), "Effect")] {
            s.run("prim.create", json!({"path": path, "prim_type": kind}));
        }
        s.set("match_name", Value::String(MATCH_NAME.into()));
        s
    }
    fn run(&mut self, id: &str, p: serde_json::Value) -> serde_json::Value {
        let out = self.registry.execute(&mut self.stage, &self.author, id, p);
        out.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }
    fn set(&mut self, attr: &str, value: Value) {
        let to = json!({"path": self.effect, "attr": attr, "value": value});
        self.run("attr.set", to);
    }
    fn record(&mut self, solution: &Solution) {
        let record = Recording::prepare(&self.stage, &self.effect, solution).unwrap();
        let record = serde_json::to_value(record).unwrap();
        self.run("camera_tracker.record", record);
    }
    /// What 0.2.0 to 0.2.3 write: the samples in the solution, and the marks as
    /// keyframes.
    fn record_as_before(&mut self, solution: &Solution) {
        let data = serde_json::to_vec(solution).unwrap();
        self.set(SOLUTION, Value::Bytes(data));
        self.set(
            "tracker:settings",
            Value::String(serde_json::to_string(&solution.settings).unwrap()),
        );
        self.set("tracker:timing", Value::FloatList(vec![0., 100.]));
        self.set("tracker:needs_solve", Value::Bool(false));
        for (time, rows) in rows(solution) {
            self.run(
                "key.set",
                json!({"path": self.effect, "attr": "param:9001", "time": time,
                    "keyframe": Keyframe::hold(Value::Bytes(rows))}),
            );
        }
    }
    fn attributes(&self) -> Vec<String> {
        let prim = self.stage.prim(&self.effect).unwrap();
        let names = prim.attr_names().into_iter();
        names
            .filter(|n| n.starts_with("tracker:") || *n == "param:9001")
            .map(str::to_owned)
            .collect()
    }
    fn delete(&mut self, points: &[u32], time: Time) {
        let p = json!({"effect": self.effect, "time": time, "points": points, "action": "delete"});
        self.run("camera_tracker.attach", p);
    }
    /// The marks of `effect` at `time`, as rows of the old form.
    fn marks_of(&self, layer: &PrimPath, time: Time) -> Option<Vec<u8>> {
        let comp = bae_anim::evaluate_comp(&self.stage, &self.comp, time).unwrap();
        let effect = &comp.layer(layer).unwrap().effects[0];
        let Marks { shot, points } = marks(effect.param(DISPLAY_POINTS), true).unwrap()?;
        let mut rows = Vec::new();
        shot.append(&mut rows);
        for p in points {
            p.append(&mut rows);
        }
        Some(rows)
    }
    fn marks(&self, time: Time) -> Option<Vec<u8>> {
        self.marks_of(&self.layer, time)
    }
    fn takes(&mut self, other: &Shown) {
        let root = SublayerId::root();
        let has = self.stage.sublayer(&root).unwrap().version();
        let layer = other.stage.sublayer(&root).unwrap();
        let update = layer.export_updates(&has).unwrap();
        self.stage.import_updates(&root, &update).unwrap();
        self.comp = other.comp.clone();
        self.layer = other.layer.clone();
        self.effect = other.effect.clone();
    }
}

/// A camera that moves right past points at different depths; every third point
/// is lost half way, some have no place in space. `turn` makes others of it.
fn solution(turn: f64) -> Solution {
    let place = |id: u32| {
        let f = |a: u32, b: u32| f64::from(id * a % b) / f64::from(b) - 0.5;
        [f(37, 101) * 12., f(53, 97) * 7., 9. + f(71, 89) * 8.]
    };
    let step = bae_model::FrameRate::FPS_30.frame_duration().0;
    let frames = (0..40).map(|i| {
        let camera = Pose {
            center: [f64::from(i) * 0.03, turn, 0.],
            ..Pose::new(1500.)
        };
        let shown = (0..90u32).filter(|id| id % 3 != 0 || (id / 3 + i as u32) % 40 < 20);
        let samples = shown.map(|id| Sample {
            id,
            pixel: camera
                .pixel(place(id).into())
                .unwrap()
                .as_vec2()
                .to_array()
                .map(|v| v + (id as f32 * 0.37 + i as f32 * 1.91).sin() * 0.05),
        });
        Frame {
            time: Time(i64::from(i) * step),
            layer_from_comp: DAffine2::from_scale_angle_translation(
                DVec2::new(1.25, 0.8),
                0.1 * turn,
                DVec2::new(-3., f64::from(i)),
            )
            .to_cols_array(),
            samples: samples.collect(),
            camera,
        }
    });
    Solution {
        settings: Settings {
            shot: 1,
            angle: 0.,
            method: 1,
            detailed: false,
        },
        method: Method::Typical,
        size: [1920, 1080],
        frames: frames.collect(),
        points: (0..90)
            .filter(|id| id % 10 != 7)
            .map(|id| {
                (
                    id,
                    Landmark {
                        world: place(id),
                        error: 0.1,
                    },
                )
            })
            .collect(),
        error: 0.25 + turn,
        kept: None,
    }
}
fn at(frame: usize) -> Time {
    Time(frame as i64 * bae_model::FrameRate::FPS_30.frame_duration().0)
}
/// The keyframes of `param:9001` as 0.2.3 makes them.
fn rows(solution: &Solution) -> Vec<(Time, Vec<u8>)> {
    let half = DVec2::new(solution.size[0] as f64, solution.size[1] as f64) * 0.5;
    let last = solution.frames.len() - 1;
    let key = match solution.method {
        Method::Flat => 0,
        _ => last.saturating_sub(1) / 30 * 30,
    };
    let (camera, end) = (solution.frames[key].camera, solution.frames[last].camera);
    let mut depths: Vec<f64> = solution
        .points
        .values()
        .map(|p| camera.depth(p.place()))
        .collect();
    let middle = depths.len() / 2;
    let depth = *depths.select_nth_unstable_by(middle, f64::total_cmp).1;
    let moved = camera.position().distance(end.position());
    let unit = if moved > 0.01 * depth {
        f64::from(solution.size[1]) / moved
    } else {
        camera.zoom / depth
    };
    let depth = |f: &Frame, s: &Sample| {
        let z = f.camera.depth(solution.points.get(&s.id)?.place());
        (z > 1e-6).then_some(z * unit)
    };
    let mut depths: Vec<_> = solution
        .frames
        .iter()
        .flat_map(|f| f.samples.iter().filter_map(move |s| depth(f, s)))
        .collect();
    let near = depths.len() / 10;
    let near = *depths.select_nth_unstable_by(near, f64::total_cmp).1;
    let frame = |f: &Frame| {
        let mut rows = Vec::new();
        Shot {
            zoom: f.camera.zoom as f32,
            near: near as f32,
        }
        .append(&mut rows);
        let layer = DAffine2::from_cols_array(&f.layer_from_comp);
        for s in &f.samples {
            let xy = s.xy() + half;
            let (projected, depth) = depth(f, s)
                .and_then(|z| Some((f.camera.pixel(solution.points[&s.id].place())? + half, z)))
                .unwrap_or((xy, -1.));
            TrackPoint {
                id: s.id,
                source: layer.transform_point2(xy).as_vec2().to_array(),
                projected: layer.transform_point2(projected).as_vec2().to_array(),
                depth: depth as f32,
            }
            .append(&mut rows);
        }
        (f.time, rows)
    };
    solution.frames.iter().map(frame).collect()
}
/// The same solution without points someone deleted everywhere.
fn without(solution: &Solution, gone: &[u32]) -> Solution {
    let mut left = Solution {
        frames: solution.frames.clone(),
        points: solution.points.clone(),
        kept: None,
        ..*solution
    };
    for f in &mut left.frames {
        f.samples.retain(|s| !gone.contains(&s.id));
    }
    left.points.retain(|id, _| !gone.contains(id));
    left
}
fn assert_shows(shown: &Shown, solution: &Solution) {
    for (time, rows) in rows(solution) {
        assert!(shown.marks(time) == Some(rows), "at {time:?}");
    }
    let read = attach::solution(&shown.stage, &shown.effect).unwrap();
    assert_eq!(read.frames.len(), solution.frames.len());
    for (a, b) in read.frames.iter().zip(&solution.frames) {
        assert_eq!((a.time, &a.samples), (b.time, &b.samples));
        assert_eq!(a.camera.center, b.camera.center);
    }
    assert!(read.points.keys().eq(solution.points.keys()));
}

/// The project keeps every bit of what was measured, and shows what the old
/// form showed, bit for bit.
#[test]
fn both_forms_show_the_same_bits() {
    let solution = solution(0.);
    let (mut new, mut old) = (Shown::filmed(), Shown::filmed());
    new.record(&solution);
    old.record_as_before(&solution);
    assert_shows(&new, &solution);
    assert_shows(&old, &solution);
    let names = new.attributes();
    assert!(!names.contains(&"param:9001".to_owned()), "{names:?}");
    // Before the first and after the last frame, and between two.
    for t in [Time(-5), at(3) + Time(7), at(200)] {
        assert!(new.marks(t) == old.marks(t), "{t:?}");
    }
    // The layer moved and turned around since.
    for (attr, value) in [
        ("start_time", Value::Time(at(5))),
        ("stretch", Value::Float(-50.)),
    ] {
        for s in [&mut new, &mut old] {
            let to = json!({"path": s.layer, "attr": attr, "value": value});
            s.run("attr.set", to);
        }
        for i in 0..45 {
            assert!(new.marks(at(i)) == old.marks(at(i)), "{attr}, frame {i}");
        }
    }
    // Opening and looking changed nothing of the older project.
    assert!(!old.attributes().contains(&LINK.to_owned()));
}

/// The cameras stay where an older version reads them, and it finds a solution
/// of these settings, so that it does not analyze by itself.
#[test]
fn an_older_version_still_reads_the_cameras() {
    #[derive(serde::Deserialize)]
    struct Sample {
        #[allow(dead_code)]
        id: u32,
    }
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Samples {
        Packed(String),
        Plain(Vec<Sample>),
    }
    #[derive(serde::Deserialize)]
    struct OldFrame {
        time: Time,
        #[allow(dead_code)]
        layer_from_comp: [f64; 6],
        camera: Pose,
        samples: Samples,
    }
    /// `Solution` of 0.2.0 to 0.2.3.
    #[derive(serde::Deserialize)]
    struct Old {
        settings: Settings,
        #[serde(default)]
        method: Method,
        size: [u32; 2],
        frames: Vec<OldFrame>,
        points: std::collections::BTreeMap<u32, Landmark>,
        error: f64,
    }
    let solution = solution(0.);
    let mut new = Shown::filmed();
    new.record(&solution);
    let prim = new.stage.prim(&new.effect).unwrap();
    let Some(Value::Bytes(data)) = prim.value(SOLUTION) else {
        panic!("no solution");
    };
    let old: Old = serde_json::from_slice(data).unwrap();
    assert_eq!((old.method, old.size), (solution.method, solution.size));
    assert_eq!(
        (old.settings, old.error),
        (solution.settings, solution.error)
    );
    assert_eq!(old.points.len(), solution.points.len());
    assert_eq!(old.frames.len(), solution.frames.len());
    for (a, b) in old.frames.iter().zip(&solution.frames) {
        assert_eq!((a.time, a.camera.center), (b.time, b.camera.center));
        assert!(match &a.samples {
            Samples::Packed(text) => text.is_empty(),
            Samples::Plain(samples) => samples.is_empty(),
        });
    }
    let settings = prim.value("tracker:settings").and_then(Value::as_str);
    let settings: Settings = serde_json::from_str(settings.unwrap()).unwrap();
    assert_eq!(settings, Settings::read(&new.stage, &new.effect));
}

/// An older version analyzed a new project again: its solution counts, the
/// newer measurements it left there do not. The next analysis removes both.
#[test]
fn what_an_older_version_analyzed_counts() {
    let (first, theirs) = (solution(0.), solution(0.5));
    let mut s = Shown::filmed();
    s.record(&first);
    s.record_as_before(&theirs);
    assert!(s.attributes().contains(&LINK.to_owned()));
    assert_shows(&s, &theirs);
    // Undone there, the first one counts again.
    let mut undone = Shown::filmed();
    undone.record(&first);
    let had = undone.stage.prim(&undone.effect).unwrap();
    let had = had.value(SOLUTION).cloned().unwrap();
    undone.record_as_before(&theirs);
    undone.set(SOLUTION, had);
    assert_shows(&undone, &first);

    s.record(&first);
    assert_shows(&s, &first);
    let names = s.attributes();
    let measured = names.iter().filter(|n| n.starts_with(MEASURED)).count();
    assert_eq!(measured, 1, "{names:?}");
    assert!(!names.contains(&"param:9001".to_owned()), "{names:?}");
}

/// Solving again keeps the measurements it has; undo and redo go back and forth.
#[test]
fn solving_again_and_undo() {
    let first = solution(0.);
    let mut s = Shown::filmed();
    s.record(&first);
    let names = s.attributes();
    // Another camera from the same measurements.
    let kept = attach::solution(&s.stage, &s.effect).unwrap().kept;
    assert!(kept.is_some());
    let mut second = solution(0.);
    for f in &mut second.frames {
        f.camera.center[1] += 0.25;
    }
    second.kept = kept;
    let record = Recording::prepare(&s.stage, &s.effect, &second).unwrap();
    assert!(record.measured.is_none());
    s.record(&second);
    assert_shows(&s, &second);
    assert_eq!(s.attributes(), names);
    let author = s.author.clone();
    s.stage.undo(&author).unwrap();
    assert_shows(&s, &first);
    s.stage.redo(&author).unwrap();
    assert_shows(&s, &second);
    // Entirely other measurements, and back.
    let other = solution(0.5);
    s.record(&other);
    assert_shows(&s, &other);
    s.stage.undo(&author).unwrap();
    assert_shows(&s, &second);
}

/// Deleted points are gone at once, in new and old projects, and stay gone when
/// the rest is solved again.
#[test]
fn deleted_points_stay_gone() {
    let whole = solution(0.);
    for old in [false, true] {
        let mut s = Shown::filmed();
        match old {
            true => s.record_as_before(&whole),
            false => s.record(&whole),
        }
        let size = |s: &Shown| {
            let prim = s.stage.prim(&s.effect).unwrap();
            check(match prim.value(SOLUTION) {
                Some(Value::Bytes(b)) => b,
                _ => panic!("no solution"),
            })
        };
        let before = size(&s);
        s.delete(&[1, 4], at(2));
        let left = without(&whole, &[1, 4]);
        assert_shows(&s, &left);
        assert_eq!(size(&s), before, "only noted");
        s.delete(&[5], at(2));
        let left = without(&whole, &[1, 4, 5]);
        assert_shows(&s, &left);
        // Someone else's click on a point that is gone.
        let gone = json!({"effect": s.effect, "time": 0, "points": [4], "action": "null"});
        let again = s
            .registry
            .execute(&mut s.stage, &s.author, "camera_tracker.attach", gone);
        assert!(again.is_err());
        // Solved again from what is left.
        let mut again = without(&whole, &[1, 4, 5]);
        again.kept = attach::solution(&s.stage, &s.effect).unwrap().kept;
        assert_eq!(again.kept.is_some(), !old);
        s.record(&again);
        assert_shows(&s, &again);
        let author = s.author.clone();
        for _ in 0..3 {
            s.stage.undo(&author).unwrap();
        }
        assert_shows(&s, &whole);
        // Only in the frame shown.
        s.run(
            "attr.set",
            json!({"path": s.effect, "attr": "param:0306", "value": Value::Bool(false)}),
        );
        s.delete(&[2], at(2));
        let mut left = without(&whole, &[]);
        left.frames[2].samples.retain(|s| s.id != 2);
        assert_shows(&s, &left);
    }
}

#[test]
fn copies_of_the_layer_and_the_effect_show_the_same() {
    let solution = solution(0.);
    let mut s = Shown::filmed();
    s.record(&solution);
    let made = s.run("layer.duplicate", json!({"layers": [s.layer]}));
    let copy: PrimPath = serde_json::from_value(made["paths"][0].clone()).unwrap();
    assert_ne!(copy, s.layer);
    assert!(s.marks_of(&copy, at(9)).is_some());
    assert_eq!(s.marks_of(&copy, at(9)), s.marks(at(9)));
    s.run("effect.duplicate", json!({"effects": [s.effect]}));
    let effects = bae_motion::effect::effects_of(&s.stage, &s.layer);
    assert_eq!(effects.len(), 2);
    for effect in effects {
        let read = attach::solution(&s.stage, &effect).unwrap();
        assert_eq!(read.frames[9].samples, solution.frames[9].samples);
    }
}

/// Two people analyze the same shot at once: both then have the same one of the
/// two, whole.
#[test]
fn two_analyses_at_once_leave_one() {
    for round in 0..8 {
        let (mut a, mut b) = (Shown::filmed(), Shown::new("b"));
        if round % 2 == 1 {
            a.record(&solution(0.9));
        }
        b.takes(&a);
        // One of them did more before.
        for i in 0..round {
            let who = if round % 3 == 0 { &mut a } else { &mut b };
            let to = Value::String(format!("{i}"));
            who.run(
                "attr.set",
                json!({"path": who.layer, "attr": "comment", "value": to}),
            );
        }
        let (mine, theirs) = (solution(0.), solution(0.5));
        a.record(&mine);
        b.record(&theirs);
        a.takes(&b);
        b.takes(&a);
        let read = attach::solution(&a.stage, &a.effect).unwrap();
        let won = if read.error == mine.error {
            &mine
        } else {
            &theirs
        };
        assert_shows(&a, won);
        assert_shows(&b, won);
    }
}

/// Measurements that are damaged or missing: the cameras are there, the points
/// are not, and nothing fails.
#[test]
fn damaged_measurements_leave_the_cameras() {
    let solution = solution(0.);
    let mut s = Shown::filmed();
    s.record(&solution);
    let names = s.attributes();
    let measured = names.iter().find(|n| n.starts_with(MEASURED)).unwrap();
    let prim = s.stage.prim(&s.effect).unwrap();
    let Some(Value::Bytes(whole)) = prim.value(measured).cloned() else {
        panic!("no measurements");
    };
    let mut damaged = whole.clone();
    damaged[whole.len() / 2] ^= 0x10;
    let half = whole[..whole.len() / 2].to_vec();
    for bytes in [damaged, half, Vec::new()] {
        s.set(measured, Value::Bytes(bytes));
        assert!(s.marks(at(3)).is_none());
        let read = attach::solution(&s.stage, &s.effect).unwrap();
        assert!(read.frames.iter().all(|f| f.samples.is_empty()));
        assert!(read.kept.is_none());
    }
    s.run("attr.clear", json!({"path": s.effect, "attr": measured}));
    assert!(s.marks(at(3)).is_none());
    let camera = json!({"effect": s.effect, "time": 0, "points": [], "action": "camera"});
    let made = s.run("camera_tracker.attach", camera);
    assert_eq!(made["paths"].as_array().unwrap().len(), 1);
    // They arrive (someone else's, on their way).
    s.set(measured, Value::Bytes(whole));
    assert_shows(&s, &solution);
    // A link that says anything at all.
    for link in [
        "",
        "{}",
        "{\"solution\":\"1\",\"first\":0,\"steps\":[[1,-9]]}",
    ] {
        s.set(LINK, Value::String(link.into()));
        assert!(s.marks(at(3)).is_none(), "{link}");
    }
}

/// Every bit comes back: numbers of any size, tracks that start, end and come
/// back, frames without any.
#[test]
fn packed_samples_come_back_bit_for_bit() {
    let mut seed = 7u64;
    let mut random = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as u32
    };
    for (tracks, frames) in [(0, 3), (1, 1), (40, 60), (700, 12)] {
        let made: Vec<Vec<Sample>> = (0..frames)
            .map(|i| {
                let some = (0..tracks).filter(|_| i % 5 != 4 && random() % 4 > 0);
                let mut ids: Vec<u32> = some.collect();
                if random() % 2 == 0 {
                    ids.reverse();
                }
                ids.into_iter()
                    .map(|id| Sample {
                        id: id.wrapping_mul(0x9e37_79b1),
                        pixel: match random() % 9 {
                            0 => [random(), random()].map(f32::from_bits),
                            1 => [0., -0.],
                            _ => [id as f32 + i as f32 * 0.7, (random() % 999) as f32 / 7.],
                        },
                    })
                    .collect()
            })
            .collect();
        let packed = Samples::new(made.iter().map(Vec::as_slice)).pack();
        let read = Samples::unpack(&packed).unwrap();
        assert_eq!(read.frames(), frames);
        for (i, f) in made.iter().enumerate() {
            let bits = |s: &[Sample]| -> Vec<_> {
                let bits = |s: &Sample| (s.id, s.pixel.map(f32::to_bits));
                s.iter().map(bits).collect()
            };
            assert_eq!(bits(read.frame(i)), bits(f));
        }
    }
    assert!(Samples::unpack(b"").is_none());
    assert!(measured_attr("1-2").starts_with(MEASURED));
    assert!(AttrSpec::default().is_empty() && camera_tracks::bytes(1) == 48);
}

#[test]
fn zz_diagnose() {
    use bae_anim::camera_points::{Link, recorded};
    let first = solution(0.);
    for old in [true, false] {
        let mut s = Shown::filmed();
        if old {
            s.record_as_before(&first);
        } else {
            s.record(&first);
        }
        let prim = s.stage.prim(&s.effect).unwrap();
        let link = Link::read(prim.value(LINK));
        println!("old {old} names {:?}", s.attributes());
        println!("link {link:?}");
        for n in s.attributes() {
            if let Some(Value::Bytes(b)) = prim.value(&n) {
                println!("  {n}: {} bytes {}", b.len(), check(b));
                println!("  unpacks {:?}", Samples::unpack(b).map(|s| s.frames()));
            }
        }
        let r = recorded(&prim);
        println!(
            "recorded {r:?} points {:?}",
            r.as_ref().map(|r| r.points().is_some())
        );
        let comp = bae_anim::evaluate_comp(&s.stage, &s.comp, at(0)).unwrap();
        let effect = &comp.layer(&s.layer).unwrap().effects[0];
        println!(
            "{} {} {:?}",
            effect.match_name,
            effect.enabled,
            effect.params.keys()
        );
        let shown = effect
            .param(DISPLAY_POINTS)
            .map(|v| format!("{v:?}")[..60].to_owned());
        println!("param {shown:?}");
        let (a, b) = (s.marks(at(0)), rows(&first).remove(0).1);
        let a = a.unwrap_or_default();
        println!(
            "rows {} {} differ first at {:?}",
            a.len(),
            b.len(),
            a.iter().zip(&b).position(|(a, b)| a != b)
        );
    }
    panic!("look");
}
