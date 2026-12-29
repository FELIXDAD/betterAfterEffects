//! How long things take on a sequence of 5000 clips on 20 tracks
//! (`docs/spec/pr/edit-model.md`, 14).
//!
//! ```sh
//! cargo run --release -p bae-edit --example big_timeline
//! ```
//!
//! And the same clips on two tracks.

use std::time::Instant;

use bae_edit::{Draft, Edge, Move, Plan, Timeline, Trim, Way};
use bae_model::{
    AuthorId, FrameRate, ModelError, Op, PrimPath, PrimType, Project, Specifier, Stage, Sublayer,
    SublayerId, Time, Transaction, Value,
};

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
        tx.apply(Op::SetValue {
            path: path(at),
            attr,
            value,
        })
        .expect("set");
    }
}

/// The best and the middle one of some tries, in milliseconds.
fn time<T>(what: &str, tries: usize, mut f: impl FnMut() -> T) -> T {
    let mut all = Vec::new();
    let mut out = None;
    for _ in 0..tries {
        let start = Instant::now();
        out = Some(f());
        all.push(start.elapsed().as_secs_f64() * 1e3);
    }
    all.sort_by(f64::total_cmp);
    println!(
        "{what:<44} {:>9.3} ms  (best {:.3})",
        all[tries / 2],
        all[0]
    );
    out.expect("tried")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    measure(20, 250)?;
    measure(2, 2500)
}

fn measure(tracks: usize, clips: usize) -> Result<(), Box<dyn std::error::Error>> {
    let author = AuthorId::new("user:test")?;
    let second = Time::ONE_SECOND;
    let mut project = Project::new();
    project.stage.transact(&author, "build", |tx| {
        create(
            tx,
            "/film",
            PrimType::ASSET,
            &[("duration", Value::Time(Time(600 * second.0)))],
        );
        create(
            tx,
            "/cut",
            PrimType::SEQUENCE,
            &[("frame_rate", Value::FrameRate(FrameRate::FPS_25))],
        );
        for t in 0..tracks {
            let kind = if t < tracks / 2 { "video" } else { "audio" };
            let track = format!("/cut/t{t}");
            create(
                tx,
                &track,
                PrimType::TRACK,
                &[("track_kind", Value::Enum(kind.into()))],
            );
            for c in 0..clips {
                let at = Time((c as i64 * 2) * second.0);
                let link = format!("{}_{c}", t % (tracks / 2));
                let attrs = [
                    ("source", Value::PrimRef(path("/film"))),
                    ("anchor", Value::Time(at)),
                    ("anchor_source", Value::Time(second)),
                    ("tail", Value::Time(Time(2 * second.0))),
                    ("link", Value::String(link)),
                ];
                create(tx, &format!("{track}/c{t}_{c}"), PrimType::CLIP, &attrs);
            }
        }
        Ok::<(), ModelError>(())
    })?;
    let folder = std::env::temp_dir().join(format!("bae-big-{tracks}-{}", std::process::id()));
    let file = folder.join("big.bae");
    std::fs::create_dir_all(&folder)?;
    project.save_as(&file)?;
    println!("{} clips on {tracks} tracks", tracks * clips);

    let opened = time("open, until it can be asked", 5, || {
        let project = Project::open(&file).expect("opened");
        let timeline = Timeline::read(&project.stage, &path("/cut")).expect("a sequence");
        (project, timeline)
    });
    let (project, mut timeline) = opened;
    let mut stage = project.stage;
    time("read the sequence", 9, || {
        Timeline::read(&stage, &path("/cut"))
    });
    let mut n = 0_i64;
    let many = 1000;
    time("frame_at, 1000 times", 9, || {
        for _ in 0..many {
            n = (n * 37 + 11) % (clips as i64 * 50);
            let frame = timeline.frame_at(Time(n * second.0 / 25));
            assert_eq!(frame.video.len(), tracks / 2);
        }
    });

    // The first clip of every track: a track that is not trimmed would have no
    // room for what follows to move up.
    let first: Vec<_> = (0..tracks)
        .map(|t| (path(&format!("/cut/t{t}/c{t}_0")), Edge::Out))
        .collect();
    let ripple = |stage: &Stage, timeline: &Timeline, by: i64| -> Plan {
        let mut draft = Draft::new(stage, timeline);
        let by = Time(by * second.0 / 25);
        draft
            .trim(&first, true, by, Trim::Ripple, true)
            .expect("trimmed");
        draft.plan()
    };
    let plan = time("ripple all of it: what would be", 9, || {
        ripple(&stage, &timeline, -5)
    });
    assert!(plan.steps.len() >= tracks * (clips - 1));
    time("ripple all of it: shown while dragging", 9, || {
        plan.on(&timeline)
    });
    let mut by = 5;
    time("ripple all of it: written", 9, || {
        by = -by;
        let plan = ripple(&stage, &timeline, by);
        stage
            .transact(&author, "Ripple", |tx| plan.write(tx))
            .expect("written");
        assert!(timeline.refresh(&stage));
    });
    time("undo", 5, || {
        stage.undo(&author).expect("undone");
        assert!(timeline.refresh(&stage));
    });
    time("redo", 3, || {
        stage.redo(&author).expect("redone");
        assert!(timeline.refresh(&stage));
    });

    // Somebody else's, as it arrives.
    let root = SublayerId::root();
    let bytes = stage.sublayer(&root).expect("there").export_snapshot()?;
    let other = || Stage::from_sublayers(vec![Sublayer::from_snapshot(root.clone(), &bytes)?]);
    let version = stage.sublayer(&root).expect("there").version();
    let plan = ripple(&stage, &timeline, -10);
    stage.transact(&author, "Ripple", |tx| plan.write(tx))?;
    let updates = stage
        .sublayer(&root)
        .expect("there")
        .export_updates(&version)?;
    println!(
        "one ripple of all is {} kB for the others",
        updates.len() / 1000
    );
    for _ in 0..3 {
        let mut other = other()?;
        let mut timeline = Timeline::read(&other, &path("/cut")).expect("a sequence");
        time("somebody else's ripple comes in", 1, || {
            other.import_updates(&root, &updates).expect("merged");
            assert!(timeline.refresh(&other));
        });
    }
    // Everything chosen and dragged.
    let all: Vec<_> = timeline.clips().map(|(_, c)| c.path.clone()).collect();
    let drag = |stage: &Stage, timeline: &Timeline, by: i64| {
        let mut draft = Draft::new(stage, timeline);
        let by = Time(by * second.0 / 25);
        let moved = draft.move_clips(&Move {
            clips: &all,
            linked: true,
            by,
            up: 0,
            of: None,
            way: Way::Overwrite,
            copies: false,
            extract: false,
        });
        moved.expect("moved");
        draft.plan()
    };
    time("move all of it: what would be, shown", 5, || {
        drag(&stage, &timeline, 7).on(&timeline)
    });
    // One clip of all of them.
    time("trim one clip: written", 9, || {
        let mut draft = Draft::new(&stage, &timeline);
        by = -by;
        let ends = [(path("/cut/t1/c1_100"), Edge::Out)];
        let _ = draft.trim(&ends, false, Time(by * second.0 / 25), Trim::Roll, true);
        let plan = draft.plan();
        stage
            .transact(&author, "Trim", |tx| plan.write(tx))
            .expect("written");
        assert!(timeline.refresh(&stage));
    });
    std::fs::remove_dir_all(&folder)?;
    Ok(())
}
