//! A .psd that was imported in layers becomes a document of the project: the comp looks as it did,
//! and what is painted then is in it.

use std::path::Path;
use std::sync::Arc;

use bae_blocks::{Blocks, OpenBlocks};
use bae_interop_photo::render::PhotoProvider;
use bae_interop_psd::{format::PsdFile, import::describe};
use bae_model::document::TAKE;
use bae_model::{AuthorId, CommandRegistry, PrimPath, PrimType, Stage, Time, Value};
use bae_photo::query;
use bae_render::eval::CompEvaluator as _;
use bae_render::{AnimEvaluator, LayerContent, OutputAlpha, RenderRequest, Renderer};
use serde_json::{Value as Json, json};

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    file: String,
    comp: PrimPath,
    renderer: Option<Renderer>,
    _dir: tempfile::TempDir,
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

impl Desk {
    /// `kind`: `composition` (each layer as large as the document), `retain_size` (as it is).
    fn new(kind: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("art.psd");
        let art = "../bae-interop-psd/tests/fixtures/art.psd";
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join(art), &file).unwrap();
        let open = OpenBlocks::default();
        open.set(Some(Blocks::new(&dir.path().join("cache"), None)));
        let mut commands = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut commands);
        bae_photo::register_commands(&mut commands, &open).unwrap();
        bae_interop_photo::command::register_commands(&mut commands, &open).unwrap();
        let renderer = bae_gpu::testing::shared_context().map(|gpu| {
            let mut renderer = Renderer::new(gpu);
            let photos = Arc::new(PhotoProvider::new(open));
            renderer.providers_mut().register(photos);
            renderer
        });
        let mut desk = Desk {
            stage: Stage::new(),
            commands,
            comp: PrimPath::root(),
            renderer,
            file: file.to_str().unwrap().to_owned(),
            _dir: dir,
        };
        let parsed = PsdFile::from_bytes(&std::fs::read(&desk.file).unwrap()).unwrap();
        let new = json!({"file": desk.file, "document": describe(&parsed).unwrap(), "kind": kind,
            "editable": false, "ignore_styles": false, "fps": 30.0,
            "duration": Time::from_seconds(5.0)});
        let made = desk.run("item.import_photoshop", new);
        desk.comp = PrimPath::new(made.as_str().unwrap()).unwrap();
        desk
    }

    #[track_caller]
    fn run(&mut self, id: &str, params: Json) -> Json {
        let done = self.commands.execute(&mut self.stage, &me(), id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn items(&self) -> Vec<PrimPath> {
        let items = self.stage.prims_of(&PrimType::ASSET);
        let is =
            |p: &&PrimPath| (self.stage.prim(p)).is_some_and(|v| v.value("psd:layer").is_some());
        items.iter().filter(is).cloned().collect()
    }

    fn edit_original(&mut self) -> Json {
        let params = json!({"file": self.file, "items": self.items()});
        self.run("photo.edit_original", params)
    }

    /// The comp, 8 bits; `None` without a graphics card.
    fn picture(&mut self) -> Option<Vec<u8>> {
        let comp = AnimEvaluator::new(None)
            .evaluate(&self.stage, &self.comp, Time::ZERO)
            .unwrap();
        let renderer = self.renderer.as_mut()?;
        let frame = renderer
            .render_frame(&comp, &RenderRequest::full())
            .unwrap();
        let read = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        Some(read.data)
    }

    fn shown(&self) -> Vec<LayerContent> {
        let comp = AnimEvaluator::new(None)
            .evaluate(&self.stage, &self.comp, Time::ZERO)
            .unwrap();
        comp.layers.iter().map(|l| l.content.clone()).collect()
    }
}

#[test]
fn a_comp_of_an_imported_file_looks_the_same_and_is_live() {
    for kind in ["composition", "retain_size"] {
        let mut desk = Desk::new(kind);
        let before = desk.picture();
        let made = desk.edit_original();
        assert_eq!(made["left"], json!([]), "{kind}");
        assert_eq!(made["layers"].as_array().unwrap().len(), 3, "{kind}");
        let photos = desk.shown().into_iter().filter(
            |c| matches!(c, LayerContent::Custom(c) if c.provider == bae_render::PHOTO_PROVIDER),
        );
        assert!(photos.count() > 0, "{kind}");
        let after = desk.picture();
        if let (Some(before), Some(after)) = (&before, &after) {
            let off = before.iter().zip(after).map(|(a, b)| a.abs_diff(*b));
            assert!(before.iter().any(|v| *v > 0), "{kind}: nothing is there");
            let other: Vec<_> = (0..before.len() / 4)
                .map(|i| (i, &before[i * 4..][..4], &after[i * 4..][..4]))
                .filter(|(_, a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 1))
                .collect();
            assert!(off.max() <= Some(1), "{kind}: {other:?}");
        }
        // The layer Base is painted on. (Title is a text: it is only seen.)
        let photo = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
        let layers = query::all_layers(&desk.stage, &photo);
        let base = layers.iter().find(|l| l.name == "Base").unwrap();
        desk.run("photo.fill", json!({"to": base.path, "color": [0, 1, 0]}));
        assert!(after.is_none() || desk.picture() != after, "{kind}");
        // All of it is one step.
        let undo = |desk: &mut Desk| desk.stage.undo(&me()).unwrap();
        undo(&mut desk);
        undo(&mut desk);
        assert_eq!(desk.picture(), before, "{kind}");
        assert_eq!(query::photos(&desk.stage), Vec::<PrimPath>::new());
    }
}

/// Styles and vector masks that the layers had from the item are their own now.
#[test]
fn what_a_layer_had_from_the_item_is_its_own() {
    let mut desk = Desk::new("retain_size");
    let made = desk.edit_original();
    let layers = made["layers"].as_array().unwrap().iter();
    let layers: Vec<PrimPath> = layers
        .map(|l| PrimPath::new(l.as_str().unwrap()).unwrap())
        .collect();
    let name = |p: &PrimPath| {
        let name = desk.stage.prim(p).unwrap().value("name").cloned();
        name.and_then(|n| n.as_str().map(str::to_owned)).unwrap()
    };
    let base = layers.iter().find(|l| name(l) == "Base").unwrap();
    let view = desk.stage.prim(base).unwrap();
    assert_eq!(view.value(TAKE), Some(&Value::Enum("content".into())));
    assert_eq!(view.value("photo:corner"), Some(&Value::Vec2([1.0, 1.0])));
    assert_eq!(view.value("photo:size"), Some(&Value::Vec2([3.0, 2.0])));
    assert!(desk.stage.has_prim(&base.child("layer_styles").unwrap()));
    assert!(
        !desk
            .stage
            .children(&base.child("masks").unwrap())
            .is_empty()
    );
}
