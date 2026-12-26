//! How long the interface stands still the first time something needs a
//! shader that is not compiled yet: adding an effect, layer styles, a 3D
//! model, turning the view.
//!
//! ```text
//! cargo test --release -p bae-shell --lib first_use -- --ignored --nocapture
//! ```
//!
//! `BAE_FIRST_WAIT=1` measures a thread that may wait for a shader, as other
//! tests' does; the app's UI thread may not
//! ([`bae_render::set_interactive_thread`]).

use super::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[test]
#[ignore = "measurement"]
fn first_use() {
    let wait = std::env::var_os("BAE_FIRST_WAIT").is_some();
    bae_render::set_interactive_thread(!wait);
    let mut app = Gui::with_app(crate::app_builder().build());
    assert!(app.with_gpu());
    app.app
        .insert_resource(Arc::new(bae_gpu::viewport::ViewportTextureRegistry::new()));
    let mut h = gui_with(app);
    // Something got ready in the background: the picture was drawn without it.
    let prepared = Arc::new(AtomicU32::new(0));
    bae_gpu::warm_up::set_redraw({
        let prepared = prepared.clone();
        move || {
            prepared.fetch_add(1, Ordering::Relaxed);
        }
    });
    // Draws the interface for a while: the slowest frame, and how many took
    // longer than a tenth of a second.
    let run = |h: &mut Ui, seconds: f64| {
        let start = Instant::now();
        let mut frames = Vec::new();
        while start.elapsed().as_secs_f64() < seconds {
            let at = Instant::now();
            frame(h);
            frames.push(at.elapsed());
            std::thread::sleep(Duration::from_millis(5));
        }
        let slow = frames.iter().filter(|f| f.as_millis() >= 100).count();
        (frames.into_iter().max().unwrap(), slow)
    };
    let step = |h: &mut Ui, name: &str, act: &mut dyn FnMut(&mut Ui)| {
        prepared.store(0, Ordering::Relaxed);
        let at = Instant::now();
        act(h);
        frame(h);
        let command = at.elapsed();
        let (slowest, slow) = run(h, 6.0);
        println!(
            "{name:<24} {:>8.1} ms with its first frame, then {:>8.1} ms at most, {slow} over 100 ms, {} got ready",
            command.as_secs_f64() * 1e3,
            slowest.as_secs_f64() * 1e3,
            prepared.load(Ordering::Relaxed),
        );
    };
    new_comp(&mut h);
    let on = |h: &mut Ui, id: &str, mut params: serde_json::Value| {
        let layer = h.state().layers()[0].clone();
        params["layers"] = serde_json::json!([layer]);
        h.state_mut().dispatch(Invocation::with_params(id, params));
    };
    step(&mut h, "a shape layer", &mut |h| {
        assert!(add_layer(h, "shape:rect"));
    });
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui::action::ids::OPEN_PANEL,
        serde_json::json!({"id": "effect_controls"}),
    ));
    // Another view than the active camera, and the histogram of Levels, are
    // drawn by the interface itself.
    step(&mut h, "Levels", &mut |h| {
        on(
            h,
            "effect.apply",
            serde_json::json!({"match_name": "ADBE Pro Levels2"}),
        );
    });
    step(&mut h, "Custom View 1", &mut |h| {
        h.state_mut().dispatch(Invocation::with_params(
            "motion.view.switch_3d_view",
            serde_json::json!({"view": "custom_1"}),
        ));
    });
    step(&mut h, "all layer styles", &mut |h| {
        on(
            h,
            "layer.styles",
            serde_json::json!({"operation": "show_all"}),
        );
    });
    for effect in [
        "CSSnowfall",
        "ADBE Glo2",
        "ADBE Fractal Noise",
        "ADBE Turbulent Displace",
    ] {
        step(&mut h, effect, &mut |h| {
            let before = h.state().stage().revision();
            on(h, "effect.apply", serde_json::json!({"match_name": effect}));
            assert_ne!(h.state().stage().revision(), before, "{effect}");
        });
    }
    step(&mut h, "an adjustment layer", &mut |h| {
        assert!(add_layer(h, "motion.layer.new.adjustment"));
    });
    step(&mut h, "a cube", &mut |h| {
        h.state_mut().dispatch(Invocation::with_params(
            "motion.layer.new_3d_shape",
            serde_json::json!({"shape": "cube"}),
        ));
    });
    step(&mut h, "dragging the cube", &mut |h| {
        let layer = h.state().layers()[0].clone();
        for i in 0..20 {
            h.state_mut().dispatch(Invocation::with_params(
                "attr.set",
                serde_json::json!({"path": layer, "attr": "transform:position",
                    "value": {"type": "vec3", "value": [500.0 + f64::from(i), 400.0, 0.0]}}),
            ));
            frame(h);
        }
    });
    println!("{} layers at the end", h.state().layers().len());
    bae_render::set_interactive_thread(false);
}
