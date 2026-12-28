//! Footage of one frame rate in a comp of another (user feedback 6): a
//! second of it is a second of the comp, and each comp frame shows the
//! footage frame of its time.

use super::Harness;
use crate::playback::PlaybackPreview;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{FrameRate, PrimPath, Time, TimeRange};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const W: u32 = 160;
const H: u32 = 96;
/// Frames in the movies: the grey of frame `n` tells it apart.
const FRAMES: i64 = 24;

fn grey(frame: i64) -> u8 {
    (20 + frame * 9) as u8
}

/// A movie of [`FRAMES`] frames, each of its own grey.
pub(super) fn movie(path: &Path, rate: FrameRate) {
    let mut settings =
        bae_media::EncodeSettings::new(path, bae_media::VideoCodec::H264, W, H, rate);
    settings.keyframe_interval = Some(6);
    let mut writer = bae_media::MediaEncoders::builtin()
        .create(&settings)
        .unwrap();
    for n in 0..FRAMES {
        let mut data = vec![grey(n); (W * H * 4) as usize];
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        writer
            .push_frame_owned(bae_media::CpuFrame {
                width: W,
                height: H,
                format: bae_media::PixelFormat::Bgra8,
                data,
                alpha: bae_media::AlphaMode::Opaque,
                color: bae_media::ColorInfo::srgb(),
                pixel_aspect: bae_media::PixelAspect::SQUARE,
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

pub(super) struct Scene {
    pub(super) h: Harness,
    pub(super) asset: PrimPath,
    pub(super) registry: Arc<ViewportTextureRegistry>,
    worker: PlaybackPreview,
    pub(super) gpu: Arc<bae_gpu::GpuContext>,
    /// The grey each footage frame comes out as.
    greys: Vec<i64>,
    /// No other test has them shown in other colors.
    _colors: crate::display_color::testing::Stay,
}

impl Scene {
    pub(super) fn new(gpu: Arc<bae_gpu::GpuContext>, file: &Path, rate: FrameRate) -> Self {
        let source = bae_media::MediaFormats::builtin()
            .find(file)
            .and_then(|f| f.open(file))
            .unwrap();
        let video = source.info().video.as_ref().unwrap();
        assert_eq!(
            (video.frame_rate, video.frame_count),
            (Some(rate), Some(FRAMES as u64)),
            "{}",
            file.display()
        );
        Self::of(gpu, file, source.info())
    }

    /// A project with the image sequence of `file` at `rate`: all of it, or its
    /// frames `range`.
    pub(super) fn with(
        gpu: Arc<bae_gpu::GpuContext>,
        file: &Path,
        rate: FrameRate,
        range: Option<(i64, i64)>,
    ) -> Self {
        let options = bae_media::OpenOptions {
            sequence_range: range,
            ..bae_media::OpenOptions::sequence(rate)
        };
        let formats = bae_media::MediaFormats::builtin();
        Self::of(gpu, file, formats.open(file, &options).unwrap().info())
    }

    pub(super) fn of(
        gpu: Arc<bae_gpu::GpuContext>,
        file: &Path,
        info: &bae_media::MediaInfo,
    ) -> Self {
        let colors = crate::display_color::testing::stay();
        let mut h = Harness::new();
        let attrs: serde_json::Map<String, serde_json::Value> = info
            .asset_attributes()
            .into_iter()
            .map(|(k, v)| (k.to_owned(), serde_json::to_value(v).unwrap()))
            .collect();
        h.run(
            "item.import",
            json!({"files": [{"path": file.to_string_lossy(), "attrs": attrs}]}),
        );
        let assets = PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap();
        let asset = h.stage.children(&assets)[0].clone();
        let registry = Arc::new(ViewportTextureRegistry::new());
        Scene {
            h,
            asset,
            worker: PlaybackPreview::new(gpu.clone(), registry.clone()),
            registry,
            gpu,
            greys: Vec::new(),
            _colors: colors,
        }
    }

    /// Sees what the encoder and decoder made of each grey (some are off by
    /// half the way to the next), in a comp of the footage's own rate: each
    /// of its frames is one of the footage.
    pub(super) fn learn_greys(&mut self, rate: FrameRate) {
        let comp = self.comp("Own rate", rate);
        let asset = self.asset.clone();
        self.layer(&comp, "footage", &asset);
        self.greys = (0..FRAMES).map(|n| self.grey_at(&comp, rate, n)).collect();
        for (n, pair) in self.greys.windows(2).enumerate() {
            // Two mixed half and half are off by 2 or more from either.
            assert!(
                pair[1] - pair[0] >= 4,
                "frames {n} and on: {:?}",
                self.greys
            );
        }
    }

    fn path(value: &serde_json::Value) -> PrimPath {
        PrimPath::new(value["path"].as_str().unwrap()).unwrap()
    }

    pub(super) fn comp(&mut self, name: &str, rate: FrameRate) -> PrimPath {
        Self::path(&self.h.run(
            "comp.create",
            json!({"name": name, "width": W, "height": H, "fps": rate.as_f64(),
                   "duration": Time::from_seconds(4.0)}),
        ))
    }

    pub(super) fn layer(&mut self, comp: &PrimPath, kind: &str, source: &PrimPath) -> PrimPath {
        Self::path(&self.h.run(
            "layer.create",
            json!({"comp": comp, "kind": kind, "source": source}),
        ))
    }

    /// The footage frame `comp` shows at its `frame`, by its grey.
    pub(super) fn shown(&mut self, comp: &PrimPath, rate: FrameRate, frame: i64) -> i64 {
        let value = self.grey_at(comp, rate, frame);
        self.frame_of(value)
    }

    /// The footage frame that comes out as `value`.
    pub(super) fn frame_of(&self, value: i64) -> i64 {
        let greys = self.greys.iter().map(|grey| (grey - value).abs());
        let (n, off) = greys.enumerate().min_by_key(|(_, off)| *off).unwrap();
        assert!(
            off <= 1,
            "grey {value} is between two frames of {:?}",
            self.greys
        );
        n as i64
    }

    pub(super) fn grey_at(&mut self, comp: &PrimPath, rate: FrameRate, frame: i64) -> i64 {
        let time = rate.frame_to_time(frame);
        let range = TimeRange::new(time, rate.frame_to_time(frame + 1));
        let mut patience = super::Patience::new(self.worker.debug_state());
        loop {
            for e in self.registry.snapshot() {
                if e.texture.is_some() {
                    self.registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            let Harness {
                stage,
                resources,
                ctx,
                ..
            } = &self.h;
            let actual = self
                .worker
                .poll(
                    stage, resources, comp, time, rate, range, false, 0, [1; 2], false, ctx,
                )
                .map(|(_, actual, _)| actual);
            if actual == Some(time) {
                break;
            }
            patience.check(self.worker.debug_state(), format_args!("frame {frame}"));
            std::thread::sleep(Duration::from_millis(1));
        }
        self.grey(&self.worker.shown_texture().unwrap().texture)
    }

    /// The grey in the middle of `texture`.
    pub(super) fn grey(&self, texture: &bae_gpu::wgpu::Texture) -> i64 {
        let image = bae_gpu::transfer::read_texture(&self.gpu, texture).unwrap();
        let bpp = (image.bytes_per_row / image.width) as usize;
        let at = (H / 2 * image.bytes_per_row) as usize + (W / 2) as usize * bpp;
        i64::from(image.data[at])
    }
}

/// `source` frame due at comp frame `frame`, by arithmetic of its own.
fn due(comp: FrameRate, source: FrameRate, frame: i64, speed: f64) -> i64 {
    let seconds = frame as f64 * f64::from(comp.den) / f64::from(comp.num) * speed;
    let at = seconds * f64::from(source.num) / f64::from(source.den);
    ((at + 1e-6).floor() as i64).clamp(0, FRAMES - 1)
}

#[test]
fn footage_plays_at_its_own_speed_in_a_comp_of_any_frame_rate() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    use FrameRate as R;
    for (comp_rate, source_rate) in [
        (R::FPS_120, R::FPS_30),
        (R::FPS_30, R::FPS_120),
        (R::FPS_120, R::FPS_23_976),
        (R::FPS_29_97, R::FPS_23_976),
        (R::FPS_23_976, R::FPS_29_97),
        (R::FPS_60, R::FPS_25),
    ] {
        let what = format!("{source_rate:?} in {comp_rate:?}");
        let file = dir
            .path()
            .join(format!("{}-{}.mp4", source_rate.num, comp_rate.num));
        movie(&file, source_rate);
        let mut s = Scene::new(gpu.clone(), &file, source_rate);
        s.learn_greys(source_rate);
        let asset = s.asset.clone();
        let seconds = FRAMES as f64 / source_rate.as_f64();
        let last = (seconds * comp_rate.as_f64()).ceil() as i64 - 1;
        let some = |last: i64| [0, 1, 2, 3, 5, last / 3, last / 2, last - 1];

        let comp = s.comp("Main", comp_rate);
        let layer = s.layer(&comp, "footage", &asset);
        let timing = bae_motion::query::layer_timing(&s.h.stage, &layer);
        let length = (timing.out_point - timing.in_point).as_seconds();
        assert!(
            (length - seconds).abs() <= 1.0 / comp_rate.as_f64().min(source_rate.as_f64()),
            "{what}: the layer is {length} s long, the footage {seconds} s"
        );
        for frame in some(last) {
            let expected = due(comp_rate, source_rate, frame, 1.0);
            assert_eq!(
                s.shown(&comp, comp_rate, frame),
                expected,
                "{what}: {frame}"
            );
        }

        // The same comp in one of another rate.
        let outer_rate = if comp_rate == R::FPS_30 {
            R::FPS_120
        } else {
            R::FPS_30
        };
        let outer = s.comp("Outer", outer_rate);
        s.layer(&outer, "pre_comp", &comp);
        let last = (seconds * outer_rate.as_f64()).ceil() as i64 - 1;
        for frame in some(last) {
            let expected = due(outer_rate, source_rate, frame, 1.0);
            assert_eq!(
                s.shown(&outer, outer_rate, frame),
                expected,
                "{what}, pre-composed: {frame}"
            );
        }

        // Half speed, by time remapping: half a second of it in a second.
        s.h.run(
            "layer.time_remap",
            json!({"layers": [layer], "enabled": true}),
        );
        let end = source_rate.frame_to_time(FRAMES);
        s.h.run(
            "attr.set_at",
            json!({"path": layer, "attr": "time_remap", "time": end,
                   "value": {"type": "time", "value": Time(end.0 / 2)}}),
        );
        let last = (seconds * comp_rate.as_f64()).ceil() as i64 - 1;
        for frame in [0, last / 4, last / 2] {
            let expected = due(comp_rate, source_rate, frame, 0.5);
            let shown = s.shown(&comp, comp_rate, frame);
            if (shown - expected).abs() > 1 {
                // An old picture kept, or a wrong one decoded?
                s.worker = PlaybackPreview::new(s.gpu.clone(), s.registry.clone());
                let fresh = s.shown(&comp, comp_rate, frame);
                panic!(
                    "{what}, remapped: frame {frame} shows {shown}, not {expected}; a new viewer shows {fresh}"
                );
            }
        }
    }
}

/// Edits that change nothing one hears do not touch the mix while playing
/// (another person dragging a layer reopened every sound file, many times a
/// second).
#[test]
fn only_edits_one_hears_make_another_mix() {
    let mut h = Harness::new();
    let mut builder = bae_app::AppBuilder::new();
    builder.add_module(bae_effects::EffectsModule);
    bae_motion::effect::register_effect_commands(&mut h.reg, builder.build().registry());
    let (_, solid, _) = h.comp_with_layers();
    let differs = |h: &mut Harness, id: &str, params: serde_json::Value| {
        let before = h.stage.revision();
        let _ = h.stage.changes_since(before);
        h.run(id, params);
        bae_media::mix::may_differ(&h.stage, before)
    };
    let set =
        |attr: &str, value: serde_json::Value| json!({"path": solid, "attr": attr, "value": value});
    let float = |v: f64| json!({"type": "float", "value": v});
    assert!(!differs(
        &mut h,
        "attr.set",
        set("transform:opacity", float(40.0))
    ));
    let locked = json!({"type": "bool", "value": true});
    assert!(!differs(&mut h, "attr.set", set("locked", locked.clone())));
    h.run(
        "attr.set",
        set("locked", json!({"type": "bool", "value": false})),
    );
    assert!(differs(&mut h, "attr.set", set("solo", locked)));
    let time = json!({"type": "time", "value": Time::from_seconds(1.0)});
    assert!(differs(&mut h, "attr.set", set("start_time", time)));
    for (name, heard) in [("ADBE Gaussian Blur 2", false), ("ADBE Aud Tone", true)] {
        let apply = json!({"layers": [solid], "match_name": name});
        assert!(
            differs(&mut h, "effect.apply", apply),
            "{name}: another effect"
        );
        let effect = bae_motion::effect::effects_of(&h.stage, &solid)
            .pop()
            .unwrap();
        let edit = json!({"path": effect, "attr": "param:0001", "value": float(3.0)});
        assert_eq!(differs(&mut h, "attr.set", edit), heard, "{name}");
    }
}

/// A stereo WAV of `seconds`: a tone on the left, another on the right.
fn tones(path: &Path, seconds: f64, left: f64, right: f64) {
    const RATE: u32 = 48_000;
    let mut data = Vec::new();
    for i in 0..(seconds * f64::from(RATE)) as u32 {
        for hz in [left, right] {
            let t = f64::from(i) / f64::from(RATE);
            let v = (t * hz * std::f64::consts::TAU).sin() * 0.5;
            data.extend(((v * 32767.0) as i16).to_le_bytes());
        }
    }
    let mut wav = Vec::from(*b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 4).to_le_bytes());
    wav.extend(b"\x04\0\x10\0data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(path, wav).unwrap();
}

/// How loud a tone of `hz` is in `samples` (its amplitude).
fn loud(samples: &[f32], rate: f64, hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, s) in samples.iter().enumerate() {
        let angle = i as f64 / rate * hz * std::f64::consts::TAU;
        re += f64::from(*s) * angle.cos();
        im += f64::from(*s) * angle.sin();
    }
    2.0 * re.hypot(im) / samples.len() as f64
}

/// The mix of `comp` over `seconds` from `at`, rendered as the preview and
/// the export do, in blocks: left and right.
fn mixed(h: &Harness, comp: &PrimPath, at: f64, seconds: f64, block: usize) -> [Vec<f32>; 2] {
    const RATE: f64 = 44_100.0;
    let mut mix = bae_media::mix::AudioMix::from_stage(&h.stage, comp);
    let (mut start, count) = ((at * RATE) as i64, (seconds * RATE) as usize);
    let mut out = [Vec::new(), Vec::new()];
    let mut buffer = vec![[0.0; 2]; block];
    while out[0].len() < count {
        mix.render(start, RATE as u32, &mut buffer).unwrap();
        start += block as i64;
        for frame in &buffer {
            out[0].push(frame[0]);
            out[1].push(frame[1]);
        }
    }
    out
}

/// A pre-comp layer is heard (it was silent, in the preview and in exports),
/// with its own start, level and switch, through any number of comps.
#[test]
fn a_pre_comp_layer_plays_its_composition() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tones.wav");
    tones(&file, 4.0, 440.0, 1000.0);
    let mut h = Harness::new();
    h.run(
        "item.import",
        json!({"files": [{"path": file, "name": "tones.wav", "attrs": {
            "has_audio": {"type": "bool", "value": true},
            "duration": {"type": "time", "value": Time::from_seconds(4.0)}}}]}),
    );
    let assets = PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap();
    let asset = h.stage.children(&assets)[0].clone();
    let comp = |h: &mut Harness, name: &str, fps: f64| {
        Scene::path(&h.run(
            "comp.create",
            json!({"name": name, "width": 64, "height": 64, "fps": fps,
                   "duration": Time::from_seconds(4.0)}),
        ))
    };
    let layer = |h: &mut Harness, comp: &PrimPath, kind: &str, source: &PrimPath| {
        Scene::path(&h.run(
            "layer.create",
            json!({"comp": comp, "kind": kind, "source": source}),
        ))
    };
    let inner = comp(&mut h, "Inner", 25.0);
    layer(&mut h, &inner, "audio", &asset);
    let middle = comp(&mut h, "Middle", 120.0);
    let nested = layer(&mut h, &middle, "pre_comp", &inner);
    let outer = comp(&mut h, "Outer", 29.97);
    layer(&mut h, &outer, "pre_comp", &middle);

    const RATE: f64 = 44_100.0;
    for block in [512, 441, 4096] {
        let direct = mixed(&h, &inner, 1.0, 0.5, block);
        let through = mixed(&h, &outer, 1.0, 0.5, block);
        for (a, b) in direct.iter().zip(&through) {
            let off = a
                .iter()
                .zip(b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(
                off < 1e-3,
                "{off} from the comp itself, in blocks of {block}"
            );
        }
        assert!((loud(&through[0], RATE, 440.0) - 0.5).abs() < 0.01);
        assert!((loud(&through[1], RATE, 1000.0) - 0.5).abs() < 0.01);
    }
    // Half a second later, at half the level.
    let set = |h: &mut Harness, attr: &str, value: serde_json::Value| {
        h.run(
            "attr.set",
            json!({"path": nested, "attr": attr, "value": value}),
        );
    };
    let time = |s: f64| json!({"type": "time", "value": Time::from_seconds(s)});
    set(&mut h, "start_time", time(0.5));
    set(&mut h, "in_point", time(0.5));
    set(
        &mut h,
        "audio:levels",
        json!({"type": "vec2", "value": [-6.0206, -6.0206]}),
    );
    let silent = mixed(&h, &outer, 0.0, 0.45, 512);
    assert!(silent[0].iter().all(|s| *s == 0.0));
    let half = mixed(&h, &outer, 1.0, 0.5, 512);
    assert!((loud(&half[0], RATE, 440.0) - 0.25).abs() < 0.01);
    // Its Audio switch, and a comp that contains itself.
    set(
        &mut h,
        "audio_enabled",
        json!({"type": "bool", "value": false}),
    );
    assert!(bae_media::mix::AudioMix::from_stage(&h.stage, &outer).is_empty());
    set(
        &mut h,
        "audio_enabled",
        json!({"type": "bool", "value": true}),
    );
    h.run(
        "attr.set",
        json!({"path": nested, "attr": "source",
               "value": {"type": "prim_ref", "value": outer}}),
    );
    assert!(bae_media::mix::AudioMix::from_stage(&h.stage, &outer).is_empty());
}

/// Time Stretch and Time Remap change the speed of the sound, and its pitch
/// with it, on a file and on a pre-comp layer.
#[test]
fn sound_follows_the_speed_of_its_layer() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tones.wav");
    tones(&file, 4.0, 440.0, 1000.0);
    const RATE: f64 = 44_100.0;
    for pre_comp in [false, true] {
        let mut h = Harness::new();
        h.run(
            "item.import",
            json!({"files": [{"path": file, "name": "tones.wav", "attrs": {
                "has_audio": {"type": "bool", "value": true},
                "duration": {"type": "time", "value": Time::from_seconds(4.0)}}}]}),
        );
        let assets = PrimPath::new(bae_motion::query::ASSETS_FOLDER).unwrap();
        let mut source = h.stage.children(&assets)[0].clone();
        let mut kind = "footage";
        let mut comps = Vec::new();
        for name in ["Inner", "Main"] {
            comps.push(Scene::path(&h.run(
                "comp.create",
                json!({"name": name, "width": 64, "height": 64, "fps": 30,
                       "duration": Time::from_seconds(8.0)}),
            )));
        }
        let layer = |h: &mut Harness, comp: &PrimPath, kind: &str, source: &PrimPath| {
            Scene::path(&h.run(
                "layer.create",
                json!({"comp": comp, "kind": kind, "source": source}),
            ))
        };
        if pre_comp {
            layer(&mut h, &comps[0], "audio", &source);
            (kind, source) = ("pre_comp", comps[0].clone());
        }
        let main = comps[1].clone();
        let remapped = layer(&mut h, &main, kind, &source);
        let what = |s: &str| format!("{kind}, {s}");
        let check = |h: &Harness, what: &str, at: f64, speed: f64| {
            let [left, right] = mixed(h, &main, at, 0.4, 512);
            for (side, hz) in [(&left, 440.0), (&right, 1000.0)] {
                let heard = loud(side, RATE, hz * speed);
                assert!(
                    (heard - 0.5).abs() < 0.03,
                    "{what}: {} Hz at {heard}, not 0.5",
                    hz * speed
                );
            }
        };
        check(&h, &what("as it is"), 0.5, 1.0);
        h.run(
            "layer.time_stretch",
            json!({"layers": [remapped], "stretch": 200.0}),
        );
        check(&h, &what("stretched to 200 %"), 1.0, 0.5);
        h.run(
            "layer.time_stretch",
            json!({"layers": [remapped], "stretch": 100.0}),
        );

        h.run(
            "layer.time_remap",
            json!({"layers": [remapped], "enabled": true}),
        );
        check(&h, &what("remapped to itself"), 0.5, 1.0);
        // Double speed for the first second, held for one, then backwards.
        let end = Time::from_seconds(if pre_comp { 8.0 } else { 4.0 });
        for (at, value) in [(0.0, 0.0), (1.0, 2.0), (2.0, 2.0), (3.0, 1.0)] {
            h.run(
                "attr.set_at",
                json!({"path": remapped, "attr": "time_remap", "time": Time::from_seconds(at),
                       "value": {"type": "time", "value": Time::from_seconds(value)}}),
            );
        }
        h.run(
            "attr.set_at",
            json!({"path": remapped, "attr": "time_remap", "time": end,
                   "value": {"type": "time", "value": Time::from_seconds(1.0)}}),
        );
        check(&h, &what("remapped to double speed"), 0.3, 2.0);
        let held = mixed(&h, &main, 1.1, 0.8, 512);
        assert!(held[0].iter().all(|s| s.abs() < 1e-3), "{}", what("held"));
        check(&h, &what("remapped backwards"), 2.3, 1.0);
    }
}

/// Interpret Footage's "Assume this frame rate", as measured in AE 26.2.1 with a
/// movie of 24 fps: the frame at `t` is `floor(t × rate)`, and layers keep their
/// times but for what is past the end of the item.
#[test]
fn a_movie_plays_at_the_frame_rate_it_is_assumed_to_have() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("movie.mp4");
    movie(&file, FrameRate::FPS_24);
    let mut s = Scene::new(gpu, &file, FrameRate::FPS_24);
    s.learn_greys(FrameRate::FPS_24);
    let asset = s.asset.clone();
    let rate = FrameRate::new(48, 1);
    let comp = s.comp("Comp", rate);
    let seconds = Time::from_seconds;
    let whole = s.layer(&comp, "footage", &asset);
    let (cut, slow, mapped) = (
        s.comp("Cut", rate),
        s.comp("Slow", rate),
        s.comp("Mapped", rate),
    );
    let cut_layer = s.layer(&cut, "footage", &asset);
    let slow_layer = s.layer(&slow, "footage", &asset);
    let mapped_layer = s.layer(&mapped, "footage", &asset);
    for (layer, attr, value) in [
        (
            &cut_layer,
            "start_time",
            json!({"type": "time", "value": seconds(0.125)}),
        ),
        (
            &cut_layer,
            "in_point",
            json!({"type": "time", "value": seconds(0.25)}),
        ),
        (
            &cut_layer,
            "out_point",
            json!({"type": "time", "value": seconds(0.75)}),
        ),
        (
            &slow_layer,
            "stretch",
            json!({"type": "float", "value": 200.0}),
        ),
        (
            &slow_layer,
            "out_point",
            json!({"type": "time", "value": seconds(2.0)}),
        ),
    ] {
        s.h.run(
            "attr.set",
            json!({"path": layer, "attr": attr, "value": value}),
        );
    }
    s.h.run(
        "layer.time_remap",
        json!({"layers": [mapped_layer], "enabled": true}),
    );
    let as_the_file = |s: &mut Scene| -> Vec<i64> {
        let shown = [0, 1, 2, 7, 20, 47].map(|frame| s.shown(&comp, rate, frame));
        shown.to_vec()
    };
    assert_eq!(as_the_file(&mut s), [0, 0, 1, 3, 10, 23]);
    let spans = |s: &Scene| {
        [&whole, &cut_layer, &slow_layer].map(|layer| {
            let t = bae_motion::query::layer_timing(&s.h.stage, layer);
            [t.start_time, t.in_point, t.out_point].map(|t| (t.as_seconds() * 1e4).round() / 1e4)
        })
    };
    let file_spans = [[0.0, 0.0, 1.0], [0.125, 0.25, 0.75], [0.0, 0.0, 2.0]];
    assert_eq!(spans(&s), file_spans);

    for (fps, length, ends) in [
        (12.0, 2.0, [1.0, 0.75, 2.0]),
        (23.976, 1.001, [1.0, 0.75, 2.0]),
        (48.0, 0.5, [0.5, 0.625, 1.0]),
        (60.0, 0.4, [0.4, 0.525, 0.8]),
    ] {
        s.h.run(
            "footage.interpret",
            json!({"items": [asset], "frame_rate": fps}),
        );
        let item = s.h.stage.prim(&asset).unwrap();
        let now = bae_model::asset::item_duration(&item).unwrap().as_seconds();
        assert!((now - length).abs() < 1e-6, "{fps}: {now}");
        let mut want = file_spans;
        for (span, end) in want.iter_mut().zip(ends) {
            span[2] = end;
        }
        assert_eq!(spans(&s), want, "{fps}");
        let assumed = FrameRate::from_fps(fps);
        let mut check = |comp: &PrimPath, frame: i64, item_seconds: f64| {
            let due = (item_seconds * assumed.as_f64() + 1e-6).floor() as i64;
            let shown = s.shown(comp, rate, frame);
            assert_eq!(shown, due, "{fps}: {comp} at {frame}");
        };
        let at = |frame: i64| frame as f64 / 48.0;
        for frame in [0, 1, 2, 3, 5, 9, 14, 18] {
            check(&comp, frame, at(frame));
            check(&slow, frame, at(frame) / 2.0);
            check(&mapped, frame, at(frame));
        }
        for frame in [12, 13, 17, 24] {
            check(&cut, frame, at(frame) - 0.125);
        }
        // Past the end of the item its last frame stays.
        let end = (length * 48.0).ceil() as i64;
        for frame in (end..48).step_by(9) {
            assert_eq!(s.shown(&mapped, rate, frame), FRAMES - 1, "{fps}: {frame}");
        }
        // A layer made now is as long as the item.
        let fresh = s.comp(&format!("Fresh {fps}"), rate);
        let layer = s.layer(&fresh, "footage", &asset);
        let out = bae_motion::query::layer_timing(&s.h.stage, &layer).out_point;
        assert!((out.as_seconds() - length).abs() < 1e-6, "{fps}: {out:?}");
        let last = (length * 48.0 - 1e-6).floor() as i64;
        let due = (at(last) * assumed.as_f64() + 1e-6).floor() as i64;
        assert_eq!(s.shown(&fresh, rate, last), due, "{fps}");
    }

    // Everything is as it was, but for what the file does not reach.
    s.h.run(
        "footage.interpret",
        json!({"items": [asset], "frame_rate": 12.0}),
    );
    let long = s.comp("Long", rate);
    let layer = s.layer(&long, "footage", &asset);
    s.h.run(
        "footage.interpret",
        json!({"items": [asset], "use_file_frame_rate": true}),
    );
    assert_eq!(as_the_file(&mut s), [0, 0, 1, 3, 10, 23]);
    assert_eq!(spans(&s), file_spans);
    let out = bae_motion::query::layer_timing(&s.h.stage, &layer).out_point;
    assert_eq!(out, seconds(1.0));
}
