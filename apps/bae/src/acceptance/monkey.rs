//! A hand that does anything: clicks, drags, keys, menu items and typing at
//! random in the whole window. Nothing it does may bring BAE down, hang a
//! frame, leave an undo that does not lead back, or make a project that does
//! not come back from its file as it was.
//!
//! The same seed does the same things. A failure prints the seed and what was
//! done since the last check. Longer runs, one seed after the other:
//!
//! ```text
//! BAE_MONKEY_SEEDS=100..140 BAE_MONKEY_STEPS=1500 cargo test --release -p bae monkey
//! ```
//!
//! `BAE_MONKEY_GPU=1`: with the GPU preview. `BAE_MONKEY_PROJECT=<file>`: in a
//! copy of that project instead of a small one; of a `.txt` with a path per
//! line each seed takes the next. `BAE_MONKEY_KEEP=<folder>`: what it made is
//! saved there as AE projects, to open in After Effects
//! (`tools/ae/open_all.jsx`), and what is in each is printed.
//! `BAE_MONKEY_FRESH=5`: every fifth evaluation is compared with one from
//! scratch (`STALE`) and pictures with the same drawn after the caches are
//! emptied (`PICTURE`; both in `BAE_MONKEY_PICTURES=<folder>`), with more of
//! what changes many layers at once.
//!
//! `BAE_MONKEY_SAVE=<folder>`: each project is saved there at the end.
//!
//! The run ends when it holds more than `BAE_MONKEY_MEMORY` GiB (6), before
//! the machine runs out: a leak, or a comp that got out of hand.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use super::*;

/// A frame that takes this long hangs (debug builds are many times slower).
const HANGS: Duration = Duration::from_secs(if cfg!(debug_assertions) { 30 } else { 5 });

/// Layers a comp may have here before half of them go: what doubles them
/// (Select All, Duplicate) would soon be all a run does.
const MANY: usize = 400;

/// Menu items that leave the window, or the app: nothing to try here.
const LEAVE_ALONE: &[&str] = &[
    "quit",
    "exit",
    "purge",
    "cache",
    "cep",
    "extension",
    "script",
    "browse",
    "help",
    "url",
    "reveal",
    "install",
    "plugin",
];

pub(super) struct Rng(pub(super) u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub(super) fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub(super) fn of<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.below(all.len())]
    }

    fn within(&mut self, r: Rect) -> Pos2 {
        let mut part = || self.below(1000) as f32 / 1000.0;
        let (x, y) = (part(), part());
        r.min + r.size() * egui::vec2(x, y)
    }
}

struct Monkey {
    h: Ui,
    rng: Rng,
    /// Where it saves, and what it saved.
    dir: PathBuf,
    saved: Vec<PathBuf>,
    /// What it did, the last things last.
    did: Vec<String>,
    slowest: (Duration, String),
    /// Where the interface stood still: a frame's time, the work in it, and
    /// which of the things it did.
    stops: Vec<(Duration, Duration, usize)>,
    /// `BAE_MONKEY_FRESH`: what is kept is compared with what is worked out
    /// anew, and how many pictures were.
    fresh: bool,
    pictures: usize,
    /// How much of it was done when all was well.
    checked: usize,
}

const KEYS: &[Key] = &[
    Key::A,
    Key::B,
    Key::C,
    Key::D,
    Key::E,
    Key::F,
    Key::G,
    Key::H,
    Key::I,
    Key::J,
    Key::K,
    Key::L,
    Key::M,
    Key::N,
    Key::O,
    Key::P,
    Key::R,
    Key::S,
    Key::T,
    Key::U,
    Key::V,
    Key::W,
    Key::X,
    Key::Y,
    Key::Z,
    Key::Num0,
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num5,
    Key::Num9,
    Key::Space,
    Key::Enter,
    Key::Escape,
    Key::Tab,
    Key::Delete,
    Key::Backspace,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::Minus,
    Key::Equals,
    Key::OpenBracket,
    Key::CloseBracket,
    Key::Comma,
    Key::Period,
    Key::Slash,
    Key::F2,
    Key::F3,
    Key::F4,
    Key::F9,
];

const TYPED: &[&str] = &[
    "0",
    "1",
    "12.5",
    "-40",
    "999999999",
    "-0",
    "1e40",
    "nan",
    "50%",
    "00:00:10:00",
    "合成 名字",
    "a/b\\c:*?",
    "wiggle(2, 30)",
    "time * 100",
    "thisComp.layer(1).position",
    "👩‍👩‍👧 é",
    "=",
    "",
];

impl Monkey {
    fn new(seed: u64, dir: &Path) -> Self {
        let mut gui = Gui::new();
        if std::env::var_os("BAE_MONKEY_GPU").is_some() {
            assert!(gui.with_gpu(), "no GPU");
            // As in the app: this thread does not wait for shaders.
            bae_render::set_interactive_thread(true);
        }
        let mut monkey = Self {
            h: gui_with(gui),
            rng: Rng(seed),
            dir: dir.to_owned(),
            saved: Vec::new(),
            did: Vec::new(),
            slowest: (Duration::ZERO, String::new()),
            stops: Vec::new(),
            fresh: std::env::var_os("BAE_MONKEY_FRESH").is_some(),
            pictures: 0,
            checked: 0,
        };
        match project(seed) {
            // (A copy: it saves over what it opened.)
            Some(file) => {
                let copy = dir.join(file.file_name().expect("a file"));
                std::fs::copy(&file, &copy).expect("copy the project");
                let h = &mut monkey.h;
                h.state_mut().dialogs.open.push_back(Some(copy));
                h.state_mut().invoke(Invocation::new(ids::OPEN_PROJECT));
                settle(h);
                let errors = &h.state().dialogs.errors;
                assert!(errors.is_empty(), "{errors:?}");
                // Footage alone: a comp to work in.
                if bae_motion::query::comps(h.state().stage()).is_empty() {
                    key(h, Modifiers::COMMAND, Key::N);
                    key(h, Modifiers::NONE, Key::Enter);
                    settle(h);
                }
                let comps = bae_motion::query::comps(h.state().stage());
                let comp = monkey.rng.of(&comps).clone();
                monkey.h.state().session().lock().open_comp(&comp);
            }
            None => comp_with(
                &mut monkey.h,
                &[
                    "motion.layer.new.solid",
                    "motion.layer.new.text",
                    "motion.layer.new.camera",
                    "motion.layer.new.null",
                    "shape:rect",
                    "motion.layer.new.adjustment",
                ],
            ),
        }
        settle(&mut monkey.h);
        monkey
    }

    /// Answers for the questions the next step may bring up.
    fn answers(&mut self) {
        use UnsavedChoice::{Cancel, DontSave, Save};
        let answer = *self.rng.of(&[Save, DontSave, Cancel]);
        let kind = *self.rng.of(&["bae", "baez", "aep"]);
        let to = self.dir.join(format!("{}.{kind}", self.rng.below(6)));
        self.saved.retain(|p| p.exists());
        let from = match self.saved.is_empty() {
            true => None,
            false => Some(self.rng.of(&self.saved).clone()),
        };
        if !self.saved.contains(&to) {
            self.saved.push(to.clone());
        }
        self.h.state_mut().dialogs = Script {
            open: [from].into(),
            save: [Some(to)].into(),
            answers: [answer].into(),
            replace: [true].into(),
            ..Script::default()
        };
    }

    /// A place worth a click: mostly on something with a name, or anywhere.
    fn place(&mut self) -> Pos2 {
        use egui_kittest::kittest::NodeT as _;
        if self.rng.chance(75) {
            let screen = self.h.ctx.content_rect();
            let all: Vec<Rect> = self
                .h
                .root()
                .children_recursive()
                .filter(|n| {
                    use egui::accesskit::Role;
                    let n = n.accesskit_node();
                    n.bounding_box().is_some()
                        && !matches!(
                            n.role(),
                            Role::GenericContainer | Role::TextRun | Role::Window | Role::Unknown
                        )
                })
                .map(|n| n.rect().intersect(screen))
                .filter(|r| r.is_positive() && r.area() < 0.4 * screen.area())
                .collect();
            if !all.is_empty() {
                let r = *self.rng.of(&all);
                return self.rng.within(r);
            }
        }
        self.rng.within(self.h.ctx.content_rect())
    }

    fn modifiers(&mut self) -> Modifiers {
        *self.rng.of(&[
            Modifiers::NONE,
            Modifiers::NONE,
            Modifiers::NONE,
            Modifiers::SHIFT,
            Modifiers::ALT,
            Modifiers::COMMAND,
            Modifiers::COMMAND | Modifiers::SHIFT,
            Modifiers::COMMAND | Modifiers::ALT,
        ])
    }

    /// Half of the layers of a comp with more than [`MANY`] go.
    fn keep_it_small(&mut self) {
        let Some(comp) = self.h.state().active_comp() else {
            return;
        };
        let all = bae_motion::query::comp_layers(self.h.state().stage(), &comp);
        if all.len() > MANY {
            self.doing(format!("half of {} layers go", all.len()));
            let half = serde_json::json!({"paths": all[..all.len() / 2]});
            let doc = &mut self.h.state_mut().doc;
            doc.run(&Invocation::with_params("item.delete", half));
            settle(&mut self.h);
        }
    }

    fn step(&mut self) {
        self.keep_it_small();
        self.answers();
        SLOW_FRAMES.take();
        let began = Instant::now();
        let what = self.anything();
        let took = began.elapsed();
        let at = self.did.len() - 1;
        for wrong in bae_anim::fresh::take() {
            println!("STALE\t{at}\t{}\t{wrong}", self.did[at]);
        }
        let stops = SLOW_FRAMES.take().into_iter();
        self.stops
            .extend(stops.map(|(took, work)| (took, work, at)));
        if took > self.slowest.0 {
            self.slowest = (took, what);
        }
    }

    fn doing(&mut self, what: String) -> String {
        self.did.push(what.clone());
        *DOING.lock().unwrap() = format!("#{} {what}", self.did.len() - 1);
        what
    }

    /// What the caches of compiled comps and of frames find hardest: many
    /// layers at once, their order, parents, mattes and the comp's length.
    fn layers(&mut self) -> String {
        let Some(comp) = self.h.state().active_comp() else {
            return self.doing("no comp".into());
        };
        let all = bae_motion::query::comp_layers(self.h.state().stage(), &comp);
        if all.is_empty() {
            return self.doing("no layers".into());
        }
        let some = |rng: &mut Rng| {
            let from = rng.below(all.len());
            let n = 1 + rng.below((all.len() - from).min(6));
            all[from..from + n].to_vec()
        };
        let (id, params) = match self.rng.below(12) {
            0 | 1 => {
                // Doubled until there are hundreds.
                let n = if all.len() <= MANY / 2 { all.len() } else { 1 };
                ("layer.duplicate", serde_json::json!({"layers": all[..n]}))
            }
            2 | 3 => {
                let layers = some(&mut self.rng);
                let index = self.rng.below(all.len());
                (
                    "layer.reorder",
                    serde_json::json!({"layers": layers, "index": index}),
                )
            }
            4 | 5 => {
                let layers = some(&mut self.rng);
                let parent = self.rng.chance(80).then(|| self.rng.of(&all).clone());
                let keep = self.rng.chance(50);
                (
                    "layer.set_parent",
                    serde_json::json!({
                    "layers": layers, "parent": parent, "keep_transform": keep}),
                )
            }
            6 | 7 => {
                let layer = self.rng.of(&all).clone();
                let source = self.rng.of(&all).clone();
                let kinds = ["alpha", "luma_inverted", "none", "alpha_inverted"];
                let kind = *self.rng.of(&kinds);
                (
                    "layer.set_track_matte",
                    serde_json::json!({
                    "layers": [layer], "matte": kind, "source": source}),
                )
            }
            8 => {
                let seconds = 0.2 + self.rng.below(80) as f64 / 10.0;
                let duration = bae_model::Time::from_seconds(seconds);
                (
                    "comp.set_settings",
                    serde_json::json!({"comp": comp, "duration": duration}),
                )
            }
            9 => {
                let n = (all.len() / 2).max(1);
                ("layer.delete", serde_json::json!({"layers": all[..n]}))
            }
            10 => {
                let names = ["A", "B", "thing", "é 1"];
                let name = *self.rng.of(&names);
                let layer = self.rng.of(&all).clone();
                (
                    "layer.rename",
                    serde_json::json!({"layer": layer, "name": name}),
                )
            }
            _ if all.len() > MANY / 2 => return self.doing("many layers".into()),
            _ => {
                for k in [Key::A, Key::D] {
                    key(&mut self.h, Modifiers::COMMAND, k);
                }
                return self.doing("select all, duplicate".into());
            }
        };
        let what = self.doing(format!("{id} of {} layers", all.len()));
        self.h
            .state_mut()
            .invoke(Invocation::with_params(id, params));
        settle(&mut self.h);
        what
    }

    /// The picture of the viewer against the same one drawn with every cache
    /// emptied.
    fn compare_picture(&mut self, seed: u64) {
        let app = &self.h.state().app;
        let (Some(gpu), Some(registry)) = (
            app.resource::<Arc<bae_gpu::GpuContext>>().cloned(),
            app.resource::<Arc<bae_gpu::viewport::ViewportTextureRegistry>>()
                .cloned(),
        ) else {
            return;
        };
        let pixels = |h: &Ui| {
            let id = project_playback::picture(h, &registry)?;
            let shown = registry.snapshot().into_iter();
            let shown = shown.filter(|v| v.display_handle == Some(id));
            let texture = shown.filter_map(|v| v.texture).next()?;
            let read = bae_gpu::transfer::read_texture(&gpu, texture.view.texture());
            read.ok().map(|i| (i.width, i.height, i.data))
        };
        // Until it stays the same for a while.
        let settled = |h: &mut Ui| {
            let (mut last, mut same) = (None, 0);
            for _ in 0..400 {
                for _ in 0..3 {
                    frame(h);
                    std::thread::sleep(Duration::from_millis(8));
                }
                let now = pixels(h);
                same = if now == last { same + 1 } else { 0 };
                last = now;
                if same >= 60 {
                    break;
                }
            }
            last
        };
        let kept = settled(&mut self.h);
        let purge = serde_json::json!({"what": "all_memory"});
        self.h
            .state_mut()
            .invoke(Invocation::with_params("motion.edit.purge", purge));
        let anew = settled(&mut self.h);
        let (Some(a), Some(b)) = (kept, anew) else {
            return;
        };
        self.pictures += 1;
        let most = if (a.0, a.1) != (b.0, b.1) {
            255
        } else {
            let each = a.2.iter().zip(&b.2).map(|(a, b)| a.abs_diff(*b));
            each.max().unwrap_or(0)
        };
        if most > 2 {
            // To look at (`BAE_MONKEY_PICTURES=<folder>`).
            if let Some(folder) = std::env::var_os("BAE_MONKEY_PICTURES") {
                for (which, (w, h, data)) in [("kept", &a), ("anew", &b)] {
                    let name = format!("{seed}-{}-{which}.ppm", self.did.len());
                    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
                    let pixels = data.as_chunks::<4>().0.iter();
                    out.extend(pixels.flat_map(|p| [p[0], p[1], p[2]]));
                    std::fs::write(Path::new(&folder).join(name), out).unwrap();
                }
            }
            let n = a.2.iter().zip(&b.2).filter(|(a, b)| a.abs_diff(**b) > 2);
            println!(
                "PICTURE\t{seed}\t{} at most {most}, {} values of {}, {}x{} and {}x{}",
                self.did.len(),
                n.count(),
                a.2.len(),
                a.0,
                a.1,
                b.0,
                b.1
            );
        }
    }

    fn anything(&mut self) -> String {
        if self.fresh && self.rng.chance(35) {
            return self.layers();
        }
        match self.rng.below(100) {
            0..26 => {
                let (p, m) = (self.place(), self.modifiers());
                let what = self.doing(format!("click {p:?} {m:?}"));
                click_at_mods(&mut self.h, p, m);
                what
            }
            26..31 => {
                let p = self.place();
                let what = self.doing(format!("double-click {p:?}"));
                double_click_at(&mut self.h, p);
                what
            }
            31..36 => {
                let p = self.place();
                let what = self.doing(format!("right click {p:?}"));
                send(&mut self.h, Event::PointerMoved(p));
                for pressed in [true, false] {
                    send(
                        &mut self.h,
                        Event::PointerButton {
                            pos: p,
                            button: PointerButton::Secondary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    );
                }
                settle(&mut self.h);
                what
            }
            36..52 => {
                let from = self.place();
                let to = match self.rng.chance(60) {
                    true => {
                        let by = Rect::from_center_size(from, egui::vec2(240.0, 160.0));
                        self.rng.within(by)
                    }
                    false => self.place(),
                };
                let m = self.modifiers();
                let what = self.doing(format!("drag {from:?} to {to:?} {m:?}"));
                drag(&mut self.h, from, to, m);
                what
            }
            52..70 => {
                let (k, m) = (*self.rng.of(KEYS), self.modifiers());
                let what = self.doing(format!("key {m:?} {k:?}"));
                // The keys that leave the app, and Copy, Cut and Paste as the
                // system sends them.
                if m.command && k == Key::Q {
                    return what;
                }
                let clipboard = match k {
                    Key::C if m == Modifiers::COMMAND => Some(Event::Copy),
                    Key::X if m == Modifiers::COMMAND => Some(Event::Cut),
                    Key::V if m == Modifiers::COMMAND => {
                        Some(Event::Paste((*self.rng.of(TYPED)).to_owned()))
                    }
                    _ => None,
                };
                match clipboard {
                    Some(event) => {
                        send(&mut self.h, event);
                        settle(&mut self.h);
                    }
                    None => key(&mut self.h, m, k),
                }
                what
            }
            70..84 => {
                let items: Vec<_> = self
                    .h
                    .state()
                    .menu_items()
                    .into_iter()
                    .filter(|i| {
                        let id = i.id.to_lowercase();
                        i.enabled && !LEAVE_ALONE.iter().any(|no| id.contains(no))
                    })
                    .map(|i| i.id)
                    .collect();
                if items.is_empty() {
                    return self.doing("no menu".into());
                }
                let id = self.rng.of(&items).clone();
                let what = self.doing(format!("menu {id}"));
                self.h.state_mut().menu(&id);
                settle(&mut self.h);
                what
            }
            84..91 => {
                let text = *self.rng.of(TYPED);
                let enter = self.rng.chance(60);
                let what = self.doing(format!("type {text:?}, Enter: {enter}"));
                type_text(&mut self.h, text);
                if enter {
                    key(&mut self.h, Modifiers::NONE, Key::Enter);
                }
                what
            }
            91..95 => {
                let p = self.place();
                let by = egui::vec2(
                    self.rng.below(400) as f32 - 200.0,
                    self.rng.below(800) as f32 - 400.0,
                );
                let m = self.modifiers();
                let what = self.doing(format!("wheel {by:?} at {p:?} {m:?}"));
                send(&mut self.h, Event::PointerMoved(p));
                send(
                    &mut self.h,
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: by,
                        phase: egui::TouchPhase::Move,
                        modifiers: m,
                    },
                );
                settle(&mut self.h);
                what
            }
            _ => {
                let times = 1 + self.rng.below(5);
                let shift = match self.rng.chance(40) {
                    true => Modifiers::SHIFT,
                    false => Modifiers::NONE,
                };
                let what = self.doing(format!("undo {times} times, redo: {}", shift.shift));
                for _ in 0..times {
                    press(&mut self.h, Modifiers::COMMAND | shift, Key::Z);
                }
                settle(&mut self.h);
                what
            }
        }
    }

    /// Lets go of what is open or being edited.
    fn leave(&mut self) {
        for _ in 0..6 {
            key(&mut self.h, Modifiers::NONE, Key::Escape);
        }
        if self.h.state().is_playing() {
            key(&mut self.h, Modifiers::NONE, Key::Space);
        }
        settle(&mut self.h);
    }

    fn project(&self) -> String {
        lines(self.h.state().stage())
    }

    /// Undo leads back and redo forth, and the file holds the project.
    fn check(&mut self) {
        self.leave();
        if self.h.state().active_comp().is_none() {
            // Everything is closed: something to work on.
            key(&mut self.h, Modifiers::COMMAND, Key::N);
            key(&mut self.h, Modifiers::NONE, Key::Enter);
        }
        let now = self.project();
        // Each step back, then each step forth: the same states again.
        let doc = &mut self.h.state_mut().doc;
        let run =
            |doc: &mut Document, id| matches!(doc.run(&Invocation::new(id)), Outcome::Changed);
        let mut states = vec![now.clone()];
        while states.len() <= 12 && run(doc, ids::UNDO) {
            states.push(lines(doc.stage()));
        }
        states.pop();
        while let Some(before) = states.pop() {
            let step = doc.undo_state().1.unwrap_or_default();
            assert!(run(doc, ids::REDO), "{step} can be done again");
            let what = format!("undo and redo of “{step}”");
            same(&before, &lines(doc.stage()), &what);
        }
        settle(&mut self.h);
        same(&now, &self.project(), "undo and redo");

        // An earlier version is only looked at. A branch is saved with the
        // main line, which is what opens.
        let doc = &self.h.state().doc;
        if doc.versions().lock().viewing.is_some() {
            return;
        }
        let file = self.dir.join("monkey.bae");
        doc.save_copy(&file).expect("save");
        let mut again = Document::new(None);
        again.open(&file).expect("open what was saved");
        again.switch_line(&doc.line()).expect("the branch is there");
        same(&now, &lines(again.stage()), "save and open");
        self.checked = self.did.len();
    }

    /// The project as an AE project, for After Effects to open: what was
    /// edited of an `.aep` is changed in it.
    fn keep(&mut self, seed: u64, folder: &Path) {
        let name = format!("{seed}-{}.aep", self.did.len());
        let doc = &mut self.h.state_mut().doc;
        match doc.save_a_copy(&folder.join(&name)) {
            Ok(()) => {
                println!("KEPT\t{name}\t{}", corpus::counts(doc.stage()));
                // What it says comes back (AE's own look: `open_all.jsx`).
                let mut again = Document::new(None);
                match again.open(&folder.join(&name)) {
                    Ok(_) => {
                        for lost in ae_moves::looks_different(doc.stage(), again.stage()) {
                            println!("LOST\t{name}\t{lost}");
                        }
                    }
                    Err(e) => println!("LOST\t{name}\tdoes not open: {e:#}"),
                }
            }
            Err(e) => println!("REFUSED\t{name}\t{}", format!("{e:#}").replace('\n', " / ")),
        }
    }
}

/// The project to work in, if not a small new one.
fn project(seed: u64) -> Option<PathBuf> {
    let file = PathBuf::from(std::env::var_os("BAE_MONKEY_PROJECT")?);
    if file.extension().is_none_or(|e| e != "txt") {
        return Some(file);
    }
    let list = std::fs::read_to_string(file).expect("the list");
    let lines = list
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim());
    let files: Vec<&str> = lines.filter(|l| !l.is_empty()).collect();
    Some(files[seed as usize % files.len()].into())
}

pub(super) fn lines(stage: &Stage) -> String {
    format!("{:#}", bae_model::export_flattened_json(stage))
}

/// Fails with the first line that differs.
fn same(a: &str, b: &str, what: &str) {
    if let Some(how) = difference(a, b) {
        panic!("{what} changed the project {how}");
    }
}

/// Where two projects differ first.
pub(super) fn difference(a: &str, b: &str) -> Option<String> {
    if a == b {
        return None;
    }
    let (a, b): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
    let at = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let mut out = format!("({} to {} lines):", a.len(), b.len());
    for i in at.saturating_sub(6)..at + 6 {
        let line = |l: &[&str]| l.get(i).copied().unwrap_or("").to_owned();
        let _ = write!(out, "\n{:<70} | {}", line(&a), line(&b));
    }
    Some(out)
}

fn run(seed: u64, steps: usize) {
    let dir = tempfile::tempdir().unwrap();
    let mut monkey = Monkey::new(seed, dir.path());
    let kept = std::env::var_os("BAE_MONKEY_KEEP");
    let began = Instant::now();
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        for i in 1..=steps {
            monkey.step();
            assert!(monkey.slowest.0 < HANGS, "{:?} hangs", monkey.slowest);
            if i % 300 == 0 {
                println!("seed {seed}: {i} things in {:?}", began.elapsed());
            }
            if i % 60 == 0 {
                monkey.check();
                if monkey.fresh {
                    monkey.compare_picture(seed);
                }
                if let Some(folder) = &kept {
                    monkey.keep(seed, Path::new(folder));
                }
            }
        }
    }));
    // The project as it is at the end, or was when it broke.
    if let Some(folder) = std::env::var_os("BAE_MONKEY_SAVE") {
        let file = Path::new(&folder).join(format!("{seed}-{}.bae", monkey.did.len()));
        if let Err(e) = monkey.h.state().doc.save_copy(&file) {
            println!("seed {seed}: not saved: {e:#}");
        }
    }
    let failed: std::collections::BTreeSet<_> = (monkey.h.state().outcomes.iter())
        .filter(|(_, o)| o.starts_with("failed"))
        .map(|(id, o)| format!("{id}: {}", o.lines().next().unwrap_or_default()))
        .collect();
    let app = &monkey.h.state().app;
    let pictures = app
        .resource::<Arc<bae_gpu::viewport::ViewportTextureRegistry>>()
        .map_or(0, |r| {
            r.snapshot().iter().filter(|v| v.texture.is_some()).count()
        });
    println!(
        "seed {seed}: {} things in {:?}, slowest {:?}, pictures from the GPU: {pictures}, compared: {}, evaluations: {}; refused: {failed:#?}",
        monkey.did.len(),
        began.elapsed(),
        monkey.slowest,
        monkey.pictures,
        bae_anim::fresh::CHECKED.load(std::sync::atomic::Ordering::Relaxed),
    );
    for (took, work, at) in &monkey.stops {
        println!(
            "STOP\t{seed}\t{:.0} ms, {:.0} ms of work\t{at}\t{}",
            took.as_secs_f64() * 1e3,
            work.as_secs_f64() * 1e3,
            monkey.did[*at],
        );
    }
    if let Err(why) = done {
        println!(
            "seed {seed}, done since all was well:\n  {}",
            monkey.did[monkey.checked..].join("\n  ")
        );
        // Its state is what broke: not dropped, which could panic again.
        let _ = std::mem::ManuallyDrop::new(monkey);
        std::panic::resume_unwind(why);
    }
}

/// What it does now, for [`stop_above`].
static DOING: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Ends the process once it holds more than `most` GiB: nothing else can stop
/// it in the middle of a step.
#[cfg(target_os = "macos")]
fn stop_above(most: f64) {
    std::thread::spawn(move || {
        loop {
            let held = soak::Memory::footprint() as f64 / f64::from(1 << 30);
            if held > most {
                let cached = bae_media::memory::preview_ram().bytes() >> 20;
                let doing = DOING.lock().unwrap().clone();
                let gpu = bae_media::memory::gpu_memory().map_or(0, |m| m.used) >> 20;
                eprintln!(
                    "MEMORY: {held:.1} GiB, {gpu} MiB on the GPU, {cached} MiB pictures in RAM: {doing}"
                );
                // What it is, and who asked for it.
                let me = std::process::id().to_string();
                for (tool, how) in [("footprint", vec!["-p", &me]), ("sample", vec![&me, "1"])] {
                    if let Ok(out) = std::process::Command::new(tool).args(how).output() {
                        eprintln!("{}", String::from_utf8_lossy(&out.stdout));
                    }
                }
                std::process::exit(3);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

#[test]
fn a_monkey_does_not_break_it() {
    let number = |name: &str| std::env::var(name).ok();
    if let Some(every) = number("BAE_MONKEY_FRESH") {
        let every = every.parse().unwrap();
        bae_anim::fresh::EVERY.store(every, std::sync::atomic::Ordering::Relaxed);
    }
    let steps = number("BAE_MONKEY_STEPS").map_or(180, |s| s.parse().unwrap());
    let seeds = number("BAE_MONKEY_SEEDS").unwrap_or("1..2".into());
    let (from, to) = seeds.split_once("..").expect("from..to");
    #[cfg(target_os = "macos")]
    stop_above(number("BAE_MONKEY_MEMORY").map_or(6.0, |s| s.parse().unwrap()));
    let mut broke = Vec::new();
    for seed in from.parse().unwrap()..to.parse().unwrap() {
        if std::panic::catch_unwind(|| run(seed, steps)).is_err() {
            broke.push(seed);
        }
    }
    assert!(broke.is_empty(), "seeds {broke:?}");
}
