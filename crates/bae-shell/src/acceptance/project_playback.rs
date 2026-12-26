//! Plays a project's composition in the app as it is on screen: the viewer,
//! the session's clock and Space, a frame of the interface for each refresh.
//!
//! ```text
//! BAE_PLAY_PROJECT=/path/project.bae BAE_PLAY_COMP="Main" \
//!     cargo test -p bae-shell --lib project_playback -- --ignored --nocapture
//! ```
//!
//! The first composition whose name contains `BAE_PLAY_COMP`; its work area,
//! or `BAE_PLAY_START` (0) and `BAE_PLAY_SECONDS` in seconds; `BAE_PLAY_HZ`
//! (60) refreshes a second; `BAE_PLAY_PASSES` (3) times over the range.

use super::*;
use std::time::{Duration, Instant};

pub(super) fn number(name: &str) -> Option<f64> {
    std::env::var(name).ok().map(|v| v.parse().unwrap())
}

/// The picture of the comp in the frame of the interface drawn last: the
/// texture with the largest area on it.
pub(super) fn picture(
    h: &Ui,
    registry: &bae_gpu::viewport::ViewportTextureRegistry,
) -> Option<u64> {
    fn largest(shape: &egui::Shape, best: &mut Option<(f32, u64)>, ids: &[u64]) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| largest(s, best, ids)),
            egui::Shape::Mesh(mesh) => {
                if let egui::TextureId::User(id) = mesh.texture_id
                    && ids.contains(&id)
                {
                    let area = mesh.calc_bounds().area();
                    if best.is_none_or(|(a, _)| area > a) {
                        *best = Some((area, id));
                    }
                }
            }
            egui::Shape::Rect(rect) => {
                if let egui::TextureId::User(id) = rect.fill_texture_id()
                    && ids.contains(&id)
                {
                    let area = rect.rect.area();
                    if best.is_none_or(|(a, _)| area > a) {
                        *best = Some((area, id));
                    }
                }
            }
            _ => {}
        }
    }
    let ids: Vec<u64> = registry
        .snapshot()
        .iter()
        .filter(|e| e.label.contains("frame"))
        .filter_map(|e| e.display_handle)
        .collect();
    let mut best = None;
    for clipped in &h.output().shapes {
        largest(&clipped.shape, &mut best, &ids);
    }
    best.map(|(_, id)| id)
}

#[test]
#[ignore = "measurement: BAE_PLAY_PROJECT"]
fn project_playback() {
    let path = std::env::var("BAE_PLAY_PROJECT").expect("BAE_PLAY_PROJECT");
    let name = std::env::var("BAE_PLAY_COMP").unwrap_or_default();
    let passes = number("BAE_PLAY_PASSES").unwrap_or(3.0) as usize;
    let refresh = Duration::from_secs_f64(1.0 / number("BAE_PLAY_HZ").unwrap_or(60.0));
    let mut app = Gui::new();
    assert!(app.with_gpu());
    let registry = Arc::new(bae_gpu::viewport::ViewportTextureRegistry::new());
    app.app.insert_resource(registry.clone());
    let mut h = gui_with(app);
    h.state_mut().dispatch(Invocation::with_params(
        ids::OPEN_PROJECT,
        serde_json::json!({ "path": path }),
    ));
    settle(&mut h);
    let info = bae_motion::query::comps(h.state().stage())
        .iter()
        .filter_map(|c| bae_motion::query::comp_info(h.state().stage(), c))
        .find(|c| c.name.contains(&name))
        .expect("no such composition");
    if let Some(seconds) = number("BAE_PLAY_SECONDS") {
        let start = number("BAE_PLAY_START").unwrap_or(0.0);
        h.state_mut().dispatch(Invocation::with_params(
            "comp.set_work_area",
            serde_json::json!({"comp": info.path,
                "start": bae_model::Time::from_seconds(start),
                "end": bae_model::Time::from_seconds(start + seconds)}),
        ));
    }
    h.state().session().lock().open_comp(&info.path);
    settle(&mut h);
    let info = bae_motion::query::comp_info(h.state().stage(), &info.path).unwrap();
    let area = info.work_area;
    h.state().session().lock().set_time(&info, area.start);
    let frames = info.frame_rate.time_to_frame(area.duration());
    println!(
        "{}: {}x{} at {:.2} frames/s, {frames} frames",
        info.name,
        info.width,
        info.height,
        info.frame_rate.as_f64()
    );
    // The first picture, and what the app does once after opening.
    let opened = Instant::now();
    while picture(&h, &registry).is_none() || opened.elapsed() < Duration::from_secs(2) {
        frame(&mut h);
        std::thread::sleep(Duration::from_millis(4));
        assert!(opened.elapsed() < Duration::from_secs(120), "no picture");
    }
    let cached = |h: &Ui| {
        let stage = h.state().stage();
        let session = h.state().session();
        let session = session.lock();
        let spans = session.cached_frames(&info.path, stage.revision());
        let count = |s: &bae_model::TimeRange| info.frame_rate.time_to_frame(s.duration());
        (spans.iter().map(count).sum::<i64>(), spans.len())
    };
    println!("before: {} of {frames} frames cached", cached(&h).0);
    // Dialogs about the project (missing fonts, footage) come first.
    for _ in 0..5 {
        if h.state().is_playing() {
            break;
        }
        key(&mut h, Modifiers::NONE, Key::Escape);
        key(&mut h, Modifiers::NONE, Key::Space);
    }
    assert!(h.state().is_playing(), "Space did not play");
    let mut next = Instant::now();
    for pass in 1..=passes {
        let start = Instant::now();
        let (mut shown, mut longest, mut slowest) = (0i64, Duration::ZERO, Duration::ZERO);
        let (mut last, mut since) = (picture(&h, &registry), Instant::now());
        let (mut used, mut scale) = (0u64, 1.0f64);
        let mut at = h.state().now();
        let mut full = None;
        // Pictures that stayed longer than two of the comp's: which, how long.
        let mut stalls: Vec<(i64, f64)> = Vec::new();
        let two = 2.0 / info.frame_rate.as_f64();
        loop {
            next = (next + refresh).max(Instant::now());
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            // As the window does for its display.
            let hz = (1000.0 / refresh.as_secs_f64()).round() as u32;
            h.state().session().lock().set_preview_refresh(Some(hz));
            let drawing = Instant::now();
            frame(&mut h);
            slowest = slowest.max(drawing.elapsed());
            let now = h.state().now();
            let wrapped = now < at;
            at = now;
            let seen = picture(&h, &registry);
            if seen.is_some() && seen != last {
                last = seen;
                let stayed = since.elapsed();
                longest = longest.max(stayed);
                if stayed.as_secs_f64() > two * 1.25 {
                    let frame = info.frame_rate.time_to_frame(now - area.start);
                    stalls.push((frame, stayed.as_secs_f64() * 1e3));
                }
                since = Instant::now();
                if !wrapped {
                    shown += 1;
                }
            }
            used = used.max(bae_media::memory::gpu_memory().map_or(0, |m| m.used));
            scale = scale.min(bae_media::memory::cache_scale());
            if full.is_none() && cached(&h).0 == frames {
                full = Some(start.elapsed().as_secs_f64());
            }
            if wrapped {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(900),
                "pass {pass} never ended"
            );
        }
        let (in_ram, pieces) = cached(&h);
        // Frames are drawn ahead of the playhead: how fast they could be.
        if let Some(full) = full.filter(|_| pass == 1) {
            println!(
                "all frames cached after {full:.2} s: {:.1} a second",
                frames as f64 / full
            );
        }
        // The first frame of a pass shows with the wrap that ends the last.
        let shown = (shown + 1).min(frames);
        println!(
            "pass {pass}: {:.2} s for {:.2} s, {shown} pictures, {} skipped, the longest {:.0} ms; {in_ram} frames ({:.0} %) cached in {pieces} pieces, budget {} MiB; GPU memory {} MiB, caches at {:.2}; slowest frame of the interface {:.0} ms",
            start.elapsed().as_secs_f64(),
            area.duration().as_seconds(),
            frames - shown,
            longest.as_secs_f64() * 1e3,
            in_ram as f64 / frames as f64 * 100.0,
            bae_media::memory::preview_ram().budget() >> 20,
            used >> 20,
            scale,
            slowest.as_secs_f64() * 1e3,
        );
        if !stalls.is_empty() {
            let each: Vec<_> = stalls
                .iter()
                .map(|(f, ms)| format!("{f} after {ms:.0}"))
                .collect();
            println!(
                "pass {pass}: frames that came late (ms): {}",
                each.join(", ")
            );
        }
    }
}
