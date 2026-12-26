//! A hand that does anything: clicks, drags, keys, menu items and typing at
//! random in the whole window. Nothing it does may bring BAE down, hang a
//! frame, leave an undo that does not lead back, or make a project that does
//! not come back from its file as it was.
//!
//! The same seed does the same things. A failure prints the seed and what was
//! done since the last check. Longer runs, one seed after the other:
//!
//! ```text
//! BAE_MONKEY_SEEDS=100..140 BAE_MONKEY_STEPS=1500 cargo test --release -p bae-shell monkey
//! ```
//!
//! `BAE_MONKEY_GPU=1`: with the GPU preview. `BAE_MONKEY_PROJECT=<file>`: in a
//! copy of that project instead of a small one; of a `.txt` with a path per
//! line each seed takes the next. `BAE_MONKEY_KEEP=<folder>`: what it made is
//! saved there as AE projects, to open in After Effects
//! (`tools/ae/open_all.jsx`), and what is in each is printed.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use super::*;

/// A frame that takes this long hangs (debug builds are many times slower).
const HANGS: Duration = Duration::from_secs(if cfg!(debug_assertions) { 30 } else { 5 });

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

    fn step(&mut self) {
        self.answers();
        SLOW_FRAMES.take();
        let began = Instant::now();
        let what = self.anything();
        let took = began.elapsed();
        let at = self.did.len() - 1;
        let stops = SLOW_FRAMES.take().into_iter();
        self.stops
            .extend(stops.map(|(took, work)| (took, work, at)));
        if took > self.slowest.0 {
            self.slowest = (took, what);
        }
    }

    fn doing(&mut self, what: String) -> String {
        self.did.push(what.clone());
        what
    }

    fn anything(&mut self) -> String {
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
                if let Some(folder) = &kept {
                    monkey.keep(seed, Path::new(folder));
                }
            }
        }
    }));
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
        "seed {seed}: {} things in {:?}, slowest {:?}, pictures from the GPU: {pictures}; refused: {failed:#?}",
        monkey.did.len(),
        began.elapsed(),
        monkey.slowest,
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

#[test]
fn a_monkey_does_not_break_it() {
    let number = |name: &str| std::env::var(name).ok();
    let steps = number("BAE_MONKEY_STEPS").map_or(180, |s| s.parse().unwrap());
    let seeds = number("BAE_MONKEY_SEEDS").unwrap_or("1..2".into());
    let (from, to) = seeds.split_once("..").expect("from..to");
    let mut broke = Vec::new();
    for seed in from.parse().unwrap()..to.parse().unwrap() {
        if std::panic::catch_unwind(|| run(seed, steps)).is_err() {
            broke.push(seed);
        }
    }
    assert!(broke.is_empty(), "seeds {broke:?}");
}
