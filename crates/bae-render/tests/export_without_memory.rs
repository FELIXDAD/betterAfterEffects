//! A frame of an export the graphics card has no memory for is drawn again, or the export
//! stops and says which: the picture of another frame is never written in its place.

#![cfg(feature = "media")]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bae_model::{FrameRate, PrimPath, Stage, Time, Value};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::source::{SourceProvider, SourceRequest};
use bae_render::{
    CompEvaluator, CustomContent, EncodeContext, GpuImage, LayerContent, LayerSource, RenderComp,
    RenderError, RenderLayer, RenderRequest, Renderer, testing,
};

const RATE: FrameRate = FrameRate::FPS_30;
/// The frame there is no memory for.
const SHORT: i64 = 2;

/// What goes wrong at frame [`SHORT`], and how often in a row.
#[derive(Clone, Copy, Debug, Default)]
struct Wrong {
    /// Its layers find no memory.
    drawing: u32,
    /// An error of the GPU that is no want of memory: what follows from something that was
    /// not made earlier.
    error: u32,
    /// The textures it is drawn into find none.
    textures: u32,
    /// Reading it back finds none.
    output: u32,
}

/// Colour bars; drawing them for frame [`SHORT`] goes wrong so many times.
struct Bars(Arc<[AtomicU32; 2]>);

impl LayerSource for Bars {
    fn size(&self) -> [u32; 2] {
        [16, 16]
    }

    fn content_hash(&self, time: Time) -> u64 {
        time.0 as u64
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        if request.time == RATE.frame_to_time(SHORT) {
            let once_less = |n: &AtomicU32| {
                n.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok()
            };
            if once_less(&self.0[0]) {
                bae_gpu::simulate_out_of_memory();
            }
            if once_less(&self.0[1]) {
                bae_gpu::simulate_error();
            }
        }
        bae_render::bars::ColorBars::new([16, 16], None).render(ctx, request)
    }
}

struct Provider(Arc<[AtomicU32; 2]>);

impl SourceProvider for Provider {
    fn id(&self) -> &str {
        "test.bars"
    }

    fn source(&self, _: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        Ok(Arc::new(Bars(self.0.clone())))
    }
}

/// The bars on another colour each frame.
struct Shot(Wrong);

impl CompEvaluator for Shot {
    fn evaluate(
        &mut self,
        _: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<RenderComp, RenderError> {
        if time == RATE.frame_to_time(SHORT) {
            let wrong = std::mem::take(&mut self.0);
            testing::refuse_output(wrong.output);
            testing::refuse_textures(wrong.textures);
        }
        let mut c = RenderComp::new(comp.clone(), 24, 16);
        let layer = |name: &str, content| {
            let path = PrimPath::new(&format!("/comps/shot/layers/{name}")).unwrap();
            let mut layer = RenderLayer::new(path, content);
            layer.time = time;
            layer
        };
        c.layers = vec![
            layer(
                "bars",
                LayerContent::Custom(CustomContent {
                    provider: "test.bars".into(),
                    prim: PrimPath::new("/assets/bars").unwrap(),
                    size: Some([16, 16]),
                    hash: 1,
                    data: Arc::new(()),
                }),
            ),
            layer(
                "solid",
                LayerContent::Solid {
                    color: [RATE.time_to_frame(time) as f32 / 8.0, 0.5, 0.0, 1.0],
                    width: 24,
                    height: 16,
                },
            ),
        ];
        c.time = time;
        Ok(c)
    }

    fn attribute(&mut self, _: &Stage, _: &PrimPath, _: &str, _: Time) -> Option<Value> {
        None
    }
}

/// What is in the folder, by name.
type Files = BTreeMap<String, Vec<u8>>;

/// Exports six frames, and what is in the folder then.
fn export(wrong: Wrong) -> Option<(Result<(), String>, Files)> {
    let gpu = bae_gpu::testing::shared_context()?;
    let dir = tempfile::tempdir().unwrap();
    let times: Vec<_> = (0..6).map(|f| (Some(f), RATE.frame_to_time(f))).collect();
    let mut renderer = Renderer::new(gpu);
    renderer
        .providers_mut()
        .register(Arc::new(Provider(Arc::new(
            [wrong.drawing, wrong.error].map(AtomicU32::new),
        ))));
    let done = export_frames(
        &mut renderer,
        &mut Shot(wrong),
        &ExportJob {
            stage: &Stage::new(),
            comp: &PrimPath::new("/comps/shot").unwrap(),
            times: &times,
            rate: RATE,
            request: &RenderRequest::default(),
            settings: &ExportSettings::new(ExportFormat::Png, dir.path().join("f_####.png")),
            encoders: None,
            preview: None,
        },
        None,
        &mut |_| {},
    );
    testing::refuse_output(0);
    testing::refuse_textures(0);
    let files = std::fs::read_dir(dir.path()).unwrap().map(|file| {
        let file = file.unwrap();
        let bytes = std::fs::read(file.path()).unwrap();
        (file.file_name().into_string().unwrap(), bytes)
    });
    Some((done.map(drop).map_err(|e| e.to_string()), files.collect()))
}

#[test]
fn an_export_never_writes_another_frame_in_place_of_one_there_is_no_memory_for() {
    let Some((done, right)) = export(Wrong::default()) else {
        return;
    };
    done.unwrap();
    assert_eq!(right.len(), 6);
    let pictures: std::collections::BTreeSet<_> = right.values().collect();
    assert_eq!(pictures.len(), 6, "each frame is another picture");

    // (Errors count once anything has found no memory: first, as it happens here.)
    let each = |times: u32| {
        let none = Wrong::default();
        [
            Wrong {
                drawing: times,
                ..none
            },
            Wrong {
                error: times,
                ..none
            },
            Wrong {
                textures: times,
                ..none
            },
            Wrong {
                output: times,
                ..none
            },
        ]
    };
    // Once: the frame is drawn all the same.
    for wrong in each(1) {
        let (done, files) = export(wrong).unwrap();
        done.unwrap_or_else(|error| panic!("{wrong:?}: {error}"));
        assert!(files == right, "{wrong:?}");
    }
    // For good: it stops there and says so, and what it wrote is right.
    for wrong in each(u32::MAX) {
        let (done, files) = export(wrong).unwrap();
        let error = done.unwrap_err();
        assert!(
            error.contains(&format!("frame {SHORT}")) && error.contains("too little free memory"),
            "{wrong:?}: {error}"
        );
        assert!(
            files.len() <= SHORT as usize,
            "{wrong:?}: {:?}",
            files.keys()
        );
        for (name, bytes) in files {
            assert!(right[&name] == bytes, "{wrong:?}: {name}");
        }
    }
}
