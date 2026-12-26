//! Layers pasted from Illustrator follow their .ai file.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bae_interop_ai::{
    AiDocument, AiGroup, AiItem, AiLayer, AiPath, AiText, Artboard, Placing, read_native,
    write_native, write_pdf,
};
use bae_model::{BezierPath, Keyframe, PrimType, Time};
use bae_vector::{BlendMode, Brush, Composite, FillRule, Paint, PaintKind};

use super::*;
use crate::artwork::follow::{self, Followers};
use crate::artwork::{Job, Paster, Placement, Target};
use crate::import::auto_reload::{FocusReload, on_focus};

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

fn square([x, y]: [f64; 2], size: f64, color: [f32; 4]) -> AiPath {
    let path = BezierPath {
        vertices: vec![[x, y], [x + size, y], [x + size, y + size], [x, y + size]],
        in_tangents: vec![[0.0; 2]; 4],
        out_tangents: vec![[0.0; 2]; 4],
        closed: true,
        feather: Vec::new(),
    };
    AiPath::new(vec![path]).with_paint(Paint {
        kind: PaintKind::Fill(FillRule::NonZero),
        brush: Brush::Solid(color),
        opacity: 1.0,
        blend: BlendMode::Normal,
        composite: Composite::Below,
    })
}

fn named(name: &str, at: [f64; 2], size: f64, color: [f32; 4]) -> AiItem {
    let mut path = square(at, size, color);
    path.name = Some(name.into());
    AiItem::Path(path)
}

fn unnamed(at: [f64; 2], size: f64, color: [f32; 4]) -> AiItem {
    AiItem::Path(square(at, size, color))
}

fn text(name: Option<&str>, words: &str, at: [f64; 2]) -> AiItem {
    let mut text = AiText::new(words, "HelveticaNeue-Bold", 24.0);
    text.name = name.map(str::to_owned);
    text.position = at;
    AiItem::Text(text)
}

/// A document of 640 × 360 with one layer.
fn document(items: Vec<AiItem>) -> AiDocument {
    let mut layer = AiLayer::new("Art");
    layer.items = items;
    let mut board = Artboard::new("Board", [640.0, 360.0]);
    board.layers = vec![layer];
    AiDocument {
        name: "art.ai".into(),
        artboards: vec![board],
        ..AiDocument::default()
    }
}

/// A project with layers that follow a file.
struct Follow {
    h: Harness,
    comp: PrimPath,
    file: PathBuf,
    pasted: Arc<Mutex<VecDeque<Placement>>>,
    notices: Vec<String>,
    /// How far the file's time is ahead: two saves are two times.
    later: u64,
    _dir: tempfile::TempDir,
}

impl Follow {
    /// `copied` of a document is pasted, whose file has `all`.
    fn new(copied: Vec<AiItem>, all: Vec<AiItem>) -> Self {
        Self::placed(Default::default(), copied, all)
    }

    fn placed(placing: Placing, copied: Vec<AiItem>, all: Vec<AiItem>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut h = Harness::new();
        let mut app = bae_app::AppBuilder::new();
        app.add_module(bae_effects::EffectsModule);
        let mut app = app.build();
        let defs = app.registry::<bae_model::EffectDef>();
        bae_motion::effect::register_effect_commands(&mut h.reg, defs);
        let pasted: Arc<Mutex<VecDeque<Placement>>> = Arc::default();
        let queue = pasted.clone();
        h.resources
            .insert(Paster::new(move |p| queue.lock().unwrap().push_back(p)));
        h.resources.insert(Arc::new(Followers::default()));
        h.resources.insert(Arc::new(FocusReload::default()));
        let comp = h.run(
            "comp.create",
            json!({"width": 640, "height": 360, "fps": 25, "duration": Time::from_seconds(4.0)}),
        );
        let comp: PrimPath = serde_json::from_value(comp["path"].clone()).unwrap();
        h.session().lock().open_comp(&comp);
        let mut out = Follow {
            h,
            comp,
            file: dir.path().join("art.ai"),
            pasted,
            notices: Vec::new(),
            later: 0,
            _dir: dir,
        };
        out.save(all);
        let target = Target::of(&out.h.stage, &out.h.session()).unwrap();
        let job = Job::new(placing);
        let queue = out.pasted.clone();
        let copied = read_native(&write_native(&document(copied)));
        job.place(copied, target, |p| queue.lock().unwrap().push_back(p));
        out.work();
        let links = crate::artwork::follow::LINKS;
        let link = out.h.stage.children(&PrimPath::new(links).unwrap());
        let params = json!({"link": link[0], "file": out.file});
        out.h.run("layer.connect_artwork", params);
        // It is seen what of the file is there.
        out.frames(Duration::from_secs(5), |f| {
            let begun = f.h.stage.prim(&link[0]).unwrap();
            begun.value(bae_interop_ai::follow::BEGUN).is_some()
        });
        // (And the file is watched from now on.)
        out.frames(Duration::from_millis(300), |_| false);
        out
    }

    /// Beside it, then in its place, as Illustrator does.
    fn save(&mut self, items: Vec<AiItem>) {
        let beside = self.file.with_extension("tmp");
        std::fs::write(&beside, write_pdf(&document(items))).unwrap();
        self.later += 2;
        let time = std::time::SystemTime::now() + Duration::from_secs(self.later);
        let file = std::fs::File::options().write(true).open(&beside).unwrap();
        file.set_modified(time).unwrap();
        drop(file);
        std::fs::rename(&beside, &self.file).unwrap();
    }

    fn work(&mut self) {
        let queue = self.pasted.clone();
        let next = || queue.lock().unwrap().pop_front();
        while let Some(mut placement) = next() {
            let session = self.h.session();
            let h = &mut self.h;
            let mut run = |i: &Invocation| {
                let before = h.stage.revision();
                let done = h
                    .reg
                    .execute(&mut h.stage, &h.author, &i.id, i.params.clone());
                let done = done.map_err(|e| e.to_string())?;
                match h.stage.revision() == before {
                    true => Err(crate::artwork::NOTHING_CHANGED.to_owned()),
                    false => Ok(done.output),
                }
            };
            while placement.work(Duration::ZERO, Duration::ZERO, &session, &mut run) {}
        }
    }

    /// What the window does, until `done` or for `limit`.
    fn frames(&mut self, limit: Duration, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + limit;
        while Instant::now() < end && !done(self) {
            self.panel(|h, cx| on_focus(&h.ctx, cx));
            self.work();
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Does what a panel asks for.
    fn panel<R>(&mut self, ask: impl FnOnce(&Harness, &mut PanelContext<'_>) -> R) -> R {
        let id = PanelId::new("test");
        let mut requests = PanelRequests::default();
        let h = &self.h;
        let mut cx = PanelContext::new(
            &id,
            "test",
            &h.stage,
            &h.author,
            &h.resources,
            &mut requests,
        );
        let out = ask(h, &mut cx);
        for i in requests.invocations {
            if i.id == bae_ui::action::ids::NOTICE {
                self.notices
                    .push(i.params["text"].as_str().unwrap().to_owned());
                continue;
            }
            self.h.exec(&i);
        }
        out
    }

    /// The file is saved with `items`, and the layers follow: the undo step that makes.
    fn follow(&mut self, items: Vec<AiItem>) {
        let link = PrimPath::new(crate::artwork::follow::LINKS).unwrap();
        let link = self.h.stage.children(&link)[0].clone();
        let noted = |f: &Self| f.h.stage.prim(&link).unwrap().value("file:mtime").cloned();
        let before = noted(self);
        self.save(items);
        self.frames(Duration::from_secs(8), |f| noted(f) != before);
        assert_ne!(noted(self), before, "nothing came of the save");
        self.frames(Duration::from_millis(40), |_| false);
    }

    fn layers(&self) -> Vec<String> {
        let layers = query::comp_layers(&self.h.stage, &self.comp);
        let name = |l: &PrimPath| query::display_name_of(&self.h.stage, l);
        layers.iter().map(name).collect()
    }

    fn layer(&self, name: &str) -> PrimPath {
        let layers = query::comp_layers(&self.h.stage, &self.comp);
        let is = |l: &&PrimPath| query::display_name_of(&self.h.stage, l) == name;
        let found = layers.iter().find(is);
        found
            .unwrap_or_else(|| panic!("{name}: {:?}", self.layers()))
            .clone()
    }

    fn value(&self, layer: &str, attr: &str) -> Option<Value> {
        let view = self.h.stage.prim(&self.layer(layer)).unwrap();
        view.value(attr).cloned()
    }

    /// The prims of a type within a layer.
    fn within(&self, layer: &str, ty: &PrimType) -> Vec<PrimPath> {
        let layer = self.layer(layer);
        let mut all = self.h.stage.traverse();
        all.retain(|p| layer.is_prefix_of(p) && self.h.stage.prim(p).unwrap().is_a(ty));
        all
    }

    /// Of its first fill.
    fn color(&self, layer: &str) -> [i32; 3] {
        let fill = self.within(layer, &PrimType::FILL)[0].clone();
        match self.h.stage.prim(&fill).unwrap().value("color") {
            Some(Value::Color([r, g, b, _])) => [r, g, b].map(|v| (v * 255.0).round() as i32),
            other => panic!("{other:?}"),
        }
    }

    fn set(&mut self, path: &PrimPath, attr: &str, value: Value) {
        let params = json!({"path": path, "attr": attr, "value": value});
        self.h.run("attr.set", params);
    }
}

fn three() -> Vec<AiItem> {
    vec![
        named("Card", [100.0, 100.0], 80.0, RED),
        unnamed([300.0, 100.0], 40.0, BLUE),
        text(None, "Hello", [50.0, 300.0]),
    ]
}

/// What only changed in the file changes here, in one undo step; the rest is not touched.
#[test]
fn what_is_changed_in_the_file_is_changed_here() {
    let mut f = Follow::new(three(), three());
    assert_eq!(f.layers(), ["Card", "Art 2", "Hello"]);
    let items = f.h.stage.children(&PrimPath::root());
    let seen = |i: &PrimPath| crate::project::item_kind(&f.h.stage, i).is_some();
    assert!(
        !items
            .iter()
            .any(|i| i.name().contains("artwork") && seen(i))
    );
    // The same file again: nothing is anybody's step.
    let steps = f.h.stage.undo_label(&f.h.author).map(str::to_owned);
    f.follow(three());
    assert_eq!(f.h.stage.undo_label(&f.h.author).map(str::to_owned), steps);
    let before = f.h.stage.reading_copy();
    f.follow(vec![
        named("Card", [100.0, 100.0], 80.0, GREEN),
        unnamed([320.0, 110.0], 60.0, BLUE),
        text(None, "Hello there", [50.0, 300.0]),
    ]);
    assert_eq!(f.layers(), ["Card", "Art 2", "Hello there"]);
    assert_eq!(f.color("Card"), [0, 255, 0]);
    assert_eq!(f.color("Art 2"), [0, 0, 255]);
    let place = Some(Value::Vec3([350.0, 140.0, 0.0]));
    assert_eq!(f.value("Art 2", "transform:position"), place);
    let Some(Value::TextDocument(words)) = f.value("Hello there", "text:source") else {
        panic!("no text")
    };
    assert_eq!(words.text, "Hello there");
    assert_eq!(f.notices, [""; 0], "it is seen");
    f.h.stage.undo(&f.h.author).unwrap();
    assert_eq!(f.color("Card"), [255, 0, 0]);
    let same = |p: &PrimPath| {
        let of = |s: &Stage| {
            let view = s.prim(p)?;
            let names = view.attr_names();
            Some(
                names
                    .into_iter()
                    .map(|n| (n.to_owned(), view.attr(n).cloned()))
                    .collect::<Vec<_>>(),
            )
        };
        of(&f.h.stage) == of(&before)
    };
    assert!(
        f.h.stage.traverse().iter().all(same),
        "one step takes all of it back"
    );
}

/// What the user did in BAE stays: where a layer is, keyframes, a colour, an effect. What the
/// file changed beside that comes.
#[test]
fn what_is_changed_in_bae_stays() {
    let mut f = Follow::new(three(), three());
    // Moved, turned and scaled; the other has keyframes on its place.
    let (card, art) = (f.layer("Card"), f.layer("Art 2"));
    f.set(
        &card,
        "transform:position",
        Value::Vec3([500.0, 200.0, 0.0]),
    );
    f.set(&card, "transform:rotation", Value::Float(90.0));
    f.set(&card, "transform:scale", Value::Vec3([200.0, 200.0, 100.0]));
    for (at, x) in [(0.0, 320.0), (1.0, 600.0)] {
        let value = Value::Vec3([x, 120.0, 0.0]);
        let key = Keyframe::linear(value);
        f.h.run(
            "key.set",
            json!({"path": art, "attr": "transform:position",
            "time": Time::from_seconds(at), "keyframe": key}),
        );
    }
    let fill = f.within("Art 2", &PrimType::FILL)[0].clone();
    f.set(&fill, "color", Value::Color([1.0, 1.0, 0.0, 1.0]));
    f.h.run(
        "effect.apply",
        json!({"layers": [card], "match_name": "ADBE Fill"}),
    );
    f.follow(vec![
        // Wider to the right, another colour.
        named("Card", [100.0, 100.0], 100.0, GREEN),
        // Another colour here, too, and moved.
        unnamed([310.0, 100.0], 40.0, RED),
        text(None, "Hello", [50.0, 300.0]),
    ]);
    // The card is where it was put; its corner is still where that had it.
    let place = Some(Value::Vec3([500.0, 200.0, 0.0]));
    assert_eq!(f.value("Card", "transform:position"), place);
    assert_eq!(
        f.value("Card", "transform:rotation"),
        Some(Value::Float(90.0))
    );
    // (Its middle in the file moved by 10, 10; the drawing is around that.)
    let anchor = Some(Value::Vec3([-10.0, -10.0, 0.0]));
    assert_eq!(f.value("Card", "transform:anchor_point"), anchor);
    assert_eq!(f.color("Card"), [0, 255, 0]);
    assert!(f.h.stage.traverse().iter().any(|p| card.is_prefix_of(p)
        && p.name().to_lowercase().contains("fill")
        && p.to_string().contains("/effects/")));
    // The keyframes are those of before, and what they move is 10 to the right.
    let view = f.h.stage.prim(&art).unwrap();
    let keys = &view.attr("transform:position").unwrap().keyframes;
    assert_eq!(keys.len(), 2);
    let anchor = Some(Value::Vec3([-10.0, 0.0, 0.0]));
    assert_eq!(f.value("Art 2", "transform:anchor_point"), anchor);
    assert_eq!(f.color("Art 2"), [255, 255, 0]);
    assert_eq!(f.notices.len(), 1, "{:?}", f.notices);
    assert!(f.notices[0].contains("Art 2"), "{:?}", f.notices);
    // It is said once: the next save changes something else.
    f.notices.clear();
    f.follow(vec![
        named("Card", [100.0, 100.0], 100.0, BLUE),
        unnamed([310.0, 100.0], 40.0, RED),
        text(None, "Hello", [50.0, 300.0]),
    ]);
    assert_eq!(
        (f.color("Card"), f.color("Art 2")),
        ([0, 0, 255], [255, 255, 0])
    );
    assert_eq!(f.notices, [""; 0]);
}

/// A layer goes with its object if nobody did anything with it; what was not copied does not
/// come, unless all there was had been.
#[test]
fn objects_come_and_go() {
    let four = || {
        let mut all = three();
        all.push(named("Dot", [500.0, 50.0], 20.0, GREEN));
        all
    };
    // Three of four were copied.
    let mut f = Follow::new(three(), four());
    let mut now = four();
    now.remove(1);
    now.push(named("New", [10.0, 10.0], 20.0, RED));
    f.follow(now);
    assert_eq!(f.layers(), ["Card", "Hello"]);
    assert!(f.notices[0].contains("Art 2"), "{:?}", f.notices);
    f.h.stage.undo(&f.h.author).unwrap();
    assert_eq!(f.layers(), ["Card", "Art 2", "Hello"]);

    // All of them; one is used by another layer, one has an effect.
    let mut f = Follow::new(four(), four());
    let (card, dot, art) = (f.layer("Card"), f.layer("Dot"), f.layer("Art 2"));
    f.h.run("layer.set_parent", json!({"layers": [card], "parent": dot}));
    f.h.run(
        "effect.apply",
        json!({"layers": [art], "match_name": "ADBE Fill"}),
    );
    let mut now = three();
    now.insert(1, named("New", [10.0, 10.0], 20.0, RED));
    f.follow(now);
    assert_eq!(f.layers(), ["Card", "New", "Art 2", "Hello", "Dot"]);
    assert!(f.notices[0].contains("Dot"), "{:?}", f.notices);
    // Two beside each other, and one below all.
    f.notices.clear();
    let more = |color| {
        let mut now = three();
        now.insert(1, named("New", [10.0, 10.0], 20.0, color));
        now.insert(3, named("One", [410.0, 10.0], 25.0, BLUE));
        now.insert(4, named("Two", [440.0, 10.0], 30.0, BLUE));
        now.push(named("Last", [470.0, 10.0], 35.0, BLUE));
        now
    };
    f.follow(more(RED));
    let all = ["Card", "New", "Art 2", "One", "Two", "Hello", "Last", "Dot"];
    assert_eq!(f.layers(), all);
    // The new ones follow, too, and take the file's order.
    f.follow({
        let mut now = more(BLUE);
        now.swap(1, 4);
        now
    });
    let all = ["Card", "Two", "Art 2", "One", "New", "Hello", "Last", "Dot"];
    assert_eq!(f.layers(), all);
    assert_eq!(f.color("New"), [0, 0, 255]);
}

/// When most of the objects are gone at once none is deleted: the user is asked.
#[test]
fn more_than_a_third_gone_is_asked_about() {
    let mut f = Follow::new(three(), three());
    f.follow(vec![named("Card", [100.0, 100.0], 80.0, GREEN)]);
    assert_eq!(f.layers(), ["Card", "Art 2", "Hello"]);
    assert_eq!(f.color("Card"), [0, 255, 0]);
    assert!(f.notices[0].contains("Art 2, Hello"), "{:?}", f.notices);
    let followers = f.h.resources.get::<Arc<Followers>>().unwrap().clone();
    assert_eq!(followers.take_lost().len(), 2);
}

/// The file's order, unless the layers were put in another one here.
#[test]
fn layers_take_the_order_of_the_file() {
    let turned = || {
        let mut all = three();
        all.swap(0, 2);
        all
    };
    let mut f = Follow::new(three(), three());
    // (A layer of the user's own stays between them.)
    f.h.run(
        "layer.create",
        json!({"comp": f.comp, "kind": "null", "name": "Own", "index": 1}),
    );
    f.follow(turned());
    assert_eq!(f.layers(), ["Hello", "Own", "Art 2", "Card"]);
    let hello = f.layer("Hello");
    f.h.run("layer.reorder", json!({"layers": [hello], "index": 3}));
    f.follow(three());
    assert_eq!(f.layers(), ["Own", "Art 2", "Card", "Hello"]);
}

/// Drawings with outlines at their place in the artboard: all of it moved, some of it in other
/// colours, one gone.
#[test]
fn a_moved_drawing_is_known_again() {
    let many = |by: f64, blue: usize| -> Vec<AiItem> {
        let one = |i: usize| {
            let at = [by + 30.0 * (i % 20) as f64, by + 30.0 * (i / 20) as f64];
            unnamed(
                at,
                20.0,
                if i < blue {
                    BLUE
                } else {
                    [0.0, i as f32 / 200.0, 0.0, 1.0]
                },
            )
        };
        (0..200).map(one).collect()
    };
    let placing = Placing {
        flat: true,
        ..Placing::default()
    };
    let mut f = Follow::placed(placing, many(0.0, 0), many(0.0, 0));
    let before = query::comp_layers(&f.h.stage, &f.comp);
    let color = |f: &Follow, i: usize| f.color(&query::display_name_of(&f.h.stage, &before[i]));
    let mut now = many(7.5, 0);
    now.remove(50);
    f.follow(now);
    let after = query::comp_layers(&f.h.stage, &f.comp);
    let mut left = before.clone();
    left.remove(50);
    assert_eq!(after, left);
    assert_eq!(color(&f, 100), [0, 128, 0]);
    let mut now = many(7.5, 100);
    now.remove(50);
    f.notices.clear();
    f.follow(now);
    assert_eq!(query::comp_layers(&f.h.stage, &f.comp), left);
    assert_eq!((color(&f, 99), color(&f, 100)), ([0, 0, 255], [0, 128, 0]));
    assert_eq!(f.notices, [""; 0]);
}

/// Saved while the project was closed, it is said, and done when the user asks for it.
#[test]
fn a_file_saved_since_is_the_users_to_take() {
    let mut f = Follow::new(three(), three());
    // As when BAE starts again.
    f.h.resources.insert(Arc::new(Followers::default()));
    f.h.resources.insert(Arc::new(FocusReload::default()));
    let mut now = three();
    now[0] = named("Card", [100.0, 100.0], 80.0, GREEN);
    f.save(now);
    f.frames(Duration::from_secs(5), |f| !f.notices.is_empty());
    assert!(f.notices[0].contains("art.ai"), "{:?}", f.notices);
    f.frames(Duration::from_millis(100), |_| false);
    assert_eq!(f.color("Card"), [255, 0, 0]);
    let card = f.layer("Card");
    f.h.session().lock().selected_layers = vec![card];
    let (file, session) = (f.file.clone(), f.h.session());
    let originals = f.panel(|_, cx| follow::originals(cx, &session));
    let whole = |p: &PathBuf| p.canonicalize().unwrap();
    let originals: Vec<PathBuf> = originals.iter().map(whole).collect();
    assert_eq!(originals, [whole(&file)]);
    let off = f.panel(|_, cx| (follow::is_selected(cx, &session), follow::off(cx, &session)));
    assert_eq!(off, (true, vec![follow::DELETE_GONE]));
    f.panel(|_, cx| assert!(follow::chosen(cx, &session, follow::UPDATE)));
    f.frames(Duration::from_secs(5), |f| f.color("Card") != [255, 0, 0]);
    assert_eq!(f.color("Card"), [0, 255, 0]);
    assert_eq!(f.notices.len(), 1, "{:?}", f.notices);
}

/// Texts that became shapes stay as they are, and are no reason to bring in the texts.
#[test]
fn texts_made_outlines_stay() {
    let placing = Placing {
        outlines: true,
        ..Placing::default()
    };
    let mut f = Follow::placed(placing, three(), three());
    let before = f.layers();
    assert_eq!(before.len(), 3);
    f.follow(vec![
        named("Card", [100.0, 100.0], 80.0, GREEN),
        unnamed([300.0, 100.0], 40.0, BLUE),
        text(None, "Other words", [80.0, 280.0]),
    ]);
    assert_eq!(f.layers(), before);
    assert_eq!(f.color("Card"), [0, 255, 0]);
    assert_eq!(f.notices, [""; 0]);
}

/// A group with a text in it is a comp here: that is followed inside. A copy of a layer follows
/// as well; one that was disconnected does not.
#[test]
fn groups_and_copies_follow() {
    let group = |color, words: &str| {
        let mut g = AiGroup::new(Some("Badge".into()));
        g.items = vec![
            text(Some("Label"), words, [210.0, 230.0]),
            named("Plate", [200.0, 200.0], 100.0, color),
        ];
        AiItem::Group(g)
    };
    let all = |color, words: &str| {
        vec![
            group(color, words),
            named("Card", [10.0, 10.0], 50.0, color),
        ]
    };
    let mut f = Follow::new(all(RED, "No 7"), all(RED, "No 7"));
    let card = f.layer("Card");
    for _ in 0..2 {
        f.h.run("layer.duplicate", json!({"layers": [card]}));
    }
    let copies = |f: &Follow| {
        let layers = query::comp_layers(&f.h.stage, &f.comp);
        let is = |l: &&PrimPath| query::display_name_of(&f.h.stage, l).starts_with("Card");
        layers.iter().filter(is).cloned().collect::<Vec<_>>()
    };
    let last = copies(&f).pop().unwrap();
    let alone = copies(&f)[0].clone();
    f.h.run("layer.unlink_artwork", json!({"layers": [alone]}));
    f.set(
        &last,
        "transform:position",
        Value::Vec3([300.0, 300.0, 0.0]),
    );
    let session = f.h.session();
    session.lock().selected_layers = vec![alone.clone()];
    assert!(!f.panel(|_, cx| follow::is_selected(cx, &session)));
    f.follow(all(BLUE, "No 8"));
    let color = |f: &Follow, layer: &PrimPath| {
        let all = f.h.stage.traverse();
        let fill = all
            .iter()
            .find(|p| layer.is_prefix_of(p) && f.h.stage.prim(p).unwrap().is_a(&PrimType::FILL));
        f.h.stage
            .prim(fill.unwrap())
            .unwrap()
            .value("color")
            .cloned()
    };
    let blue = Some(Value::Color([0.0, 0.0, 1.0, 1.0]));
    for copy in copies(&f) {
        assert_eq!(color(&f, &copy) == blue, copy != alone, "{copy}");
    }
    let badge = f.h.stage.prim(&f.layer("Badge")).unwrap();
    let comp = badge
        .value("source")
        .unwrap()
        .as_prim_ref()
        .unwrap()
        .clone();
    let inside = query::comp_layers(&f.h.stage, &comp);
    assert_eq!(inside.len(), 2);
    let words =
        f.h.stage
            .prim(&inside[0])
            .unwrap()
            .value("text:source")
            .cloned();
    let Some(Value::TextDocument(words)) = words else {
        panic!("{words:?}")
    };
    assert_eq!(words.text, "No 8");
    assert_eq!(color(&f, &inside[1]), blue);
}
