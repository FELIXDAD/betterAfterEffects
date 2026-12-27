//! A layer of a comp that shows a drawing of the same project: at once what somebody draws there.

use std::sync::Arc;
use std::time::Instant;

use bae_interop_ai::render::VectorFootageProvider;
use bae_model::document::BOARD;
use bae_model::{AuthorId, CommandRegistry, Op, PrimPath, PrimType, Stage, Time, Value};
use bae_render::eval::CompEvaluator as _;
use bae_render::{
    AnimEvaluator, CustomContent, IRect, LayerContent, RenderComp, SourceProvider as _,
};
use serde_json::{Value as Json, json};

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    evaluator: AnimEvaluator,
    /// Squares of the drawing, topmost first.
    objects: Vec<PrimPath>,
    layer: PrimPath,
    /// The revision up to which the evaluator heard of all changes.
    heard: u64,
}

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

impl Desk {
    /// A drawing with two artboards, `count` squares of 8 points on the first, a hundred in a row;
    /// a comp whose layer shows it.
    fn new(count: usize) -> Self {
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        let mut desk = Desk {
            stage: Stage::new(),
            commands,
            evaluator: AnimEvaluator::new(None),
            objects: Vec::new(),
            layer: p("/none"),
            heard: 0,
        };
        let boards = json!([
            {"name": "Front", "origin": [0, 0], "size": [1000, 500]},
            {"name": "Back", "origin": [0, 600], "size": [300, 200]},
        ]);
        let made = desk.run(
            "drawing.create",
            json!({"name": "Logo", "artboards": boards}),
        );
        desk.layer = p(made["layer"].as_str().unwrap());
        let red = json!({"fill:kind": {"type": "enum", "value": "color"},
            "fill:color": {"type": "color", "value": [1.0, 0.0, 0.0, 1.0]}});
        let square = |i: usize| {
            json!({"kind": "shape", "shape": "rectangle", "size": [8, 8], "set": red,
                "at": [i % 100 * 10 + 5, i / 100 * 10 + 5]})
        };
        let objects: Vec<Json> = (0..count).map(square).collect();
        desk.run(
            "art.create",
            json!({"within": desk.layer, "objects": objects}),
        );
        desk.objects = bae_draw::query::artwork(&desk.stage, &desk.layer);
        let create = |path: &str, prim_type| Op::CreatePrim {
            path: p(path),
            specifier: Default::default(),
            prim_type: Some(prim_type),
            index: None,
        };
        let set = |path: &str, attr: &str, value: Value| Op::SetValue {
            path: p(path),
            attr: attr.into(),
            value: Some(value),
        };
        let drawing = p(made["path"].as_str().unwrap());
        desk.apply(vec![
            create("/comps", PrimType::FOLDER),
            create("/comps/main", PrimType::COMP),
            set("/comps/main", "width", Value::Int(1920)),
            set("/comps/main", "height", Value::Int(1080)),
            set(
                "/comps/main",
                "duration",
                Value::Time(Time::from_seconds(5.0)),
            ),
            create("/comps/main/layers", PrimType::FOLDER),
            create("/comps/main/layers/logo", PrimType::LAYER),
            set(
                "/comps/main/layers/logo",
                "kind",
                Value::Enum("footage".into()),
            ),
            set("/comps/main/layers/logo", "source", Value::PrimRef(drawing)),
        ]);
        desk
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        let done = self.commands.execute(&mut self.stage, &me(), id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn apply(&mut self, ops: Vec<Op>) {
        let all = |tx: &mut bae_model::Transaction<'_>| {
            ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
        };
        self.stage
            .transact::<_, bae_model::ModelError>(&me(), "edit", all)
            .unwrap();
    }

    fn set(&mut self, path: &str, attr: &str, value: Value) {
        self.apply(vec![Op::SetValue {
            path: p(path),
            attr: attr.into(),
            value: Some(value),
        }]);
    }

    /// The comp as somebody looks at it who hears of each change.
    fn comp(&mut self) -> RenderComp {
        match self.stage.changes_since(self.heard) {
            Some(events) => events.for_each(|e| self.evaluator.invalidate(e)),
            None => self.evaluator = AnimEvaluator::new(None),
        }
        self.heard = self.stage.revision();
        let comp = p("/comps/main");
        self.evaluator
            .evaluate(&self.stage, &comp, Time::ZERO)
            .unwrap()
    }

    fn content(&mut self) -> CustomContent {
        match &self.comp().layers[0].content {
            LayerContent::Custom(content) => content.clone(),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_layer_shows_a_drawing_as_it_is_now() {
    let mut desk = Desk::new(200);
    let provider = VectorFootageProvider::new();
    let first = desk.content();
    assert_eq!(first.size, Some([1000, 500]));
    let drawn = |content: &CustomContent| {
        let source = provider.source(content).unwrap();
        (source.size(), source.bounds())
    };
    let within = |bounds: IRect, wanted: [i32; 4]| {
        let is = [bounds.x0, bounds.y0, bounds.x1, bounds.y1];
        let near = is.iter().zip(wanted).all(|(a, b)| (a - b).abs() <= 3);
        assert!(near, "{bounds:?} {wanted:?}");
    };
    let (size, bounds) = drawn(&first);
    assert_eq!(size, [1000, 500]);
    within(bounds, [0, 0, 1000, 20]);
    // What is changed elsewhere is no matter; what is drawn is, and so is taking it back.
    desk.set("/comps/main", "comment", Value::String("x".into()));
    assert_eq!(desk.content().hash, first.hash);
    let one = desk.objects[150].clone();
    desk.run(
        "art.transform",
        json!({"objects": [one], "move": [0.0, 300.0]}),
    );
    let moved = desk.content();
    assert_ne!(moved.hash, first.hash);
    within(drawn(&moved).1, [0, 0, 1000, 320]);
    desk.stage.undo(&me()).unwrap();
    assert_eq!(desk.content().hash, first.hash);
    // While it is dragged, too.
    let drag = json!({"objects": [one], "move": [0.0, 100.0], "live_preview": true});
    desk.run("art.transform", drag);
    let shown = desk.content();
    assert_ne!(shown.hash, first.hash);
    within(drawn(&shown).1, [0, 0, 1000, 120]);
    // An artboard, a layer on an artboard.
    let drawing = desk.layer.parent().unwrap().parent().unwrap();
    let boards = bae_draw::query::artboards(&desk.stage, &drawing);
    let layer = "/comps/main/layers/logo";
    desk.set(layer, "source", Value::PrimRef(boards[1].clone()));
    let comp = desk.comp();
    assert_eq!(comp.layers[0].content.known_size(), Some([300, 200]));
    let inside = desk.layer.clone();
    desk.set(layer, "source", Value::PrimRef(inside));
    assert_eq!(desk.content().size, Some([1000, 500]));
    desk.set(layer, BOARD, Value::PrimRef(boards[1].clone()));
    assert_eq!(desk.content().size, Some([300, 200]));
    // Its artboard gets larger.
    let larger = Value::Vec2([400.0, 200.0]);
    desk.set(boards[1].as_str(), "size", larger);
    assert_eq!(desk.content().size, Some([400, 200]));
    // The frame depends on all of the drawing.
    let on: Vec<PrimPath> = (desk.comp().dependencies().into_iter())
        .map(|d| d.path)
        .collect();
    assert!(on.contains(&drawing), "{on:?}");
    // Deleted, it shows nothing.
    desk.apply(vec![Op::DeletePrim { path: drawing }]);
    assert!(!matches!(
        desk.comp().layers[0].content,
        LayerContent::Custom(_)
    ));
}

/// `cargo test --release -p bae-interop-ai --test drawing_layer -- --ignored --nocapture`
#[test]
#[ignore = "measures"]
fn how_long_a_step_of_a_drag_takes() {
    let mut desk = Desk::new(10_000);
    let provider = Arc::new(VectorFootageProvider::new());
    let one = desk.objects[5000].clone();
    let begun = Instant::now();
    desk.content();
    println!("the first time {:.1?}", begun.elapsed());
    let mut all: Vec<[f64; 2]> = Vec::new();
    for step in 1..30 {
        let drag = json!({"objects": [one], "move": [0.0, step]});
        desk.run("art.transform", drag);
        let begun = Instant::now();
        let content = desk.content();
        let evaluated = begun.elapsed();
        provider.source(&content).unwrap();
        all.push([evaluated, begun.elapsed() - evaluated].map(|t| t.as_secs_f64() * 1e3));
    }
    let middle = |k: usize| {
        let mut all: Vec<f64> = all.iter().map(|t| t[k]).collect();
        all.sort_by(f64::total_cmp);
        all[all.len() / 2]
    };
    println!(
        "  what it shows {:.1} ms, its outlines {:.1} ms",
        middle(0),
        middle(1)
    );
}
