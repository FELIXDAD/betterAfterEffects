//! A stroke of the brush or the eraser while it is painted. The window only says where the pen is:
//! a thread of its own prints the ink, puts the tiles of the screen together and, when the pen is
//! up, the pixels in the store. Then one command puts them on the layer: one step to undo.

use std::collections::HashSet;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use bae_blocks::{Blocks, Record};
use bae_model::tiles::Content;
use bae_model::{BlockName, PrimPath, Stage, Tiles};
use bae_photo::brush::Point;
use bae_photo::commands::{Painter, Prints};
use bae_photo::compose::Plan;
use bae_photo::tiles::SIDE;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde_json::json;

use crate::pictures::{Key, Made, Pictures, picture, stamp};
use crate::screen::Card;

/// Pixels that are in no store yet.
pub type Records = FxHashMap<BlockName, Arc<Record>>;

/// So long the window waits for the ink of what the pen did in this frame: it is in the same
/// picture then, not in the next one.
const WAIT: Duration = Duration::from_millis(4);

/// A layer as it is with the strokes that are not in the project yet.
#[derive(Clone)]
pub struct Painted {
    pub to: PrimPath,
    pub tiles: Arc<Tiles>,
    pub records: Arc<Records>,
}

enum Say {
    /// What is seen, if this thread makes the pictures. Whether the stroke before is not in the
    /// project yet: this one goes on top. And what the undo calls it.
    Begin(Box<Painter>, Blocks, Option<View>, bool, &'static str),
    Go(Vec<Point>),
    /// The document is another one, or seen from elsewhere.
    See(View),
    End,
}

#[derive(Clone)]
struct View {
    photo: PrimPath,
    plan: Arc<Plan>,
    /// [`Key`]'s.
    level: u32,
}

enum Did {
    Ink(Painted, Vec<Made>),
    /// The pen is up and the pixels are in the store.
    Over(Over),
    /// Pixels of somebody else are on their way still.
    NotHere,
}

struct Over {
    to: PrimPath,
    /// What is to be put where, and what that is called.
    new: Vec<([i32; 2], Content)>,
    step: &'static str,
    /// The layer with it.
    after: Tiles,
}

/// Of a canvas.
#[derive(Default)]
pub struct Painting {
    thread: Option<(mpsc::Sender<Say>, mpsc::Receiver<Did>)>,
    /// The pen is down.
    down: bool,
    /// Strokes that are not in the project yet, by what they are on.
    open: Vec<PrimPath>,
    /// Those that a command was asked for in the last frame.
    asked: Vec<PrimPath>,
    /// Something was said that ink comes of.
    waits: bool,
    /// The graphics card shows the strokes that are open: this is where the last one prints.
    prints: Option<Prints>,
    /// The document it is in; its revision, and how far off it is seen.
    photo: Option<PrimPath>,
    seen: (u64, u32),
}

/// What a frame has to do about it.
pub enum Asks {
    /// `photo.put_pixels`, with these parameters.
    Put(serde_json::Value),
    /// It was not painted: pixels are on their way still.
    NotHere,
}

impl Painting {
    pub fn is_down(&self) -> bool {
        self.down
    }

    /// The pen is down. `step`: what the undo calls it. `Err`: why nothing can be painted.
    pub fn begin(
        &mut self,
        ctx: &egui::Context,
        painter: Painter,
        blocks: &Blocks,
        pictures: &Pictures,
        screen: Option<&mut Card>,
        step: &'static str,
    ) -> Result<(), String> {
        let view = view(pictures).ok_or("there is no document")?;
        let goes_on = self.open.contains(painter.to());
        self.open.push(painter.to().clone());
        self.down = true;
        self.photo = Some(view.photo.clone());
        self.prints = screen.map(|screen| screen.begin(&painter));
        let view = self.prints.is_none().then_some(view);
        let blocks = blocks.clone();
        self.say(
            ctx,
            Say::Begin(Box::new(painter), blocks, view, goes_on, step),
        );
        Ok(())
    }

    fn say(&mut self, ctx: &egui::Context, what: Say) {
        let (say, _) = self.thread.get_or_insert_with(|| {
            let ((say, said), (tell, did)) = (mpsc::channel(), mpsc::channel());
            let ctx = ctx.clone();
            let run = move || Worker::default().run(&said, &tell, &ctx);
            let thread = std::thread::Builder::new().name("bae-brush".into());
            if let Err(error) = thread.spawn(run) {
                tracing::error!("no thread for the brush: {error}");
            }
            (say, did)
        });
        let _ = say.send(what);
    }

    fn tell(&self, what: Say) {
        if let Some((say, _)) = &self.thread {
            let _ = say.send(what);
        }
    }

    /// The pen went there, in pixels of the document.
    pub fn go(&mut self, points: Vec<Point>, screen: Option<&mut Card>) {
        if !self.down || points.is_empty() {
            return;
        }
        match (&mut self.prints, screen) {
            (Some(prints), Some(screen)) => {
                screen.print(points.iter().flat_map(|p| prints.go(*p)).collect());
            }
            _ => self.waits = true,
        }
        self.tell(Say::Go(points));
    }

    /// Strokes are open that the graphics card does not know of, or that only it does.
    pub fn is_by_card(&self) -> Option<bool> {
        (!self.open.is_empty()).then_some(self.prints.is_some())
    }

    /// The pen is up.
    pub fn end(&mut self) {
        if std::mem::take(&mut self.down) {
            self.tell(Say::End);
        }
    }

    /// What was asked for in the frame before is done, or it could not be: the project counts.
    pub fn settle(&mut self, pictures: &mut Pictures, mut screen: Option<&mut Card>) {
        for to in std::mem::take(&mut self.asked) {
            if let Some(n) = self.open.iter().position(|p| *p == to) {
                self.open.remove(n);
            }
            if let Some(screen) = &mut screen {
                screen.landed(&to);
            }
            if !self.open.contains(&to) {
                pictures.painted(&to, None);
            }
        }
    }

    /// Takes in what was painted; after [`Painting::go`] it waits a moment for it.
    pub fn take(
        &mut self,
        ui: &egui::Ui,
        blocks: &Blocks,
        pictures: &mut Pictures,
        mut screen: Option<&mut Card>,
    ) -> Vec<Asks> {
        let mut asks = Vec::new();
        let wait = std::mem::take(&mut self.waits);
        let Some((_, did)) = &self.thread else {
            return asks;
        };
        let first = match wait {
            true => did.recv_timeout(WAIT).ok(),
            false => None,
        };
        for did in first.into_iter().chain(did.try_iter()) {
            match did {
                Did::Ink(painted, made) => {
                    let to = painted.to.clone();
                    pictures.painted(&to, Some(painted));
                    pictures.put(ui, blocks, made);
                }
                Did::Over(Over {
                    to,
                    new,
                    step,
                    after,
                }) => {
                    if let Some(screen) = &mut screen {
                        screen.stored(&to, Arc::new(after));
                    }
                    if new.is_empty() {
                        self.asked.push(to);
                        continue;
                    }
                    let tile = |(at, content): &([i32; 2], Content)| match content {
                        Content::Block(name) => json!({"at": at, "block": name.to_string()}),
                        _ => json!({ "at": at }),
                    };
                    let tiles: Vec<_> = new.iter().map(tile).collect();
                    asks.push(Asks::Put(json!({"to": to, "tiles": tiles, "step": step})));
                    self.asked.push(to);
                }
                Did::NotHere => {
                    self.down = false;
                    asks.push(Asks::NotHere);
                    if let Some(screen) = &mut screen {
                        screen.forget();
                    }
                    // (The strokes before it are in the project, or will be.)
                    self.asked.extend(self.open.last().cloned());
                }
            }
        }
        if !self.asked.is_empty() {
            ui.ctx().request_repaint();
        }
        asks
    }

    /// The document changed, or it is seen from elsewhere.
    pub fn look(&mut self, stage: &Stage, pictures: &Pictures) {
        let Some(view) = view(pictures) else { return };
        if self.photo.as_ref() != Some(&view.photo) {
            // (Another document was brought to the front: the stroke is over.)
            return self.end();
        }
        let now = (stage.revision(), view.level);
        if self.down && self.prints.is_none() && now != self.seen {
            self.tell(Say::See(view));
        }
        self.seen = now;
    }
}

fn view(pictures: &Pictures) -> Option<View> {
    let (photo, plan, level) = pictures.seen()?;
    Some(View { photo, plan, level })
}

#[derive(Default)]
struct Worker {
    painter: Option<(Painter, Blocks, &'static str)>,
    view: Option<View>,
    /// The strokes before that may be in no project yet.
    before: Option<(PrimPath, Tiles)>,
}

impl Worker {
    /// Until the canvas is gone.
    fn run(mut self, said: &mpsc::Receiver<Say>, tell: &mpsc::Sender<Did>, ctx: &egui::Context) {
        let mut next = said.recv().ok();
        while let Some(say) = next.take() {
            match say {
                Say::Begin(mut painter, blocks, view, goes_on, step) => {
                    let before = self.before.take();
                    if let Some((to, tiles)) = before
                        && goes_on
                        && to == *painter.to()
                    {
                        painter.go_on(tiles);
                    }
                    (self.painter, self.view) = (Some((*painter, blocks, step)), view);
                }
                Say::Go(mut points) => {
                    // (All that came while the last ones were printed at once.)
                    for more in said.try_iter() {
                        match more {
                            Say::Go(more) => points.extend(more),
                            other => {
                                next = Some(other);
                                break;
                            }
                        }
                    }
                    self.go(&points, tell);
                }
                Say::See(view) => self.view = Some(view),
                Say::End => {
                    if let Some((painter, _, step)) = self.painter.take() {
                        let (to, after) = (painter.to().clone(), painter.tiles());
                        self.before = Some((to.clone(), after.clone()));
                        let new = painter.end();
                        let _ = tell.send(Did::Over(Over {
                            to,
                            new,
                            step,
                            after,
                        }));
                    }
                }
            }
            ctx.request_repaint();
            if next.is_none() {
                next = said.recv().ok();
            }
        }
    }

    fn go(&mut self, points: &[Point], tell: &mpsc::Sender<Did>) {
        let Some((painter, blocks, _)) = &mut self.painter else {
            return;
        };
        let Ok(changed) = painter.go(points) else {
            self.painter = None;
            let _ = tell.send(Did::NotHere);
            return;
        };
        let Some(view) = &self.view else { return };
        let painted = Painted {
            to: painter.to().clone(),
            tiles: Arc::new(painter.tiles()),
            records: Arc::new(painter.records()),
        };
        let blocks = &*blocks;
        let mut plan = (*view.plan).clone();
        plan.put(&painted.to, painted.tiles.clone());
        let keys: HashSet<Key> = changed
            .into_iter()
            .flat_map(|corner| touched(corner, view.level))
            .collect();
        let keys: Vec<Key> = keys.into_iter().collect();
        let made = keys.into_par_iter().filter_map(|key| {
            let (picture, missing) = picture(&plan, blocks, &[&painted.records], key);
            Some(Made {
                photo: view.photo.clone(),
                key,
                stamp: stamp(&plan, key)?,
                turn: 0,
                picture,
                missing,
            })
        });
        let _ = tell.send(Did::Ink(painted.clone(), made.collect()));
    }
}

/// The tiles of the screen that have something of the document's tile that begins at `corner`.
fn touched(corner: [i32; 2], level: u32) -> impl Iterator<Item = Key> {
    let side = i32::from(SIDE);
    let range = |c: i32| (c.div_euclid(side) >> level)..=((c + side - 1).div_euclid(side) >> level);
    let across = range(corner[0]);
    range(corner[1]).flat_map(move |y| across.clone().map(move |x| (level, [x, y])))
}
