//! The squares of the canvas, drawn on the graphics card and read back.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_draw::units::{Carried, Part};
use bae_draw::{NewArt, NewKind, build};
use bae_gpu::GpuContext;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
use bae_vector::kurbo::Affine;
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
    carried: Option<Carried>,
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

fn shape(shape: &str, at: [f64; 2], side: f64, color: [f64; 4]) -> NewArt {
    NewArt {
        kind: NewKind::Shape {
            shape: shape.to_owned(),
            at,
            size: [side; 2],
        },
        name: None,
        set: [
            ("fill:kind".to_owned(), Value::Enum("color".into())),
            ("fill:color".to_owned(), Value::Color(color)),
        ]
        .into(),
        mask: None,
        effects: Vec::new(),
    }
}

/// `count` red squares of 8 points, 10 points apart, a hundred in a row.
fn squares(count: usize) -> Option<Shown> {
    let at = |i: usize| [i % 100, i / 100].map(|v| v as f64 * 10.0 + 5.0);
    let one = |i: usize| shape("rectangle", at(i), 8.0, [1.0, 0.0, 0.0, 1.0]);
    shown((0..count).map(one).collect(), usize::MAX)
}

fn shown(art: Vec<NewArt>, most: usize) -> Option<Shown> {
    let gpu = bae_gpu::testing::shared_context()?;
    let mut stage = Stage::new();
    let make = |tx: &mut bae_model::Transaction<'_>| {
        let made = build::drawing(tx, build::NewDrawing::default())?;
        let objects = build::artwork(tx, &made.layer, art)?;
        Ok::<_, bae_model::CommandError>((made.path, objects))
    };
    let ((drawing, objects), _) = stage.transact(&me(), "New", make).unwrap();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let sources = || Box::new(CanvasSources::default()) as Box<_>;
    Some(Shown {
        tiles: Tiles::at_most(gpu.clone(), registry.clone(), sources, most).unwrap(),
        gpu,
        registry,
        stage,
        drawing,
        objects,
        carried: None,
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
        let carried = self.carried.as_ref();
        self.tiles
            .look_at(&self.stage, (&self.drawing, &Part::All), view, carried);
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

    /// All that is seen: the squares by their places.
    fn all(&mut self, view: View) -> Vec<([i32; 2], bae_gpu::transfer::ImageData)> {
        self.wait(view);
        let entries = self.registry.snapshot();
        let mut placed = self.tiles.placed();
        placed.sort_by_key(|t| t.at.map(|v| v as i32));
        let read = placed.iter().map(|tile| {
            let entry = entries.iter().find(|e| e.id.raw() == tile.handle).unwrap();
            let texture = entry.texture.as_ref().unwrap().view.texture();
            let pixels = bae_gpu::transfer::read_texture(&self.gpu, texture).unwrap();
            (tile.at.map(|v| v as i32), pixels)
        });
        read.collect()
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
        outline: false,
        squares: false,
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
        outline: false,
        squares: false,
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

/// Only outlines, a pixel wide at every zoom; and all of it again.
#[test]
fn outlines_are_a_pixel_wide() {
    let red = [1.0, 0.0, 0.0, 1.0];
    let Some(mut shown) = shown(vec![shape("rectangle", [100.0; 2], 80.0, red)], usize::MAX) else {
        return;
    };
    let inside = [[100.0, 100.0], [70.0, 130.0]];
    let usual = view(1.0);
    assert_eq!(shown.at(usual, &inside), [RED; 2]);
    let mut row = |view: View| -> usize {
        // (Across its left edge, half a pixel at a time.)
        let steps = (-8..=8).map(|i| [60.0 + f64::from(i) * 0.5 / view.scale, 100.0]);
        let all = shown.at(view, &steps.collect::<Vec<_>>());
        let dark = all.iter().filter(|c| c[3] > 100 && c[0] < 100);
        let dark = dark.count();
        assert_eq!(shown.at(view, &inside), [NONE; 2]);
        dark
    };
    for scale in [1.0, 4.0, 1.5] {
        let dark = row(View {
            outline: true,
            ..view(scale)
        });
        assert!((1..=4).contains(&dark), "{scale}: {dark}");
    }
    assert_eq!(shown.at(usual, &inside), [RED; 2]);
}

/// Half of them multiply or screen what is under them: where the renderer has to stop and go on
/// must not be seen.
#[test]
fn in_several_goes_it_is_as_in_one() {
    let colors = [
        [0.9, 0.3, 0.1, 1.0],
        [0.2, 0.7, 0.9, 1.0],
        [0.3, 0.8, 0.2, 0.6],
        [0.8, 0.7, 0.1, 0.5],
    ];
    let one = |i: usize| {
        let at = [i * 37 % 200, i * 61 % 200].map(|v| v as f64 + 28.0);
        let kind = ["ellipse", "rectangle"][i / 3 % 2];
        let mut one = shape(kind, at, 60.0 + (i % 5) as f64 * 9.0, colors[i % 4]);
        let blend = ["normal", "multiply", "normal", "screen", "multiply"][i % 5];
        let blend = Value::Enum(blend.into());
        one.set.insert("blend_mode".to_owned(), blend);
        one
    };
    let art = || (0..40).map(one).collect::<Vec<_>>();
    let whole = View {
        scale: 1.7,
        origin: [0, 0],
        size: [512, 512],
        outline: false,
        squares: false,
    };
    let Some(mut once) = shown(art(), usize::MAX) else {
        return;
    };
    let once = once.all(whole);
    let is_drawn = |p: &[u8]| p[3] == 255;
    let (_, middle) = once.iter().find(|(at, _)| *at == [0, 0]).unwrap();
    assert!(middle.data.chunks(4).filter(|p| is_drawn(p)).count() > 50_000);
    // (A few goes, and one for every few of them.)
    for most in [15, 3] {
        let several = shown(art(), most).unwrap().all(whole);
        assert_eq!(once.len(), several.len());
        for ((at, a), (there, b)) in once.iter().zip(&several) {
            assert_eq!(at, there);
            let far = |(a, b): (&u8, &u8)| a.abs_diff(*b);
            let far = a.data.iter().zip(&b.data).map(far).max();
            assert!(far.unwrap() <= 3, "{most} at once, {at:?}: {far:?} of 255");
        }
    }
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
    let (stage, drawing) = (&shown.stage, &shown.drawing);
    shown
        .tiles
        .look_at(stage, (drawing, &Part::All), view(2.0), None);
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

#[test]
fn what_is_dragged_and_not_told_to_the_project_is_seen_where_it_is() {
    let Some(mut shown) = squares(3000) else {
        return;
    };
    let points = [[5.0, 5.0], [5.0, 405.0], [505.0, 5.0], [505.0, 405.0]];
    assert_eq!(shown.at(view(1.0), &points), [RED, NONE, RED, NONE]);
    let row = |n: usize| shown.objects[n * 100..n * 100 + 50].iter().cloned();
    let objects = Arc::new((0..30).flat_map(row).collect());
    let to = |y: f64, copies: bool| Carried {
        objects: Arc::clone(&objects),
        by: Affine::translate((0.0, y)),
        copies,
    };
    shown.carried = Some(to(50.0, false));
    assert_eq!(shown.at(view(1.0), &points[..2]), [NONE, NONE]);
    shown.carried = Some(to(400.0, false));
    assert_eq!(shown.at(view(1.0), &points), [NONE, RED, RED, NONE]);
    // Larger: all are drawn again.
    shown.carried = Some(Carried {
        by: Affine::translate((0.0, 400.0)) * Affine::scale(2.0),
        ..to(0.0, false)
    });
    let larger = [[5.0, 5.0], [10.0, 410.0], [17.0, 417.0], [20.0, 420.0]];
    assert_eq!(shown.at(view(1.0), &larger), [NONE, RED, RED, NONE]);
    shown.carried = Some(to(400.0, true));
    assert_eq!(shown.at(view(1.0), &points), [RED, RED, RED, NONE]);
    // Let go of, and given up.
    let all: Vec<&PrimPath> = objects.iter().collect();
    let moved = json!({"objects": all, "move": [0.0, 400.0]});
    shown.carried = None;
    shown.run("art.transform", moved);
    assert_eq!(shown.at(view(1.0), &points), [NONE, RED, RED, NONE]);
    shown.carried = Some(to(30.0, false));
    assert_eq!(shown.at(view(1.0), &points[..2]), [NONE, NONE]);
    shown.carried = None;
    assert_eq!(shown.at(view(1.0), &points), [NONE, RED, RED, NONE]);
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
        outline: false,
        squares: false,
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
    let all = Arc::new(shown.objects.iter().cloned().collect());
    for n in 1..4 {
        shown.carried = Some(Carried {
            objects: Arc::clone(&all),
            by: Affine::translate((3.0 * f64::from(n), 0.0)),
            copies: false,
        });
        timed("all dragged", &mut shown, whole);
    }
    shown.carried = None;
    timed("and back", &mut shown, whole);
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
