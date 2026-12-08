//! The viewer keeps a picture on screen: once it has shown a frame of a comp,
//! no later viewer frame is blank (only the comp's background colour) while
//! the next picture renders — playback starting, looping back, seeking,
//! changing the resolution or editing the comp.

use super::*;
use bae_gpu::{testing::shared_context, viewport::ViewportTextureRegistry};
use bae_model::Time;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The shell's part: textures published by the renderer get display handles.
fn register(registry: &ViewportTextureRegistry) {
    for slot in registry.snapshot() {
        if slot.texture.is_some() && slot.display_handle.is_none() {
            registry.set_display_handle(slot.id, Some(slot.id.raw()));
        }
    }
}

/// Whether the last viewer frame drew a rendered picture.
fn shows_picture(h: &H, registry: &ViewportTextureRegistry) -> bool {
    let shown = registry.snapshot();
    h.shapes.iter().any(|s| {
        let egui::Shape::Mesh(m) = &s.shape else {
            return false;
        };
        let egui::TextureId::User(handle) = m.texture_id else {
            return false;
        };
        shown
            .iter()
            .any(|s| s.display_handle == Some(handle) && s.texture.is_some())
    })
}

/// Viewer frames for `wall` time; the number of them without a picture.
fn blank_frames(h: &mut H, registry: &ViewportTextureRegistry, wall: Duration) -> usize {
    let end = Instant::now() + wall;
    let mut blank = 0;
    while Instant::now() < end {
        register(registry);
        h.frame(Vec::new(), Modifiers::NONE);
        if !shows_picture(h, registry) {
            blank += 1;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    blank
}

#[test]
fn the_viewer_keeps_its_picture_while_the_next_frame_renders() {
    let Some(gpu) = shared_context() else {
        return;
    };
    let mut h = H::new();
    let registry = Arc::new(ViewportTextureRegistry::new());
    h.resources.insert(gpu);
    h.resources.insert(registry.clone());
    h.resources
        .insert(Arc::new(bae_prefs::PrefsStore::default()));
    h.viewer = CompositionViewer::new(None);
    // Half a second at 30 fps, so playback loops back quickly; every frame
    // differs (an expression), and a blur makes each one take a while.
    let comp = path(
        &h.run(
            "comp.create",
            json!({"width": 1920, "height": 1080, "fps": 30.0,
                   "duration": Time::from_seconds(0.5)}),
        )["path"],
    );
    h.comp = comp.clone();
    h.session().lock().open_comp(&comp);
    let solid = h.layer("solid");
    h.run(
        "attr.set_expression",
        json!({"path": solid, "attr": "transform:rotation", "source": "time*90"}),
    );
    // The first picture.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        register(&registry);
        h.frame(Vec::new(), Modifiers::NONE);
        if shows_picture(&h, &registry) {
            break;
        }
        assert!(Instant::now() < deadline, "no first picture");
        std::thread::sleep(Duration::from_millis(5));
    }
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let mut report = Vec::new();
    // Playback: starting, and looping back (several times in 2 s).
    h.session().lock().play(&info);
    report.push((
        "play + loop",
        blank_frames(&mut h, &registry, Duration::from_secs(2)),
    ));
    h.session().lock().stop();
    report.push((
        "stop",
        blank_frames(&mut h, &registry, Duration::from_millis(300)),
    ));
    // Seeking while paused.
    for frame in [7, 2, 12] {
        h.session()
            .lock()
            .set_time(&info, info.frame_rate.frame_to_time(frame));
        report.push((
            "seek",
            blank_frames(&mut h, &registry, Duration::from_millis(300)),
        ));
    }
    // Resolution: Half, Quarter, back to Full.
    for factor in [2, 4, 1] {
        h.run(
            "comp.set_settings",
            json!({"comp": comp, "resolution": [factor, factor]}),
        );
        report.push((
            "resolution",
            blank_frames(&mut h, &registry, Duration::from_millis(300)),
        ));
    }
    // An edit.
    h.run(
        "attr.set",
        json!({"path": comp, "attr": "bg_color",
               "value": Value::Color([0.1, 0.2, 0.3, 1.0])}),
    );
    report.push((
        "edit",
        blank_frames(&mut h, &registry, Duration::from_millis(300)),
    ));
    let blank: Vec<_> = report.iter().filter(|(_, n)| *n > 0).collect();
    assert!(blank.is_empty(), "blank viewer frames: {blank:?}");
}
