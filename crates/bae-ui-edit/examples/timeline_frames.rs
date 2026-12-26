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

/// Clips of two seconds, each picture linked with its sound, all of `file`.
fn project(file: &std::path::Path) -> Result<Stage, Box<dyn std::error::Error>> {
    let second = Time::ONE_SECOND;
    let mut stage = Stage::new();
    stage.transact(&AuthorId::new("user:test")?, "build", |tx| {
        let long = Value::Time(Time(600 * second.0));
        let film = [
            ("duration", long),
            ("has_audio", Value::Bool(true)),
            (
                "file:original",
                Value::String(file.to_string_lossy().into()),
            ),
        ];
        create(tx, "/film", PrimType::ASSET, &film);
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

/// Four seconds that get louder and quieter.
fn sound(file: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let rate = 48_000;
    let mut wav = bae_media::wav::WavWriter::create(file, rate)?;
    let at = |i: u32| {
        let t = i as f32 / rate as f32;
        let v = (t * 880.0).sin() * (t * 7.0).sin().abs();
        [v, v * 0.7]
    };
    wav.write(&(0..rate * 4).map(at).collect::<Vec<_>>())?;
    wav.finish()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::temp_dir().join(format!("bae-frames-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let file = folder.join("sound.wav");
    sound(&file)?;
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
        stage: project(&file)?,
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

    // Larger, so that the waveforms show: as many of them as there can be, and wider ones.
    session.lock().selected.clear();
    for wide in [8.5, 40.0] {
        if let Some(view) = session.lock().view() {
            view.scale = wide / 2.0;
        }
        for _ in 0..100 {
            w.frame(Vec::new());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let still = (0..60).map(|_| w.frame(Vec::new())).collect();
        let clips = ((1600.0 - f64::from(HEADS)) / wide) as usize * TRACKS;
        say(&format!("{clips} clips of {wide} points, waveforms"), still);
    }
    std::fs::remove_dir_all(folder)?;
    Ok(())
}
