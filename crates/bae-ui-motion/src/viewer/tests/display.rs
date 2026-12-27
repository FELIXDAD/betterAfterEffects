//! Show Channel, Exposure, Region of Interest and snapshots.

use super::*;

/// Show Channel shortcuts toggle back to RGB (Alt+Shift+4 is RGB Straight);
/// with Region of Interest on and no region, a drag draws one and the tools
/// leave it alone.
#[test]
fn show_channel_toggles_and_a_drag_draws_the_region_of_interest() {
    use crate::viewer::display::SHOW_CHANNEL;
    let mut h = H::new();
    h.action_with(SHOW_CHANNEL, json!({"channel": "red", "colorize": false}));
    assert_eq!(h.viewer.display.channel, 1);
    h.action_with(SHOW_CHANNEL, json!({"channel": "red", "colorize": false}));
    assert_eq!(h.viewer.display.channel, 0, "again: RGB");
    h.action_with(SHOW_CHANNEL, json!({"channel": "alpha", "colorize": true}));
    assert_eq!(h.viewer.display.channel, 5, "RGB Straight");
    h.viewer.display.roi_on = true;
    h.frame(Vec::new(), Modifiers::NONE);
    let r = h.drag((100.0, 50.0), (300.0, 200.0), Modifiers::NONE);
    assert!(r.invocations.is_empty(), "{:?}", r.invocations);
    assert_eq!(
        h.viewer.display.roi(),
        Some(bae_render::IRect::new(100, 50, 300, 200))
    );
}

/// Fast Previews is Adaptive Resolution in a new viewer and in one saved
/// before the mode was (as in AE); a mode chosen is kept with the viewer.
#[test]
fn fast_previews_default_to_adaptive_resolution_and_a_choice_is_kept() {
    use crate::viewer::display::{FAST_PREVIEWS, Fast};
    assert_eq!(CompositionViewer::new(None).display.fast, Fast::Adaptive);
    let old = json!({"safe": true, "grid": false, "checker": false, "pinned": null});
    assert_eq!(
        CompositionViewer::new(Some(&old)).display.fast,
        Fast::Adaptive
    );
    let mut h = H::new();
    assert_eq!(
        h.viewer.save_state().unwrap()["fast"],
        "adaptive_resolution"
    );
    h.action_with(FAST_PREVIEWS, json!({"mode": "off"}));
    assert_eq!(h.viewer.display.fast, Fast::Off);
    let saved = h.viewer.save_state().unwrap();
    assert_eq!(saved["fast"], "off");
    assert_eq!(CompositionViewer::new(Some(&saved)).display.fast, Fast::Off);
    h.action_with(FAST_PREVIEWS, json!({"mode": "wireframe"}));
    let saved = h.viewer.save_state().unwrap();
    assert_eq!(
        CompositionViewer::new(Some(&saved)).display.fast,
        Fast::Wireframe
    );
}

#[test]
fn a_new_composition_viewer_can_present_previews_from_disk() {
    previews_from_disk(true);
}

/// With no RAM to spare (a small machine, other programs' memory) frames
/// still go to the disk cache, as in AE.
#[test]
fn previews_reach_the_disk_cache_without_ram_to_spare() {
    previews_from_disk(false);
}

fn previews_from_disk(ram: bool) {
    use bae_gpu::{WarmUp, testing::shared_context, viewport::ViewportTextureRegistry};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    let Some(gpu) = shared_context() else { return };
    let mut h = H::new();
    // At 999 fps a frame must take over 1 ms of GPU time to be stored; a
    // fast GPU draws this one quicker, so renders count as slow (and reads
    // as free).
    h.comp = path(
        &h.run(
            "comp.create",
            json!({"width": 640, "height": 360, "fps": 999.0}),
        )["path"],
    );
    h.session().lock().open_comp(&h.comp);
    let dir = tempfile::tempdir().unwrap();
    let mut p = bae_prefs::Preferences::default();
    p.set(
        "disk.disk_cache_folder",
        dir.path().to_string_lossy().as_ref(),
    );
    p.set(bae_prefs::keys::DISK_LIMIT_GB, 1);
    if !ram {
        p.set(bae_prefs::keys::RAM_RESERVED_GB, 1024);
    }
    let prefs = Arc::new(bae_prefs::PrefsStore::new(p));
    let cache = bae_ui_panels::disk_frames::DiskFrames::new(dir.path().to_path_buf(), &prefs);
    cache.run(&gpu).unwrap();
    cache.assume_free_reads();
    cache.assume_slow_renders();
    let registry = Arc::new(ViewportTextureRegistry::new());
    h.resources.insert(registry.clone());
    h.resources.insert(prefs);
    h.resources.insert(gpu);
    h.resources.insert(cache.clone());
    // Frames that differ: a still frame comes from the layered cache at once
    // and is not worth storing.
    let solid = h.layer("solid");
    h.run(
        "attr.set_expression",
        json!({"path": solid, "attr": "transform:rotation", "source": "time*1000"}),
    );
    // Only a bound for a hang: every wait below is for a condition.
    let deadline = crate::tests::hang_deadline();
    while !cache.enabled() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    for reopen in [false, true] {
        h.viewer = CompositionViewer::new(None);
        loop {
            for slot in registry.snapshot() {
                if slot.texture.is_some() && slot.display_handle.is_none() {
                    registry.set_display_handle(slot.id, Some(slot.id.raw()));
                }
            }
            h.frame(Vec::new(), Modifiers::NONE);
            let presented=h.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Mesh(m) if matches!(m.texture_id,egui::TextureId::User(_))));
            // First the frame is stored: listed in the index, not just on
            // disk (a save writes the file before it lists it, and a viewer
            // that asks in between renders the frame instead and never
            // reads it). Then a new viewer reads it back.
            let ready = if reopen {
                cache.reads() > 0
            } else {
                cache.stored() > 0
            };
            if ready && presented {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "disk viewer reopen={reopen}, ready={ready}, presented={presented}, stored={}, reads={}, enabled={}, slots={}",
                cache.stored(),
                cache.reads(),
                cache.enabled(),
                registry.snapshot().len()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Fast Previews (Cmd/Ctrl+Alt+1, 2, 5), Draft 3D (Cmd/Ctrl+Alt+4) and View ▸
/// Show Layer Controls.
#[test]
fn fast_previews_modes_and_show_layer_controls() {
    use crate::viewer::display::{FAST_PREVIEWS, Fast};
    let mut h = H::new();
    h.action_with(FAST_PREVIEWS, json!({"mode": "wireframe"}));
    assert_eq!(h.viewer.display.fast, Fast::Wireframe);
    // Draft 3D (Cmd/Ctrl+Alt+4) is the comp's switch, not a viewer mode: the
    // comp's previews draw without shadows or depth of field (the lights stay, as in
    // AE), its renders keep them.
    h.layer("light");
    let r = h.action_with(FAST_PREVIEWS, json!({"mode": "draft_3d"}));
    h.apply(&r);
    assert_eq!(h.viewer.display.fast, Fast::Wireframe);
    assert!(crate::viewer::display::draft_3d(&h.stage, &h.comp));
    let ec = bae_anim::evaluate_comp(&h.stage, &h.comp, bae_model::Time::ZERO).unwrap();
    let convert = |purpose| {
        bae_render::AnimEvaluator::new(None)
            .with_purpose(purpose)
            .convert(&h.stage, &ec, 0)
            .unwrap()
    };
    let draft = convert(bae_render::RenderPurpose::Preview).lights;
    assert_eq!(draft.len(), 1);
    assert!(!draft[0].casts_shadows);
    assert_eq!(convert(bae_render::RenderPurpose::Final).lights.len(), 1);
    h.action_with(FAST_PREVIEWS, json!({"mode": "adaptive_resolution"}));
    assert_eq!(h.viewer.display.fast, Fast::Adaptive);
    assert!(h.session().lock().view_options.layer_controls);
    tool_action(&h, "motion.view.show_layer_controls", json!({}));
    assert!(!h.session().lock().view_options.layer_controls);
    // The tools still work with the controls hidden.
    let a = h.solid([100.0, 100.0], [320.0, 180.0]);
    h.select(&[&a]);
    h.frame(Vec::new(), Modifiers::NONE);
    let r = h.drag((320.0, 180.0), (340.0, 180.0), Modifiers::NONE);
    h.apply(&r);
    assert!(close3(h.v3(&a, "transform:position"), [340.0, 180.0, 0.0]));
}

#[test]
fn zoom_quality_changes_the_displayed_gpu_texture_in_playback_and_at_rest() {
    use bae_gpu::{testing::shared_context, viewport::ViewportTextureRegistry, wgpu::FilterMode};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    let Some(gpu) = shared_context() else {
        return;
    };
    let mut h = H::new();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let store = Arc::new(bae_prefs::PrefsStore::default());
    h.resources.insert(gpu);
    h.resources.insert(registry.clone());
    h.resources.insert(store.clone());
    h.viewer = CompositionViewer::new(None);
    h.layer("solid");
    let show = |h: &mut H, setting: &str, expected| {
        let mut p = (*store.current()).clone();
        p.set("previews.zoom_quality", setting);
        store.set(p).unwrap();
        let deadline = crate::tests::hang_deadline();
        loop {
            for slot in registry.snapshot() {
                if slot.texture.is_some() && slot.display_handle.is_none() {
                    registry.set_display_handle(slot.id, Some(slot.id.raw()));
                }
            }
            h.frame(Vec::new(), Modifiers::NONE);
            if h.shapes.iter().any(|s| {
                let egui::Shape::Mesh(m) = &s.shape else {
                    return false;
                };
                let egui::TextureId::User(handle) = m.texture_id else {
                    return false;
                };
                registry.snapshot().iter().any(|s| {
                    s.display_handle == Some(handle)
                        && s.texture.as_ref().is_some_and(|t| t.filter == expected)
                })
            }) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "viewer did not display {expected:?} for {setting}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    show(&mut h, "faster", FilterMode::Nearest);
    show(
        &mut h,
        "more_accurate_except_ram_preview",
        FilterMode::Linear,
    );
    let info = query::comp_info(&h.stage, &h.comp).unwrap();
    h.session().lock().play(&info);
    show(
        &mut h,
        "more_accurate_except_ram_preview",
        FilterMode::Nearest,
    );
    show(&mut h, "more_accurate", FilterMode::Linear);
}

/// Exposure (the bar's number) goes into the displayed image; the button
/// next to it resets it (AE's Adjust / Reset Exposure).
#[test]
fn exposure_shows_and_resets_from_the_bar() {
    let mut h = H::new();
    h.viewer.display.exposure = 1.5;
    h.frame(Vec::new(), Modifiers::NONE);
    assert_eq!(h.viewer.display.render().exposure, 1.5);
    let reset = h
        .labeled("Reset Exposure")
        .expect("the Reset Exposure button");
    h.move_to(reset, Modifiers::NONE, Vec::new());
    h.pointer_button(reset, true, Modifiers::NONE);
    h.pointer_button(reset, false, Modifiers::NONE);
    assert_eq!(h.viewer.display.exposure, 0.0);
}

/// AE: Reset Exposure sets it to 0; clicked again it returns to the value it
/// reset.
#[test]
fn reset_exposure_toggles_back_to_the_last_value() {
    let mut h = H::new();
    let d = &mut h.viewer.display;
    d.exposure = 1.5;
    d.toggle_exposure();
    assert_eq!(d.exposure, 0.0);
    d.toggle_exposure();
    assert_eq!(d.exposure, 1.5);
}

/// AE: with Caps Lock on the viewer stops refreshing and says so in a red bar.
#[test]
fn caps_lock_freezes_the_viewer_with_a_red_bar() {
    let mut h = H::new();
    let locks = bae_ui::keylocks::KeyLocks::default();
    h.resources.insert(locks.clone());
    let bar_shown = |h: &H| {
        fn has(shape: &egui::Shape, text: &str) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.text() == text,
                egui::Shape::Vec(v) => v.iter().any(|s| has(s, text)),
                _ => false,
            }
        }
        let text = bae_ui::tr("Refresh Disabled (release Caps Lock to refresh view)");
        h.shapes.iter().any(|s| has(&s.shape, text))
    };
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(!bar_shown(&h));
    locks.set_caps_lock(true);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(bar_shown(&h));
    locks.set_caps_lock(false);
    h.frame(Vec::new(), Modifiers::NONE);
    assert!(!bar_shown(&h));
}
