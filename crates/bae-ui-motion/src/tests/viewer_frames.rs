//! The Composition viewer while its footage is not decoded: frames it renders
//! itself (Show Channel, Exposure) and the histogram Effect Controls shows never
//! hold the window up, the picture stays until the next one is there, and what
//! comes then is what the window would have drawn.

use super::Patience;
use super::followed_frames::{JUMPS, RATE, register, scenes};
use super::frame_rates::Scene;
use crate::gpu_preview::GpuPreview;
use crate::viewer::CompositionViewer;
use bae_gpu::wgpu;
use bae_model::PrimPath;
use bae_motion::query;
use serde_json::json;
use std::time::Duration;

/// One frame of the window with the comp shown at `frame`: the picture in it.
fn window(s: &Scene, viewer: &mut CompositionViewer, frame: i64) -> Option<wgpu::Texture> {
    let session = s.h.session();
    let comp = session.lock().active_comp.clone().unwrap();
    let info = query::comp_info(&s.h.stage, &comp).unwrap();
    session.lock().set_time(&info, RATE.frame_to_time(frame));
    register(s);
    s.h.frame("composition", viewer, Vec::new());
    viewer.shown_for_test(&s.registry)
}

/// [`window`], until the picture is of `frame`: until then it is one of
/// `earlier`, or there is none if `blank`. How many frames of the window that took.
#[track_caller]
fn reach(
    (s, greys): (&Scene, &Scene),
    viewer: &mut CompositionViewer,
    frame: i64,
    earlier: &[i64],
    blank: bool,
) -> usize {
    let mut patience = Patience::new(None);
    for late in 0.. {
        let shown = window(s, viewer, frame).map(|t| greys.frame_of(greys.grey(&t)));
        if shown == Some(frame) {
            return late;
        }
        assert!(
            shown.map_or(blank, |shown| earlier.contains(&shown)),
            "{shown:?} on the way to {frame}, after {earlier:?}"
        );
        patience.check(shown, format_args!("frame {frame}"));
        std::thread::sleep(Duration::from_millis(1));
    }
    unreachable!()
}

/// A comp of the scene's movie, open in the viewer.
fn open(s: &mut Scene, name: &str) -> [PrimPath; 2] {
    s.h.resources.insert(s.gpu.clone());
    s.h.resources.insert(s.registry.clone());
    let (comp, asset) = (s.comp(name, RATE), s.asset.clone());
    let layer = s.layer(&comp, "footage", &asset);
    s.h.session().lock().open_comp(&comp);
    [comp, layer]
}

#[test]
fn the_picture_stays_until_the_next_one_is_decoded_and_is_then_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let Some((greys, mut s)) = scenes(&dir) else {
        return;
    };
    let [comp, _] = open(&mut s, "Shown");
    let mut viewer = CompositionViewer::new(None);
    // (Only the red of a grey: the same picture.)
    viewer.display_for_test(1, 0.0);
    let mut late = reach((&s, &greys), &mut viewer, 2, &[], true);
    let mut before = 2;
    for frame in JUMPS {
        late += reach((&s, &greys), &mut viewer, frame, &[before], false);
        for _ in 0..5 {
            reach((&s, &greys), &mut viewer, frame, &[], false);
        }
        before = frame;
    }
    assert!(late > 0, "a decoder was waited for");

    // Another exposure of a frame that has to be decoded again.
    let display = viewer.display_for_test(0, 0.5);
    s.h.session().lock().purge += 1;
    let mut reference = GpuPreview::new(&s.h.resources, &s.h.ctx).unwrap();
    reference.display = display;
    let time = RATE.frame_to_time(before);
    let evaluated = bae_anim::Evaluator::new().evaluate_comp(&s.h.stage, &comp, time);
    let (resources, stage) = (&s.h.resources, &s.h.stage);
    let _ = reference.frame(resources, stage, &evaluated.unwrap(), [1; 2], None, false);
    let (wanted, _) = reference.output().unwrap();
    let read = |t: &wgpu::Texture| bae_gpu::transfer::read_texture(&s.gpu, t).unwrap().data;
    let wanted = read(&wanted);
    let mut patience = Patience::new(());
    loop {
        let shown = window(&s, &mut viewer, before).expect("the picture stays");
        if read(&shown) == wanted {
            break;
        }
        patience.check((), "the frame at another exposure");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What the viewer drew itself is older than what the background renderer showed
/// since: it does not come back while the next frame is awaited.
#[test]
fn an_earlier_picture_of_the_viewers_own_does_not_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let Some((greys, mut s)) = scenes(&dir) else {
        return;
    };
    open(&mut s, "Shown");
    let mut viewer = CompositionViewer::new(None);
    for (own, background, next) in [(20, 4, 12), (16, 1, 9)] {
        viewer.display_for_test(1, 0.0);
        reach((&s, &greys), &mut viewer, own, &[1, 4, 9, 12], true);
        viewer.display_for_test(0, 0.0);
        let on_the_way: Vec<_> = (0..=own).collect();
        reach((&s, &greys), &mut viewer, background, &on_the_way, false);
        viewer.display_for_test(1, 0.0);
        reach((&s, &greys), &mut viewer, next, &[background], false);
    }
}

#[test]
fn another_comp_or_project_does_not_show_the_picture_of_the_last_one() {
    let dir = tempfile::tempdir().unwrap();
    let Some((greys, mut s)) = scenes(&dir) else {
        return;
    };
    let file = dir.path().join("another").join("copy.mp4");
    std::fs::create_dir(file.parent().unwrap()).unwrap();
    std::fs::copy(dir.path().join("copy.mp4"), &file).unwrap();
    let mut another = Scene::new(s.gpu.clone(), &file, RATE);
    let [first, _] = open(&mut s, "First");
    let [second, _] = open(&mut s, "Second");
    assert_eq!(open(&mut another, "First")[0], first);
    let mut viewer = CompositionViewer::new(None);
    viewer.display_for_test(1, 0.0);
    for (comp, frame) in [(&first, 20), (&second, 4), (&first, 16)] {
        s.h.session().lock().open_comp(comp);
        reach((&s, &greys), &mut viewer, frame, &[], true);
    }
    std::mem::swap(&mut s.h.stage, &mut another.h.stage);
    s.h.session().replace_project();
    s.h.session().lock().open_comp(&first);
    reach((&s, &greys), &mut viewer, 9, &[], true);
}

/// While the render queue renders the comp shown its picture is in the window, and the
/// viewer draws none of those frames a second time. Who moves the time or changes
/// something sees that.
#[test]
fn the_viewer_draws_nothing_while_the_queue_renders_its_comp() {
    let dir = tempfile::tempdir().unwrap();
    let Some((greys, mut s)) = scenes(&dir) else {
        return;
    };
    let [comp, layer] = open(&mut s, "Shown");
    let queue = crate::render_queue::SharedRenderQueue::default();
    s.h.resources.insert(queue.clone());
    let mut viewer = CompositionViewer::new(None);
    reach((&s, &greys), &mut viewer, 2, &[], true);
    assert!(viewer.asks_for_test());
    let size = wgpu::Extent3d {
        width: 16,
        height: 16,
        depth_or_array_layers: 1,
    };
    let rendered = s.gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let render = |frame| {
        let preview = crate::render_queue::RenderPreview {
            comp: comp.clone(),
            time: RATE.frame_to_time(frame),
            view: rendered.create_view(&wgpu::TextureViewDescriptor::default()),
            size: [16, 16],
            rect: bae_render::IRect::new(0, 0, 16, 16),
        };
        queue.lock().render_for_test(Some(preview));
    };
    for frame in JUMPS {
        render(frame);
        window(&s, &mut viewer, 2);
        assert!(!viewer.asks_for_test(), "frame {frame}");
    }
    // The user goes to another frame: what was there before is, until that is drawn.
    reach((&s, &greys), &mut viewer, 4, &[2], false);
    render(9);
    reach((&s, &greys), &mut viewer, 4, &[], false);
    // The next render: until something is changed.
    queue.lock().render_for_test(None);
    window(&s, &mut viewer, 4);
    render(1);
    window(&s, &mut viewer, 4);
    assert!(!viewer.asks_for_test());
    let change = json!({"path": layer, "attr": "solo", "value": {"type": "bool", "value": true}});
    s.h.run("attr.set", change);
    window(&s, &mut viewer, 4);
    assert!(viewer.asks_for_test());
    // At its end the viewer goes on where it was.
    render(2);
    queue.lock().render_for_test(None);
    reach((&s, &greys), &mut viewer, 1, &[4], false);
}

/// The histogram of what reaches an effect is of the time shown, and the window
/// draws no frame for it.
#[test]
fn the_histogram_of_an_effect_is_taken_beside_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let Some((greys, mut s)) = scenes(&dir) else {
        return;
    };
    let mut modules = bae_app::AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut s.h.reg, app.registry());
    (s.h.resources).insert(crate::gpu_preview::PreviewEffects(app.registry()));
    let [_, layer] = open(&mut s, "Shown");
    let applied = s.h.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE Easy Levels2"}),
    );
    let effect = PrimPath::new(applied["effects"][0].as_str().unwrap()).unwrap();
    let mut viewer = CompositionViewer::new(None);
    let session = s.h.session();
    for frame in JUMPS {
        let time = RATE.frame_to_time(frame);
        let mut patience = Patience::new(());
        let histogram = loop {
            let now = s.h.ctx.cumulative_frame_nr();
            session.lock().histogram_wanted = Some((effect.clone(), now));
            window(&s, &mut viewer, frame);
            let taken = session.lock().histogram.clone();
            if let Some(h) = taken.filter(|h| h.time == time) {
                break h;
            }
            // (A stamp of this time: an older histogram was taken for it. Of another
            // time: none came.)
            let stamp = session.lock().histogram_stamp.as_ref().map(|(_, t, _)| *t);
            patience.check(
                (),
                format_args!("the histogram of frame {frame} ({time:?}; the last is of {stamp:?})"),
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(histogram.effect, effect);
        let red = &histogram.bins[0];
        let level = (0..red.len()).max_by_key(|level| red[*level]).unwrap();
        assert_eq!(greys.frame_of(level as i64), frame);
        assert_eq!(red.iter().sum::<u32>(), histogram.bins[3][255], "opaque");
        let of = (effect.clone(), time, s.h.stage.revision());
        assert_eq!(session.lock().histogram_stamp.as_ref(), Some(&of));
    }
    assert!(!viewer.rendered_here_for_test());
}

/// A snapshot keeps the picture it was taken of, whichever thread made it, and
/// looking at it leaves the viewer's own picture in place.
#[test]
fn a_snapshot_is_beside_the_picture() {
    let dir = tempfile::tempdir().unwrap();
    let Some((greys, mut s)) = scenes(&dir) else {
        return;
    };
    let [comp, _] = open(&mut s, "Shown");
    let mut preview = GpuPreview::new(&s.h.resources, &s.h.ctx).unwrap();
    preview.never_waits = true;
    let grey = |viewport| {
        let shown = s.registry.get(viewport)?;
        Some(greys.frame_of(greys.grey(shown.view.texture())))
    };
    let show = |preview: &mut GpuPreview, frame| {
        let mut patience = Patience::new(None);
        loop {
            register(&s);
            let time = RATE.frame_to_time(frame);
            let one = bae_anim::Evaluator::new().evaluate_comp(&s.h.stage, &comp, time);
            let (resources, stage) = (&s.h.resources, &s.h.stage);
            preview.frame(resources, stage, &one.unwrap(), [1; 2], None, false);
            let shown = grey(preview.viewport());
            if shown == Some(frame) {
                break;
            }
            patience.check(shown, format_args!("frame {frame}"));
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    for (taken, next) in [(20, 4), (16, 1), (22, 9)] {
        show(&mut preview, taken);
        assert!(preview.take_snapshot(0));
        show(&mut preview, next);
        let _ = preview.show_snapshot(0);
        register(&s);
        let snapshot = preview.show_snapshot(0).expect("the snapshot is there");
        assert_eq!(grey(snapshot.viewport), Some(taken));
        assert_eq!(grey(preview.viewport()), Some(next), "the picture stays");
    }
}
