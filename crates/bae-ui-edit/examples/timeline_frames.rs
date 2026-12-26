//! How long the timeline panel takes for a frame with 5000 clips on 20 tracks: nothing moves,
//! half of them are dragged, a rectangle is drawn over all (`docs/spec/pr/edit-model.md`, 14).
//! Everything the panel does itself and what egui makes triangles of; not the GPU.
//!
//! ```sh
//! cargo run --release -p bae-ui-edit --example timeline_frames
//! ```

use std::time::Instant;

use bae_app::{AppBuilder, Resources};
use bae_edit::query::TrackKind;
use bae_model::{
    AuthorId, FrameRate, ModelError, Op, PrimPath, PrimType, Specifier, Stage, Time, Transaction,
    Value,
};
use bae_ui::panel::{PanelRequests, PanelSpawn};
use bae_ui::{Panel, PanelContext, PanelId, PanelKind};
use bae_ui_edit::SharedEdit;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};

const TRACKS: usize = 20;
const CLIPS: usize = 250;
/// Left of it are the names of the tracks, above it the ruler.
const HEADS: f32 = 176.0;
const TOP: f32 = 52.0;

fn path(s: &str) -> PrimPath {
    PrimPath::new(s).expect("a path")
}

fn create(tx: &mut Transaction<'_>, at: &str, t: PrimType, attrs: &[(&str, Value)]) {
    let create = Op::CreatePrim {
        path: path(at),
        specifier: Specifier::Def,
        prim_type: Some(t),
        index: None,
    };
    tx.apply(create).expect("created");
    for (attr, value) in attrs {
        let (attr, value) = ((*attr).to_owned(), Some(value.clone()));
        let path = path(at);
        tx.apply(Op::SetValue { path, attr, value }).expect("set");
    }
}

/// Clips of two seconds, each picture linked with its sound.
fn project() -> Result<Stage, Box<dyn std::error::Error>> {
    let second = Time::ONE_SECOND;
    let mut stage = Stage::new();
    stage.transact(&AuthorId::new("user:test")?, "build", |tx| {
        let long = Value::Time(Time(600 * second.0));
        create(tx, "/film", PrimType::ASSET, &[("duration", long)]);
        let rate = Value::FrameRate(FrameRate::FPS_25);
        create(tx, "/cut", PrimType::SEQUENCE, &[("frame_rate", rate)]);
        for t in 0..TRACKS {
            let kind = if t < TRACKS / 2 { "video" } else { "audio" };
            let track = format!("/cut/t{t}");
            let kind = Value::Enum(kind.into());
            create(tx, &track, PrimType::TRACK, &[("track_kind", kind)]);
            for c in 0..CLIPS {
                let link = format!("{}_{c}", t % (TRACKS / 2));
                let attrs = [
                    ("source", Value::PrimRef(path("/film"))),
                    ("anchor", Value::Time(Time((c as i64 * 2) * second.0))),
                    ("anchor_source", Value::Time(second)),
                    ("tail", Value::Time(Time(2 * second.0))),
                    ("link", Value::String(link)),
                ];
                create(tx, &format!("{track}/c{t}_{c}"), PrimType::CLIP, &attrs);
            }
        }
        Ok::<(), ModelError>(())
    })?;
    Ok(stage)
}

struct Window {
    ctx: egui::Context,
    stage: Stage,
    author: AuthorId,
    resources: Resources,
    panel: Box<dyn Panel>,
    id: PanelId,
    size: Rect,
}

impl Window {
    /// A frame, and how many milliseconds it took.
    fn frame(&mut self, events: Vec<Event>) -> f64 {
        let input = egui::RawInput {
            screen_rect: Some(self.size),
            events,
            ..Default::default()
        };
        let mut requests = PanelRequests::default();
        let ctx = self.ctx.clone();
        let start = Instant::now();
        let output = ctx.run_ui(input, |ui| {
            let mut cx = PanelContext::new(
                &self.id,
                "Timeline",
                &self.stage,
                &self.author,
                &self.resources,
                &mut requests,
            );
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.panel.ui(ui, &mut cx));
        });
        let shapes = ctx.tessellate(output.shapes, output.pixels_per_point);
        assert!(!shapes.is_empty());
        start.elapsed().as_secs_f64() * 1e3
    }

    fn button(at: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// From one place to the other in 60 frames.
    fn drag(&mut self, what: &str, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)]);
        let press = self.frame(vec![Self::button(from, true)]);
        let mut all = Vec::new();
        for i in 1..=60 {
            let at = from + (to - from) * (i as f32 / 60.0);
            all.push(self.frame(vec![Event::PointerMoved(at)]));
        }
        say(what, all);
        println!("{:<44} {press:>9.2} ms", format!("{what}: the press"));
        self.frame(vec![Self::button(to, false)]);
        self.frame(Vec::new());
    }
}

fn say(what: &str, mut all: Vec<f64>) {
    all.sort_by(f64::total_cmp);
    let worst = all[all.len() - 1];
    println!(
        "{what:<44} {:>9.2} ms  (worst {worst:.2})",
        all[all.len() / 2]
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = AppBuilder::new();
    builder
        .add_module(bae_ui::UiModule)
        .add_module(bae_ui_edit::EditUiModule);
    let mut app = builder.build();
    let id = PanelId::from("edit_timeline");
    let kinds = app.registry::<PanelKind>().snapshot();
    let kind = kinds.entry("edit_timeline").ok_or("no timeline")?.item();
    let session = app.resource::<SharedEdit>().ok_or("no session")?.clone();
    let resources = Resources::default();
    let spawn = PanelSpawn {
        id: &id,
        state: None,
        resources: &resources,
    };
    let size = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
    let mut w = Window {
        ctx: bae_ui::testing::ctx_with_fonts(),
        stage: project()?,
        author: AuthorId::new("user:test")?,
        panel: kind.create(&spawn),
        resources,
        id,
        size,
    };
    println!(
        "{} clips on {TRACKS} tracks, a panel of 1600 x 900",
        TRACKS * CLIPS
    );
    for _ in 0..5 {
        w.frame(Vec::new());
    }
    let still = (0..60).map(|_| w.frame(Vec::new())).collect();
    say("nothing moves, all of it to be seen", still);

    // Every second one of the pictures, with its sound; taken by the first of them.
    {
        let mut session = session.lock();
        let t = session.timeline().ok_or("no sequence")?.clone();
        let video = |(track, _): &(usize, _)| t.tracks[*track].info.kind == TrackKind::Video;
        let half = t.clips().filter(video).enumerate();
        let half = half.filter(|(i, _)| i % 2 == 0);
        let half: Vec<_> = half
            .flat_map(|(_, (_, c))| t.linked(&c.path))
            .map(|(_, c)| c.path.clone())
            .collect();
        println!("{} are selected", half.len());
        session.selected = half.into_iter().collect();
    }
    // (V1 is the lowest of the pictures, its first clip at the left edge.)
    let low = TOP + 9.0 * 40.0 + 20.0;
    let first = pos2(HEADS + 2.0, low);
    w.drag("half of them dragged", first, first + vec2(300.0, 0.0));
    let (from, to) = (pos2(1598.0, 60.0), pos2(HEADS + 1.0, 890.0));
    session.lock().selected.clear();
    w.drag("a rectangle over all", from, to);
    println!("{} are selected", session.lock().selected.len());
    Ok(())
}
