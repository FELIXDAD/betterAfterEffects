//! The Layer panel's picture while the time moves on faster than the footage is
//! decoded: frames that are not decoded yet come from another thread, an old
//! one never replaces a newer one, and what is drawn over the picture is of
//! the picture's frame.

use super::Patience;
use super::frame_rates::{Scene, movie};
use crate::gpu_preview::GpuPreview;
use crate::layer_panel::LayerPanel;
use bae_model::{FrameRate, PrimPath, Value};
use bae_motion::{query, tracker};
use serde_json::json;
use std::time::Duration;

pub(super) const RATE: FrameRate = FrameRate::FPS_30;
/// Back and forth: the decoder is never at the next one.
pub(super) const JUMPS: [i64; 6] = [20, 4, 16, 1, 22, 9];

/// A scene that knows the greys of a movie, and one with another copy of the
/// movie: nothing of it is decoded yet.
pub(super) fn scenes(dir: &tempfile::TempDir) -> Option<(Scene, Scene)> {
    let gpu = bae_gpu::testing::shared_context()?;
    let known = dir.path().join("known.mp4");
    movie(&known, RATE);
    let mut greys = Scene::new(gpu.clone(), &known, RATE);
    greys.learn_greys(RATE);
    let copy = dir.path().join("copy.mp4");
    std::fs::copy(&known, &copy).unwrap();
    Some((greys, Scene::new(gpu, &copy, RATE)))
}

/// As the window does after each of its frames.
pub(super) fn register(scene: &Scene) {
    for e in scene.registry.snapshot() {
        if e.texture.is_some() {
            scene.registry.set_display_handle(e.id, Some(e.id.raw()));
        }
    }
}

#[test]
fn a_movie_shows_the_frame_of_its_time_without_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let Some((greys, mut s)) = scenes(&dir) else {
        return;
    };
    let asset = s.asset.clone();
    let comp = s.comp("Followed", RATE);
    let layer = s.layer(&comp, "footage", &asset);
    s.h.resources.insert(s.gpu.clone());
    s.h.resources.insert(s.registry.clone());
    let mut preview = GpuPreview::new(&s.h.resources, &s.h.ctx).unwrap();
    preview.never_waits = true;
    preview.keep_shown = true;
    let draw = |s: &Scene, preview: &mut GpuPreview, frame| {
        register(s);
        let (resources, stage) = (&s.h.resources, &s.h.stage);
        // (A new one: it has not kept a value from before an edit.)
        let one = bae_anim::Evaluator::new().evaluate_comp(stage, &comp, RATE.frame_to_time(frame));
        preview.frame(resources, stage, &one.unwrap(), [1; 2], None, false);
        let (texture, _) = preview.output()?;
        Some(greys.grey(&texture))
    };
    let mut late = 0;
    for frame in JUMPS {
        let mut patience = Patience::new(None);
        loop {
            let shown = draw(&s, &mut preview, frame).map(|grey| greys.frame_of(grey));
            if shown == Some(frame) {
                break;
            }
            late += 1;
            patience.check(shown, format_args!("frame {frame}"));
            std::thread::sleep(Duration::from_millis(1));
        }
        for _ in 0..5 {
            let shown = draw(&s, &mut preview, frame).map(|grey| greys.frame_of(grey));
            assert_eq!(shown, Some(frame), "it stays");
        }
    }
    // (Which thread draws a frame once it is decoded depends on which is there
    // first.)
    assert!(late > 0, "a decoder was waited for");

    // An edit while the frame has to be decoded again.
    let frame = JUMPS[JUMPS.len() - 1];
    let before = draw(&s, &mut preview, frame).unwrap();
    let half = Value::Float(50.0);
    s.h.run(
        "attr.set",
        json!({"path": layer, "attr": "transform:opacity", "value": half}),
    );
    preview.purge(1);
    let mut patience = Patience::new(None);
    loop {
        let shown = draw(&s, &mut preview, frame);
        if shown.is_some_and(|grey| (2 * grey - before).abs() <= 4) {
            break;
        }
        patience.check(shown, format_args!("half of {before}"));
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The picture and the track point over it are of the same frame, in every
/// frame of the window: while an analysis goes on and while the time is
/// dragged along a recorded track.
#[test]
fn the_track_points_over_the_picture_are_of_its_frame() {
    let center = |frame: i64| [10.0 + 5.0 * frame as f64, 40.0];
    let found = |frame| tracker::Frame {
        time: RATE.frame_to_time(frame),
        points: vec![tracker::Sample {
            center: center(frame),
            confidence: 100.0,
            attach: None,
        }],
    };
    for recorded in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let Some((greys, mut s)) = scenes(&dir) else {
            return;
        };
        let asset = s.asset.clone();
        let comp = s.comp("Followed", RATE);
        let layer = s.layer(&comp, "footage", &asset);
        let track = s.h.run(
            "tracker.create",
            json!({"layer": layer, "center": center(0)}),
        );
        let track = PrimPath::new(track.as_str().unwrap()).unwrap();
        s.h.resources.insert(s.gpu.clone());
        s.h.resources.insert(s.registry.clone());
        crate::tracker::show_for_test(&mut s.h.resources, track.clone());
        if recorded {
            let frames: Vec<_> = (0..24).map(found).collect();
            s.h.run(
                "tracker.record",
                json!({"tracker": track, "frames": frames}),
            );
        }
        let find = (!recorded).then(|| {
            let on = (&comp, &layer, &track);
            crate::tracker::analyze_for_test(&s.h.resources, &s.h.stage, on)
        });
        let info = query::comp_info(&s.h.stage, &comp).unwrap();
        {
            let session = s.h.session();
            let mut session = session.lock();
            session.open_comp(&comp);
            session.layer_panel = Some(layer);
        }
        let mut panel = LayerPanel::new(None);
        let mut late = 0;
        for frame in JUMPS {
            match &find {
                Some(find) => find(found(frame)),
                None => {
                    let time = RATE.frame_to_time(frame);
                    s.h.session().lock().set_time(&info, time);
                }
            }
            let mut patience = Patience::new(None);
            loop {
                register(&s);
                s.h.frame("layer", &mut panel, Vec::new());
                let shown = panel.shown_for_test(&s.registry).map(|(texture, point)| {
                    let picture = greys.frame_of(greys.grey(&texture));
                    let point = point.map(|p| [p.x, p.y]);
                    assert_eq!(
                        point,
                        Some(center(picture)),
                        "over frame {picture}, on the way to {frame} (recorded: {recorded})"
                    );
                    picture
                });
                if shown == Some(frame) {
                    break;
                }
                late += u32::from(shown.is_some());
                patience.check(shown, format_args!("frame {frame}"));
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert!(late > 0, "no picture was ever late here");
    }
}

/// One frame of the window with the Layer panel at `frame`: which frame the
/// picture in it is of.
fn draw(s: &Scene, greys: &Scene, panel: &mut LayerPanel, frame: i64) -> Option<i64> {
    let session = s.h.session();
    let comp = session.lock().active_comp.clone().unwrap();
    let info = query::comp_info(&s.h.stage, &comp).unwrap();
    session.lock().set_time(&info, RATE.frame_to_time(frame));
    register(s);
    s.h.frame("layer", panel, Vec::new());
    let (texture, _) = panel.shown_for_test(&s.registry)?;
    Some(greys.frame_of(greys.grey(&texture)))
}

/// The layer of the scene's movie, opened in the Layer panel.
fn open(s: &mut Scene) -> [PrimPath; 2] {
    let (comp, asset) = (s.comp("Followed", RATE), s.asset.clone());
    let layer = s.layer(&comp, "footage", &asset);
    reopen(s, [&comp, &layer]);
    [comp, layer]
}

fn reopen(s: &Scene, [comp, layer]: [&PrimPath; 2]) {
    let session = s.h.session();
    let mut session = session.lock();
    session.open_comp(comp);
    session.layer_panel = Some(layer.clone());
}

/// A frame asked for in the background and then passed by: the window has drawn
/// a newer one itself, the late one does not come back over it.
#[test]
fn a_late_picture_does_not_replace_a_newer_one() {
    let dir = tempfile::tempdir().unwrap();
    let Some((greys, mut s)) = scenes(&dir) else {
        return;
    };
    s.h.resources.insert(s.gpu.clone());
    s.h.resources.insert(s.registry.clone());
    open(&mut s);
    let mut panel = LayerPanel::new(None);
    let mut patience = Patience::new(None);
    loop {
        let shown = draw(&s, &greys, &mut panel, 4);
        if shown == Some(4) {
            break;
        }
        patience.check(shown, format_args!("frame 4"));
        std::thread::sleep(Duration::from_millis(1));
    }
    for (late, next) in [(20, 12), (16, 9)] {
        draw(&s, &greys, &mut panel, late);
        assert_eq!(draw(&s, &greys, &mut panel, 4), Some(4));
        // The background gets done with the late one.
        std::thread::sleep(Duration::from_millis(100));
        let shown = draw(&s, &greys, &mut panel, next);
        assert!(
            shown == Some(4) || shown == Some(next),
            "{shown:?} after 4, on the way to {next}"
        );
    }
}

/// Another project with a layer in the same place: its own picture or none,
/// never the last project's.
#[test]
fn another_project_does_not_show_the_picture_of_the_last_one() {
    let dir = tempfile::tempdir().unwrap();
    let Some((greys, mut s)) = scenes(&dir) else {
        return;
    };
    let file = dir.path().join("another").join("copy.mp4");
    std::fs::create_dir(file.parent().unwrap()).unwrap();
    std::fs::copy(dir.path().join("copy.mp4"), &file).unwrap();
    let mut another = Scene::new(s.gpu.clone(), &file, RATE);
    let [comp, layer] = open(&mut s);
    assert_eq!(open(&mut another), [comp.clone(), layer.clone()]);
    s.h.resources.insert(s.gpu.clone());
    s.h.resources.insert(s.registry.clone());
    let mut panel = LayerPanel::new(None);
    let mut last = None;
    for frame in [20, 4] {
        reopen(&s, [&comp, &layer]);
        let mut patience = Patience::new(None);
        loop {
            let shown = draw(&s, &greys, &mut panel, frame);
            if shown == Some(frame) {
                break;
            }
            assert!(
                shown.is_none() || shown != last,
                "still the last project's frame {last:?}"
            );
            patience.check(shown, format_args!("frame {frame}"));
            std::thread::sleep(Duration::from_millis(1));
        }
        last = Some(frame);
        std::mem::swap(&mut s.h.stage, &mut another.h.stage);
        s.h.session().replace_project();
    }
}
