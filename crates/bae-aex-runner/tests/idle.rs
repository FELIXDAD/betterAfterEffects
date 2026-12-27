//! BAE goes on while a plug-in takes long for its idle hooks, with one of BAE's own
//! (`examples/takes_memory.rs`).

mod takes_memory;

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use bae_model::{PrimPath, Time};
use bae_plugin::Notices;
use bae_render::graph::CompFrames;
use bae_render::{LayerContent, RenderComp, RenderError, RenderLayer, RenderRequest, Renderer};
use takes_memory::Installed;

/// The hook takes that long, and has a script run then.
const TAKES: Duration = Duration::from_millis(1500);

struct Still(RenderComp);

impl CompFrames for Still {
    fn comp_at(&mut self, _: &PrimPath, _: Time) -> Result<Option<RenderComp>, RenderError> {
        Ok(Some(self.0.clone()))
    }
}

#[test]
fn bae_goes_on_while_an_idle_hook_takes_long() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    // This is the thread the window is on.
    let (woken, wakes) = channel();
    let woken = std::sync::Mutex::new(woken);
    bae_aex::effect::scripts::run_here(move || woken.lock().unwrap().send(()).unwrap());
    let takes = TAKES.as_millis().to_string();
    let set = [("BAE_TAKES_MEMORY_IDLE", takes.as_str())];
    let installed = Installed::new(&set, &Notices::default());
    let mut renderer = Renderer::new(gpu.clone());
    renderer.sync_effects(&installed.registries.effects);
    let path = PrimPath::new("/comp/layers/solid").unwrap();
    let mut comp = |red: f32, whole: bool| {
        let color = [red, 0.5, 0.25, 1.0];
        let (width, height) = (64, 32);
        let content = LayerContent::Solid {
            color,
            width,
            height,
        };
        let mut layer = RenderLayer::new(path.clone(), content);
        layer.effects = vec![installed.taking(1)];
        let mut comp = RenderComp::new(PrimPath::new("/comp").unwrap(), width, height);
        comp.layers = vec![layer];
        let began = Instant::now();
        let mut frames = Still(comp.clone());
        let request = RenderRequest::default();
        let frame = renderer.render_frame_with(&comp, &request, Some(&mut frames));
        // (An incomplete frame is no picture: the viewer keeps the one before.)
        let frame = frame.unwrap();
        if whole {
            let picture = renderer.read_rgba8(&frame, Default::default());
            let is = f32::from(picture.unwrap().data[0]) / 255.0;
            assert!((is - red).abs() < 0.02, "{is}");
        }
        began.elapsed()
    };
    let drawn = || installed.drew().len();
    comp(0.2, true);
    assert_eq!(drawn(), 1);
    bae_render::set_interactive_thread(true);

    let mut scripts = Vec::new();
    let mut idle = |stamp: u64| {
        let began = Instant::now();
        bae_aex::effect::idle(None, stamp, &mut |plugin, source| {
            scripts.push(format!("{plugin}: {source}"));
            (Ok("126.2".into()), 8)
        });
        assert!(began.elapsed() < TAKES / 3, "{:?}", began.elapsed());
        scripts.len()
    };
    let began = Instant::now();
    assert_eq!(idle(7), 0);
    // (Before the hook begins a frame is drawn as ever.)
    std::thread::sleep(TAKES / 5);
    // It would wait for the plug-in, which waits for this thread: not drawn yet.
    let took = comp(0.4, false);
    assert!(took < TAKES / 3, "{took:?}");
    assert_eq!(drawn(), 1);
    // The script is there once the hook has asked for it, and then the hook is done.
    wakes.recv_timeout(10 * TAKES).unwrap();
    assert!(began.elapsed() >= TAKES, "{:?}", began.elapsed());
    assert_eq!(idle(7), 1);
    wakes.recv_timeout(10 * TAKES).unwrap();
    comp(0.4, true);
    assert_eq!(drawn(), 2);
    // What the script made of the project it knows: it is not asked again.
    assert_eq!(idle(8), 1);
    assert!(wakes.recv_timeout(TAKES / 3).is_err());
}
