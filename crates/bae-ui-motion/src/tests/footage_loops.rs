//! Interpret Footage's "Loop": the frames BAE shows against those AE 26.2.1
//! shows of the same footage, 8 frames of which frame `n` is grey 20 × (n + 1).
//! What is between two of them is a mix of both.

use super::frame_rates::Scene;
use bae_model::{FrameRate, PrimPath, Time};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const FRAMES: u8 = 8;
/// What AE shows where the layer has ended.
const NONE: f64 = -1.0;

/// A sequence of 16 × 16 pictures; its first file.
fn sequence(dir: &Path) -> PathBuf {
    pictures(dir, 0)
}

/// Those of [`sequence`], `lighter`.
fn pictures(dir: &Path, lighter: u8) -> PathBuf {
    for n in 0..FRAMES {
        let file = std::fs::File::create(dir.join(format!("f_{n:03}.png"))).unwrap();
        let mut png = png::Encoder::new(file, 16, 16);
        png.set_color(png::ColorType::Rgb);
        let mut png = png.write_header().unwrap();
        png.write_image_data(&[20 * (n + 1) + lighter; 16 * 16 * 3])
            .unwrap();
    }
    dir.join("f_000.png")
}

/// The frames of [`sequence`] as a GIF at 10 fps, uncompressed: with codes of a
/// byte each, cleared before they would need a ninth bit.
fn gif(path: &Path) {
    let mut out = b"GIF89a".to_vec();
    out.extend([16, 0, 16, 0, 0xF6, 0, 0]);
    for n in 0..128 {
        out.extend([20 * (n % FRAMES + 1); 3]);
    }
    for n in 0..FRAMES {
        out.extend([0x21, 0xF9, 4, 0, 10, 0, 0, 0]);
        out.extend([0x2C, 0, 0, 0, 0, 16, 0, 16, 0, 0, 7]);
        let mut codes = Vec::new();
        for pixels in [[n; 64]; 4] {
            codes.push(128);
            codes.extend(pixels);
        }
        codes.push(129);
        for block in codes.chunks(255) {
            out.push(block.len() as u8);
            out.extend(block);
        }
        out.push(0);
    }
    out.push(0x3B);
    std::fs::write(path, out).unwrap();
}

impl Scene {
    fn looped(&mut self, count: i64) {
        let items = [self.asset.clone()];
        self.h.run(
            "footage.interpret",
            json!({"items": items, "loop_count": count}),
        );
    }

    fn set(&mut self, path: &PrimPath, attr: &str, value: Value) {
        self.h.run(
            "attr.set",
            json!({"path": path, "attr": attr, "value": value}),
        );
    }

    fn set_time(&mut self, path: &PrimPath, attr: &str, seconds: f64) {
        let value = json!({"type": "time", "value": Time::from_seconds(seconds)});
        self.set(path, attr, value);
    }

    /// `comp` shows `want` from its frame `first` on. (Frame Mix weighs frames
    /// within 0.02 of what AE does, here of up to seven frames' difference.)
    fn shows(&mut self, what: &str, comp: &PrimPath, rate: FrameRate, first: i64, want: &[f64]) {
        let got: Vec<f64> = (first..)
            .zip(want)
            .map(|(frame, _)| self.grey_at(comp, rate, frame) as f64 / 20.0 - 1.0)
            .collect();
        let off = if what.starts_with("Frame Mix") {
            0.17
        } else {
            0.1
        };
        let close = got.iter().zip(want).all(|(a, b)| (a - b).abs() <= off);
        assert!(
            close,
            "{what}, from frame {first} on: {got:.2?}, not {want:?}"
        );
    }

    fn out_point(&self, layer: &PrimPath) -> f64 {
        bae_motion::query::layer_timing(&self.h.stage, layer)
            .out_point
            .as_seconds()
    }
}

/// `passes` of all frames, and nothing after them.
fn whole(passes: usize) -> Vec<f64> {
    let one = (0..FRAMES).map(f64::from);
    let all = std::iter::repeat_n(one, passes).flatten();
    all.chain([NONE, NONE]).collect()
}

#[test]
fn footage_that_loops_shows_the_frames_ae_shows() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    use FrameRate as R;
    let dir = tempfile::tempdir().unwrap();
    let first = sequence(dir.path());
    // Every frame of every pass.
    for (rate, passes) in [(R::FPS_24, 3), (R::FPS_23_976, 5), (R::FPS_29_97, 5)] {
        let what = rate.to_string();
        let mut s = Scene::with(gpu.clone(), &first, rate, None);
        s.looped(passes);
        let asset = s.asset.clone();
        let comp = s.comp("Comp", rate);
        let layer = s.layer(&comp, "footage", &asset);
        let end = rate.frame_to_time(8 * passes).as_seconds();
        assert!((s.out_point(&layer) - end).abs() < 1e-6, "{what}");
        s.shows(&what, &comp, rate, 0, &whole(passes as usize));
    }

    // 23.976 fps in a comp of 30.
    let mut s = Scene::with(gpu.clone(), &first, R::FPS_23_976, None);
    s.looped(5);
    let asset = s.asset.clone();
    let comp = s.comp("Of 30", R::FPS_30);
    s.layer(&comp, "footage", &asset);
    let pass = [0., 0., 1., 2., 3., 3., 4., 5., 6., 7., 7.];
    let next = [0., 1., 2., 3., 3., 4., 5., 6., 7., 7.];
    let all = [&pass[..], &next, &next, &next, &next].concat();
    s.shows("23.976 in 30", &comp, R::FPS_30, 0, &all[..50]);

    let rate = R::FPS_24;
    let mut s = Scene::with(gpu.clone(), &first, rate, None);
    s.looped(3);
    let asset = s.asset.clone();
    // Time Remap, as it is when it is turned on: past the end the last frame.
    let comp = s.comp("Remapped", rate);
    let layer = s.layer(&comp, "footage", &asset);
    s.h.run(
        "layer.time_remap",
        json!({"layers": [layer], "enabled": true}),
    );
    s.set_time(&layer, "out_point", 4.0);
    let held = [&whole(3)[..24], &[7.0; 4]].concat();
    s.shows("Time Remap", &comp, rate, 0, &held);
    // Backwards.
    let comp = s.comp("Backwards", rate);
    let layer = s.layer(&comp, "footage", &asset);
    s.h.run("layer.time_reverse", json!({"layers": [layer]}));
    let mut back = whole(3)[..24].to_vec();
    back.reverse();
    s.shows("backwards", &comp, rate, 0, &back);

    // Frame Mix at a quarter of the speed: over a seam, and at both ends.
    let comp = s.comp("Mixed", rate);
    let layer = s.layer(&comp, "footage", &asset);
    let slow = json!({"type": "float", "value": 400.0});
    s.set(&layer, "stretch", slow);
    s.set_time(&layer, "out_point", 4.0);
    let on = json!({"type": "enum", "value": "frame_mix"});
    s.set(&layer, "frame_blending", on);
    let on = json!({"type": "bool", "value": true});
    s.set(&comp, "frame_blending", on);
    let start = [0.06, 0.2, 0.5, 0.81, 0.99, 1.18, 1.5, 1.81, 2.];
    s.shows("Frame Mix", &comp, rate, 0, &start);
    let seam = [
        6., 6.19, 6.49, 6.72, 6.56, 5.61, 3.5, 1.4, 0.45, 0.29, 0.51, 0.81, 0.99,
    ];
    s.shows("Frame Mix", &comp, rate, 24, &seam);
    let end = [6., 6.19, 6.5, 6.81, 6.95, 6.99, 7., 7.];
    s.shows("Frame Mix", &comp, rate, 88, &end);
}

/// The middle of a sequence, three times: each pass is those frames alone.
#[test]
fn part_of_a_sequence_loops_as_that_part() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_24;
    let dir = tempfile::tempdir().unwrap();
    sequence(dir.path());
    let first = dir.path().join("f_002.png");
    let mut s = Scene::with(gpu, &first, rate, Some((2, 4)));
    s.looped(3);
    let asset = s.asset.clone();
    let comp = s.comp("Comp", rate);
    let layer = s.layer(&comp, "footage", &asset);
    assert!((s.out_point(&layer) - 9.0 / 24.0).abs() < 1e-6);
    let want = [2., 3., 4., 2., 3., 4., 2., 3., 4., NONE];
    s.shows("frames 2 to 4", &comp, rate, 0, &want);
    // File > Show Frame File Name says which file is seen.
    let name = |frame| {
        let time = rate.frame_to_time(frame);
        crate::ae_panels::info::frame_file_name(&s.h.stage, &layer, time)
    };
    let names = [0, 2, 3, 8].map(|frame| name(frame).unwrap());
    assert_eq!(names, ["f_002.png", "f_004.png", "f_002.png", "f_004.png"]);
}

/// A proxy plays as often as its own setting says, whatever the item's, and
/// then holds its last frame: here of 30 fps for a movie of 24, half a step
/// lighter.
#[test]
fn a_proxy_of_footage_that_loops_plays_by_its_own_setting() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_24;
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let mut s = Scene::with(gpu, &sequence(dirs[0].path()), rate, None);
    s.looped(3);
    let asset = s.asset.clone();
    let comp = s.comp("Comp", rate);
    let layer = s.layer(&comp, "footage", &asset);
    let small = pictures(dirs[1].path(), 10);
    let options = bae_media::OpenOptions::sequence(FrameRate::FPS_30);
    let opened = bae_media::MediaFormats::builtin().open(&small, &options);
    let attrs: serde_json::Map<String, Value> = opened
        .unwrap()
        .info()
        .asset_attributes()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), serde_json::to_value(v).unwrap()))
        .collect();
    s.h.run(
        "item.set_proxy",
        json!({"items": [asset], "file": {"path": small, "attrs": attrs}}),
    );
    let once = [0.5, 1.5, 2.5, 3.5, 5.5, 6.5, 7.5, 7.5, 7.5, 7.5];
    s.shows("proxy", &comp, rate, 0, &once);
    s.shows("proxy", &comp, rate, 22, &[7.5, 7.5, NONE]);
    let proxy = bae_model::asset::proxy_of(&s.h.stage, &asset).unwrap();
    s.h.run(
        "footage.interpret",
        json!({"items": [proxy], "loop_count": 2}),
    );
    let twice = [
        0.5, 1.5, 2.5, 3.5, 5.5, 6.5, 7.5, 0.5, 2.5, 3.5, 4.5, 5.5, 7.5, 7.5, 7.5,
    ];
    s.shows("proxy twice", &comp, rate, 0, &twice);
    assert!((s.out_point(&layer) - 1.0).abs() < 1e-6);
}

/// What changes with the count, as in AE 26.2.1: the item, layers made from
/// then on, and of the others what they show past the end of the item.
#[test]
fn layers_keep_their_times_when_the_loop_count_changes() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_24;
    let dir = tempfile::tempdir().unwrap();
    let mut s = Scene::with(gpu, &sequence(dir.path()), rate, None);
    let asset = s.asset.clone();
    let comp = s.comp("Comp", rate);
    let old = s.layer(&comp, "footage", &asset);
    s.looped(3);
    assert!((s.out_point(&old) - 1.0 / 3.0).abs() < 1e-6);
    s.set_time(&old, "out_point", 9.0);
    let new = s.layer(&comp, "footage", &asset);
    for (count, ends) in [
        (3, [1.0, 1.0]),
        (1, [1.0 / 3.0, 1.0 / 3.0]),
        (2, [2.0 / 3.0, 2.0 / 3.0]),
        (5, [5.0 / 3.0, 1.0]),
    ] {
        s.looped(count);
        let item = s.h.stage.prim(&asset).unwrap();
        let length = bae_model::asset::item_duration(&item).unwrap().as_seconds();
        assert!((length - count as f64 / 3.0).abs() < 1e-6);
        for (layer, end) in [&old, &new].into_iter().zip(ends) {
            let out = s.out_point(layer);
            assert!((out - end).abs() < 1e-6, "{count} times: {out}, not {end}");
        }
    }
    // Time Remap goes to the end of the last pass, and stops at an earlier one.
    s.looped(3);
    s.h.run(
        "layer.time_remap",
        json!({"layers": [new], "enabled": true}),
    );
    let curve = bae_motion::query::attr_spec(&s.h.stage, &new, "time_remap").unwrap();
    let keys: Vec<_> = curve.keyframes.iter().collect();
    assert_eq!(keys.len(), 2);
    let last = Time::from_seconds(1.0);
    assert_eq!(
        (*keys[1].0, keys[1].1.value.as_time()),
        (last, Some(last)),
        "{keys:?}"
    );
    s.looped(1);
    let comp = s.comp("Alone", rate);
    let layer = s.layer(&comp, "footage", &asset);
    s.looped(3);
    s.set_time(&layer, "out_point", 1.0);
    s.shows("three times", &comp, rate, 6, &[6., 7., 0., 1.]);
    s.looped(1);
    s.shows("once", &comp, rate, 6, &[6., 7., NONE, NONE]);
}

/// Playing a movie that loops, whose frames depend on each other.
#[test]
fn a_movie_that_loops_shows_each_pass_whole() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    for rate in [FrameRate::FPS_23_976, FrameRate::FPS_29_97] {
        let file = dir.path().join(format!("{}.mp4", rate.num));
        super::frame_rates::movie(&file, rate);
        let mut s = Scene::new(gpu.clone(), &file, rate);
        s.learn_greys(rate);
        s.looped(3);
        let asset = s.asset.clone();
        let comp = s.comp("Comp", rate);
        s.layer(&comp, "footage", &asset);
        for (from, to) in [(0, 2), (21, 27), (45, 51), (69, 72)] {
            for frame in from..to {
                assert_eq!(s.shown(&comp, rate, frame), frame % 24, "{rate}: {frame}");
            }
        }
    }
}

/// Footage that loops in a new .aep and back: how often it plays, how long it
/// is, and what its layers keep past its end.
#[test]
fn footage_that_loops_goes_to_ae_and_back() {
    use bae_interop_ae::{aep, export};
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_23_976;
    let dir = tempfile::tempdir().unwrap();
    let mut s = Scene::with(gpu, &sequence(dir.path()), rate, None);
    let asset = s.asset.clone();
    let comp = s.comp("Loops", rate);
    s.looped(5);
    s.layer(&comp, "footage", &asset);
    s.looped(3);
    s.layer(&comp, "footage", &asset);
    let frames = |stage: &bae_model::Stage| {
        let kind = |p: &PrimPath| stage.prim(p)?.value("kind")?.as_str();
        let all = stage.traverse();
        let item = all.iter().find(|p| kind(p) == Some("sequence"));
        let item = stage.prim(item.expect("the sequence")).unwrap();
        let count = item.value("loop").and_then(|n| n.as_f64());
        let comp = bae_motion::query::comps(stage).remove(0);
        let near = |t: Time| rate.time_to_frame(t + Time(rate.frame_duration().0 / 2));
        let mut layers: Vec<_> = bae_motion::query::comp_layers(stage, &comp)
            .iter()
            .map(|layer| {
                let kept = stage.prim(layer).unwrap().value("out_point").cloned();
                let shown = bae_motion::query::layer_timing(stage, layer).out_point;
                [kept.and_then(|t| t.as_time()).unwrap(), shown].map(near)
            })
            .collect();
        layers.sort();
        let length = bae_model::asset::item_duration(&item).unwrap();
        (count, near(length), layers)
    };
    let there_and_back = |stage: &bae_model::Stage| {
        let doc = export::export(stage, &Default::default());
        let bytes = aep::encode(&doc, &|_: &str| None).unwrap();
        let doc = aep::read_aep(&bytes, "loops.aep").unwrap();
        let mut back = bae_model::Stage::new();
        let path = Path::new("loops.aep");
        bae_interop_ae::open_document_into(&doc, path, &mut back, &|_| None).unwrap();
        frames(&back)
    };
    // One layer was made when it played five times, one at three. Once, too.
    for (count, end) in [(3, 24), (1, 8)] {
        s.looped(count);
        let mine = frames(&s.h.stage);
        let layers = vec![[24, end], [40, end]];
        assert_eq!(mine, (Some(count as f64), end, layers));
        assert_eq!(there_and_back(&s.h.stage), mine);
    }
}

#[test]
#[ignore = "GIFs need the decoder component"]
fn a_gif_that_loops_shows_each_pass_whole() {
    let gpu = bae_gpu::testing::shared_context().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("animated.gif");
    gif(&file);
    let source = bae_media::MediaFormats::builtin()
        .open(&file, &Default::default())
        .unwrap();
    let rate = FrameRate::new(10, 1);
    let mut s = Scene::of(gpu, &file, source.info());
    s.looped(3);
    let asset = s.asset.clone();
    let comp = s.comp("Comp", rate);
    let layer = s.layer(&comp, "footage", &asset);
    assert!((s.out_point(&layer) - 2.4).abs() < 1e-6);
    s.shows("GIF", &comp, rate, 0, &whole(3));
}
