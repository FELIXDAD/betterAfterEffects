//! The squares of the canvas, drawn on the graphics card and read back.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_draw::{NewArt, NewKind, build};
use bae_gpu::GpuContext;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
use serde_json::{Value as Json, json};

use super::sources::CanvasSources;
use super::tiles::{TILE, Tiles, View};

struct Shown {
    gpu: Arc<GpuContext>,
    registry: Arc<ViewportTextureRegistry>,
    tiles: Tiles,
    stage: Stage,
    drawing: PrimPath,
    objects: Vec<PrimPath>,
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

/// `count` red squares of 8 points, 10 points apart, a hundred in a row.
fn squares(count: usize) -> Option<Shown> {
    let gpu = bae_gpu::testing::shared_context()?;
    let one = |i: usize| NewArt {
        kind: NewKind::Shape {
            shape: "rectangle".into(),
            at: [(i % 100) as f64 * 10.0 + 5.0, (i / 100) as f64 * 10.0 + 5.0],
            size: [8.0, 8.0],
        },
        name: None,
        set: [
            ("fill:kind".to_owned(), Value::Enum("color".into())),
            ("fill:color".to_owned(), Value::Color([1.0, 0.0, 0.0, 1.0])),
        ]
        .into(),
        mask: None,
    };
    let mut stage = Stage::new();
    let make = |tx: &mut bae_model::Transaction<'_>| {
        let made = build::drawing(tx, build::NewDrawing::default())?;
        let objects = build::artwork(tx, &made.layer, (0..count).map(one).collect())?;
        Ok::<_, bae_model::CommandError>((made.path, objects))
    };
    let ((drawing, objects), _) = stage.transact(&me(), "New", make).unwrap();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let sources = || Box::new(CanvasSources::default()) as Box<_>;
    Some(Shown {
        tiles: Tiles::new(gpu.clone(), registry.clone(), sources).unwrap(),
        gpu,
        registry,
        stage,
        drawing,
        objects,
    })
}

impl Shown {
    fn run(&mut self, id: &str, params: Json) {
        let mut commands = CommandRegistry::with_builtins();
        bae_draw::register_commands(&mut commands).unwrap();
        commands
            .execute(&mut self.stage, &me(), id, params)
            .unwrap();
    }

    /// As the shell does each frame: the interface gets its numbers of the textures.
    fn frame(&mut self, view: View) {
        self.tiles.look_at(&self.stage, &self.drawing, view);
        for entry in self.registry.snapshot() {
            self.registry
                .set_display_handle(entry.id, Some(entry.id.raw()));
        }
        self.tiles.placed();
    }

    fn wait(&mut self, view: View) {
        let started = Instant::now();
        loop {
            self.frame(view);
            if self.tiles.is_done() {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the squares do not come"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        self.gpu.wait_idle().unwrap();
    }

    /// The colors at points of the drawing.
    fn at(&mut self, view: View, points: &[[f64; 2]]) -> Vec<[u8; 4]> {
        self.wait(view);
        for entry in self.registry.snapshot() {
            self.registry
                .set_display_handle(entry.id, Some(entry.id.raw()));
        }
        let placed = self.tiles.placed();
        let entries = self.registry.snapshot();
        let read = |[x, y]: &[f64; 2]| {
            let at = [x * view.scale, y * view.scale];
            let at = [0, 1].map(|k| at[k] - view.origin[k] as f64);
            let tile = placed
                .iter()
                .find(|t| (0..2).all(|k| t.at[k] <= at[k] && at[k] < t.at[k] + t.side));
            let tile = tile.expect("there is a square");
            assert_eq!(tile.side, f64::from(TILE), "nothing stands in any more");
            let entry = entries.iter().find(|e| e.id.raw() == tile.handle).unwrap();
            let texture = entry.texture.as_ref().unwrap().view.texture().clone();
            let copy = bae_gpu::transfer::read_texture(&self.gpu, &texture);
            let pixel = copy.unwrap();
            let [x, y] = [0, 1].map(|k| (at[k] - tile.at[k]) as u32);
            <[u8; 4]>::try_from(pixel.pixel(x, y)).unwrap()
        };
        points.iter().map(read).collect()
    }
}

const RED: [u8; 4] = [255, 0, 0, 255];
const NONE: [u8; 4] = [0; 4];

fn view(scale: f64) -> View {
    View {
        scale,
        origin: [-10, -10],
        size: [1200, 700],
    }
}

/// So many that the renderer would draw nothing of them at once.
#[test]
fn all_of_very_many_objects_are_there() {
    let Some(mut shown) = squares(30_000) else {
        return;
    };
    // (Of the whole drawing, which is 3000 points high.)
    let all = View {
        scale: 0.5,
        origin: [0, 0],
        size: [512, 1536],
    };
    let points: Vec<[f64; 2]> = (0..300)
        .map(|i| {
            [
                f64::from(i * 7 % 100) * 10.0 + 5.0,
                f64::from(i) * 10.0 + 5.0,
            ]
        })
        .collect();
    assert!(shown.at(all, &points).iter().all(|c| *c == RED));
}

#[test]
fn what_changes_is_drawn_again_and_a_zoom_takes_the_place_of_another() {
    let Some(mut shown) = squares(3000) else {
        return;
    };
    let points = [[5.0, 5.0], [10.0, 10.0], [995.0, 295.0]];
    assert_eq!(shown.at(view(1.0), &points), [RED, NONE, RED]);
    let first = shown.objects[0].clone();
    shown.run(
        "art.transform",
        json!({"objects": [first], "move": [0.0, 400.0]}),
    );
    let points = [[5.0, 5.0], [5.0, 405.0], [15.0, 5.0]];
    assert_eq!(shown.at(view(1.0), &points), [NONE, RED, RED]);
    let blue = json!({"fill:color": {"type": "color", "value": [0.0, 0.0, 1.0, 0.5]}});
    shown.run("art.set_look", json!({"objects": [first], "set": blue}));
    // (Its color has its opacity in it, as the interface wants it.)
    let [seen] = shown.at(view(1.0), &[[5.0, 405.0]])[..] else {
        panic!()
    };
    assert!(
        seen[2].abs_diff(128) < 2 && seen[3].abs_diff(128) < 2,
        "{seen:?}"
    );
    // Zoomed, those of before stand in at once.
    shown.tiles.look_at(&shown.stage, &shown.drawing, view(2.0));
    std::thread::sleep(Duration::from_millis(20));
    let stands_in = shown.tiles.placed();
    assert!(!stands_in.is_empty() && stands_in.iter().all(|t| t.side == 1024.0));
    assert_eq!(
        shown.at(view(2.0), &[[15.0, 5.0], [10.0, 10.0]]),
        [RED, NONE]
    );
    // Moved about: what comes into view is there, too.
    let mut far = view(2.0);
    far.origin = [900, 200];
    assert_eq!(shown.at(far, &[[995.0, 295.0], [605.0, 155.0]]), [RED, RED]);
    shown.stage.undo(&me()).unwrap();
    shown.stage.undo(&me()).unwrap();
    assert_eq!(
        shown.at(view(1.0), &[[5.0, 5.0], [5.0, 405.0]]),
        [RED, NONE]
    );
}

/// `cargo test --release -p bae-ui-draw -- --ignored --nocapture how_long`
#[test]
#[ignore = "measures"]
fn how_long_the_canvas_takes() {
    let Some(mut shown) = squares(10_000) else {
        return;
    };
    let whole = View {
        scale: 3.0,
        origin: [0, 0],
        size: [3840, 2160],
    };
    let timed = |what: &str, shown: &mut Shown, view: View| {
        let started = Instant::now();
        shown.frame(view);
        let own = started.elapsed();
        shown.wait(view);
        println!(
            "{what}: the interface {own:.2?}, all there after {:.1?}",
            started.elapsed()
        );
    };
    timed("first", &mut shown, whole);
    let first = shown.objects[4050].clone();
    for _ in 0..3 {
        shown.run(
            "art.transform",
            json!({"objects": [first], "move": [3.0, 0.0]}),
        );
        timed("one moved", &mut shown, whole);
    }
    let many = shown.objects[4000..5000].to_vec();
    shown.run(
        "art.transform",
        json!({"objects": many, "move": [3.0, 0.0]}),
    );
    timed("a thousand moved", &mut shown, whole);
    let mut moved = whole;
    moved.origin = [600, 0];
    timed("moved about", &mut shown, moved);
    timed(
        "another zoom",
        &mut shown,
        View {
            scale: 2.5,
            ..whole
        },
    );
}
