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
use std::time::{Duration, Instant};

const W: u32 = 160;
const H: u32 = 96;
/// Frames in the movies: the grey of frame `n` tells it apart.
const FRAMES: i64 = 24;

fn grey(frame: i64) -> u8 {
    (20 + frame * 9) as u8
}

/// A movie of [`FRAMES`] frames, each of its own grey.
fn movie(path: &Path, rate: FrameRate) {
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

struct Scene {
    h: Harness,
    asset: PrimPath,
    registry: Arc<ViewportTextureRegistry>,
    worker: PlaybackPreview,
    gpu: Arc<bae_gpu::GpuContext>,
}

impl Scene {
    fn new(gpu: Arc<bae_gpu::GpuContext>, file: &Path) -> Self {
        let mut h = Harness::new();
        let source = bae_media::MediaFormats::builtin()
            .find(file)
            .and_then(|f| f.open(file))
            .unwrap();
        let attrs: serde_json::Map<String, serde_json::Value> = source
            .info()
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
        }
    }

    fn path(value: &serde_json::Value) -> PrimPath {
        PrimPath::new(value["path"].as_str().unwrap()).unwrap()
    }

    fn comp(&mut self, name: &str, rate: FrameRate) -> PrimPath {
        Self::path(&self.h.run(
            "comp.create",
            json!({"name": name, "width": W, "height": H, "fps": rate.as_f64(),
                   "duration": Time::from_seconds(4.0)}),
        ))
    }

    fn layer(&mut self, comp: &PrimPath, kind: &str, source: &PrimPath) -> PrimPath {
        Self::path(&self.h.run(
            "layer.create",
            json!({"comp": comp, "kind": kind, "source": source}),
        ))
    }

    /// The footage frame `comp` shows at its `frame`, by its grey.
    fn shown(&mut self, comp: &PrimPath, rate: FrameRate, frame: i64) -> i64 {
        let time = rate.frame_to_time(frame);
        let range = TimeRange::new(time, rate.frame_to_time(frame + 1));
        let deadline = Instant::now() + Duration::from_secs(30);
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
            assert!(Instant::now() < deadline, "no frame {frame}");
            std::thread::sleep(Duration::from_millis(1));
        }
        let texture = self.worker.shown_texture().unwrap().texture;
        let image = bae_gpu::transfer::read_texture(&self.gpu, &texture).unwrap();
        let bpp = (image.bytes_per_row / image.width) as usize;
        let at = (H / 2 * image.bytes_per_row) as usize + (W / 2) as usize * bpp;
        let value = i64::from(image.data[at]);
        let n = (value - 20 + 4).div_euclid(9);
        assert!(
            (value - i64::from(grey(n))).abs() <= 3,
            "grey {value} is between two frames"
        );
        n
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
        let mut s = Scene::new(gpu.clone(), &file);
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
            assert!(
                (shown - expected).abs() <= 1,
                "{what}, remapped: frame {frame} shows {shown}, not {expected}"
            );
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
