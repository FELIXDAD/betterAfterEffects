//! Whether a plug-in's frames are rendered in several processes: only when that is
//! faster ([`bae_aex::learned`]), with one of BAE's own (`examples/takes_memory.rs`).

mod takes_memory;

use bae_model::{PrimPath, Time};
use bae_plugin::Notices;
use bae_render::graph::CompFrames;
use bae_render::{
    LayerContent, RenderComp, RenderEffect, RenderError, RenderLayer, RenderRequest, Renderer,
};
use takes_memory::Installed;

/// A layer whose colour is another one in every frame, with the effect.
struct Film(RenderEffect, Vec<Time>);

fn time(n: u32) -> Time {
    Time::from_seconds(f64::from(n) / 30.0)
}

fn red(time: Time) -> f64 {
    (time.as_seconds() * 7.0).fract()
}

impl Film {
    fn at(&self, time: Time) -> RenderComp {
        let layer = self.0.path.parent().unwrap().parent().unwrap();
        let content = LayerContent::Solid {
            color: [red(time) as f32, 0.5, 0.25, 1.0],
            width: 64,
            height: 32,
        };
        let mut layer = RenderLayer::new(layer, content);
        layer.effects = vec![self.0.clone()];
        let mut comp = RenderComp::new(PrimPath::new("/comp").unwrap(), 64, 32);
        (comp.layers, comp.time) = (vec![layer], time);
        comp
    }
}

impl CompFrames for Film {
    fn comp_at(&mut self, _comp: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> {
        Ok(Some(self.at(time)))
    }

    fn next_times(&self) -> &[Time] {
        &self.1
    }
}

fn processes<'a>(drew: impl IntoIterator<Item = &'a String>) -> usize {
    drew.into_iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

/// A plug-in that waits for the graphics card is found to be as fast in one process, and
/// stays in one; one that has a core for each frame gets several.
#[test]
fn several_processes_are_for_plug_ins_they_make_faster() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    // (With fewer, every plug-in has one process.)
    if std::thread::available_parallelism().map_or(1, |n| n.get()) < 4 {
        return;
    }
    let card = std::env::temp_dir().join(format!("bae-card-{}", std::process::id()));
    std::fs::write(&card, "").unwrap();
    let notices = Notices::default();
    let more = [
        ("BAE_TAKES_MEMORY_CARD", card.to_str().unwrap()),
        (bae_aex::effect::FREE_ENV, "16000"),
    ];
    let first = Installed::new(&more, &notices);
    let folder = first.folder.with_extension("again");
    let second = Installed::in_folder(folder, first.log.clone(), &notices);
    for (installed, at_once) in [(&first, "One"), (&second, "Many")] {
        if at_once == "Many" {
            std::fs::remove_file(&card).unwrap();
        }
        let before = installed.drew().len();
        let mut renderer = Renderer::new(gpu.clone());
        renderer.sync_effects(&installed.registries.effects);
        let mut film = Film(installed.taking(1), Vec::new());
        let mut frame = |n: u32| {
            film.1 = (n + 1..n + 9).map(time).collect();
            let comp = film.at(time(n));
            let request = RenderRequest::default();
            let frame = renderer.render_frame_with(&comp, &request, Some(&mut film));
            let picture = renderer.read_rgba8(&frame.unwrap(), Default::default());
            // (Its own picture, whichever process rendered it.)
            let is = f64::from(picture.unwrap().data[0]) / 255.0;
            assert!((is - red(time(n))).abs() < 0.02, "frame {n}: {is}");
        };
        let learned = installed.folder.join("aex-learned.json");
        let found = || std::fs::read_to_string(&learned).unwrap_or_default();
        // A second process starts, and then it takes a dozen frames.
        let known = (0..400).find(|n| {
            frame(*n);
            found().contains("at_once")
        });
        let says = format!("\"at_once\":\"{at_once}\"");
        assert!(found().contains(&says), "{at_once}: {}", found());
        let drew = installed.drew();
        assert_eq!(processes(&drew[before..]), 2, "{at_once}: {drew:?}");
        let after = known.unwrap() + 1;
        (after..after + 6).for_each(&mut frame);
        let drew = installed.drew();
        if at_once == "One" {
            assert_eq!(processes(&drew[drew.len() - 6..]), 1, "{drew:?}");
        }
        assert!(bae_render::effect::take_effect_failures().is_empty());
        assert!(notices.take().is_empty());
    }
}
