//! What shows and what sounds at a time.

mod common;

use bae_edit::{Place, Timeline};
use bae_model::{FrameRate, Op, PrimType, Stage, TimeRange, Value};
use common::{SEQUENCE, create, edit, p, place, project, read, s, sequence, set, transition};

/// The names of the clips at a time, video from below / audio.
fn at(t: &Timeline, time: f64) -> String {
    let frame = t.frame_at(s(time));
    let names = |items: &[bae_edit::Item<'_>]| {
        let names = items.iter().map(|i| i.clip.path.name().to_owned());
        names.collect::<Vec<_>>().join(" ")
    };
    format!("{} / {}", names(&frame.video), names(&frame.audio))
}

#[test]
fn tracks_lie_over_each_other() {
    let mut stage = sequence();
    edit(&mut stage, |tx| {
        place(tx, "v1/a", 0.0, 4.0);
        place(tx, "v1/b", 5.0, 8.0);
        place(tx, "v2/title", 3.0, 6.0);
        place(tx, "a1/voice", 0.0, 4.0);
        place(tx, "a2/music", 0.0, 8.0);
    });
    let mut t = read(&stage);
    assert_eq!(at(&t, 0.0), "a / voice music");
    assert_eq!(at(&t, 3.0), "a title / voice music");
    // The first moment something is gone is not its any more.
    assert_eq!(at(&t, 4.0), "title / music");
    assert_eq!(at(&t, 5.5), "b title / music");
    assert_eq!(at(&t, 8.0), " / ");
    assert_eq!(at(&t, -1.0), " / ");
    assert_eq!(t.duration(), s(8.0));
    let range = TimeRange::new(s(3.5), s(7.0));
    let all = t
        .changes_in(range)
        .iter()
        .map(|t| t.as_seconds())
        .collect::<Vec<_>>();
    assert_eq!(all, [3.5, 4.0, 5.0, 6.0, 7.0]);

    edit(&mut stage, |tx| {
        set(tx, &format!("{SEQUENCE}/a1"), "solo", Value::Bool(true));
        set(tx, &format!("{SEQUENCE}/v1"), "enabled", Value::Bool(false));
    });
    assert!(t.refresh(&stage));
    assert_eq!(at(&t, 3.0), "title / voice");
    assert_eq!(at(&t, 5.5), "title / ");
    edit(&mut stage, |tx| {
        set(tx, &format!("{SEQUENCE}/a1"), "muted", Value::Bool(true))
    });
    assert!(t.refresh(&stage));
    assert_eq!(at(&t, 3.0), "title / ");
    assert_eq!(t, read(&stage));
}

/// Two people put clips on one place: the later one of the track's children
/// covers the other, which is there again behind it.
#[test]
fn where_clips_overlap() {
    let mut stage = sequence();
    edit(&mut stage, |tx| {
        place(tx, "v1/under", 0.0, 10.0);
        place(tx, "v1/over", 2.0, 4.0);
        place(tx, "v1/last", 3.0, 6.0);
    });
    let t = read(&stage);
    let shows = |t: &Timeline| [1.0, 2.0, 3.0, 5.0, 6.0, 9.9].map(|n| at(t, n));
    let wanted = [
        "under / ", "over / ", "last / ", "last / ", "under / ", "under / ",
    ];
    assert_eq!(shows(&t), wanted);
    // One that is turned off covers too: nothing comes up from under it.
    edit(&mut stage, |tx| {
        set(
            tx,
            &format!("{SEQUENCE}/v1/over"),
            "enabled",
            Value::Bool(false),
        )
    });
    let t = read(&stage);
    assert_eq!([2.0, 3.0].map(|n| at(&t, n)), [" / ", "last / "]);
}

#[test]
fn transitions() {
    let mut stage = sequence();
    edit(&mut stage, |tx| {
        place(tx, "v1/a", 0.0, 4.0);
        place(tx, "v1/b", 4.0, 8.0);
        place(tx, "v1/c", 8.0, 10.0);
        transition(tx, "v1/a/transition_in", 0.5, 1.0, false);
        transition(tx, "v1/b/transition_in", 0.4, 0.6, false);
        transition(tx, "v1/b/transition_out", 1.0, 1.0, true);
        transition(tx, "v1/c/transition_out", 0.5, 0.0, true);
    });
    let mix = |t: &Timeline, time: f64| {
        let frame = t.frame_at(s(time));
        let item = frame.video[0];
        let mix = item.mix?;
        let other = mix
            .other
            .map(|(c, own)| (c.path.name().to_owned(), own.as_seconds()));
        let progress = (mix.progress * 1e6).round() / 1e6;
        Some((item.clip.path.name().to_owned(), mix.comes, progress, other))
    };
    let t = read(&stage);
    // Nothing before it: from the clip's own beginning.
    assert_eq!(mix(&t, 0.0), Some(("a".into(), true, 0.0, None)));
    assert_eq!(mix(&t, 0.5), Some(("a".into(), true, 0.5, None)));
    assert_eq!(mix(&t, 1.0), None);
    // Both sides of the cut: each shows more of its source than its clip has.
    let a = |own: f64| Some(("a".to_owned(), own));
    assert_eq!(mix(&t, 3.6), Some(("b".into(), true, 0.0, a(4.6))));
    assert_eq!(mix(&t, 4.1), Some(("b".into(), true, 0.5, a(5.1))));
    assert_eq!(t.frame_at(s(3.6)).video[0].clip_time, s(0.6));
    assert_eq!(mix(&t, 4.6), None);
    // Its own only, though another clip follows.
    assert_eq!(mix(&t, 7.5), Some(("b".into(), false, 0.5, None)));
    assert_eq!(mix(&t, 8.0), None);
    assert_eq!(mix(&t, 9.75), Some(("c".into(), false, 0.5, None)));

    // The clip before is moved away: it comes by itself.
    let mut t = t;
    edit(&mut stage, |tx| {
        set(
            tx,
            &format!("{SEQUENCE}/v1/a"),
            "anchor",
            Value::Time(s(20.0)),
        )
    });
    assert!(t.refresh(&stage));
    assert_eq!(at(&t, 3.8), " / ");
    assert_eq!(mix(&t, 4.3), Some(("b".into(), true, 0.5, None)));
    // Turned off, it does not take part.
    edit(&mut stage, |tx| {
        set(
            tx,
            &format!("{SEQUENCE}/v1/a"),
            "anchor",
            Value::Time(s(0.0)),
        );
        set(
            tx,
            &format!("{SEQUENCE}/v1/b"),
            "enabled",
            Value::Bool(false),
        );
    });
    assert!(t.refresh(&stage));
    assert_eq!((at(&t, 3.8), mix(&t, 3.8)), ("a / ".into(), None));
    assert_eq!(t, read(&stage));
}

/// Looking only at what changed comes to the same as reading all of it.
#[test]
fn refreshed_as_if_read_again() {
    let mut stage = sequence();
    let mut random = 7_u64;
    let mut next = |below: u64| {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (random >> 33) % below
    };
    let tracks = ["v1", "v2", "a1", "a2"];
    let mut clips: Vec<String> = Vec::new();
    let mut t = read(&stage);
    for step in 0..400 {
        let track = tracks[next(4) as usize];
        let from = next(200) as f64 / 5.0;
        let what = next(8);
        edit(&mut stage, |tx| match (what, clips.is_empty()) {
            (0..3, _) | (_, true) => {
                let name = format!("{track}/c{step}");
                place(tx, &name, from, from + 1.0 + next(20) as f64 / 5.0);
                if next(3) == 0 {
                    transition(tx, &format!("{name}/transition_in"), 0.4, 0.6, next(2) == 0);
                }
                clips.push(name);
            }
            (3, _) => {
                let clip = clips.swap_remove(next(clips.len() as u64) as usize);
                let path = p(&format!("{SEQUENCE}/{clip}"));
                tx.apply(Op::DeletePrim { path }).unwrap();
            }
            (4, _) => {
                // To another track, and to another place among its clips.
                let i = next(clips.len() as u64) as usize;
                let to = format!("{track}/m{step}");
                let op = Op::MovePrim {
                    from: p(&format!("{SEQUENCE}/{}", clips[i])),
                    to: p(&format!("{SEQUENCE}/{to}")),
                    index: Some(0),
                };
                tx.apply(op).unwrap();
                clips[i] = to;
            }
            (5, _) => set(
                tx,
                &format!("{SEQUENCE}/{track}"),
                "locked",
                Value::Bool(next(2) == 0),
            ),
            _ => {
                for _ in 0..=next(6) {
                    let clip = format!("{SEQUENCE}/{}", clips[next(clips.len() as u64) as usize]);
                    let attr = ["anchor", "head", "tail"][next(3) as usize];
                    set(tx, &clip, attr, Value::Time(s(next(100) as f64 / 25.0)));
                }
            }
        });
        // (Not after every step: several may have come together.)
        if next(3) == 0 {
            assert!(t.refresh(&stage));
            assert_eq!(t, read(&stage), "step {step}");
        }
    }
    let path = p(SEQUENCE);
    edit(&mut stage, |tx| tx.apply(Op::DeletePrim { path }).unwrap());
    assert!(!t.refresh(&stage));
}

#[test]
fn as_it_is_stored() {
    let mut stage = sequence();
    edit(&mut stage, |tx| {
        let clip = format!("{SEQUENCE}/v1/a");
        create(tx, &clip, PrimType::CLIP, &[]);
        set(tx, &clip, "anchor", Value::Time(s(2.0)));
        set(tx, &clip, "head", Value::Time(s(-1.0)));
        set(tx, &clip, "speed", Value::Float(50.0));
        set(tx, &clip, "link", Value::String("7".into()));
        place(tx, "a1/a", 1.0, 3.0);
        set(
            tx,
            &format!("{SEQUENCE}/a1/a"),
            "link",
            Value::String("7".into()),
        );
    });
    let t = read(&stage);
    let (track, clip) = t.clip(&p(&format!("{SEQUENCE}/v1/a"))).unwrap();
    // (A new clip is a second long.)
    let place = Place {
        head: s(-1.0),
        speed: 50.0,
        ..Place::new(s(2.0), s(0.0), s(1.0))
    };
    assert_eq!((track, clip.place), (0, place));
    assert_eq!((clip.place.start(), clip.place.end()), (s(1.0), s(3.0)));
    // It may show what is before the source's beginning.
    assert_eq!(t.frame_at(s(1.0)).video[0].clip_time, s(-0.5));
    assert_eq!(t.linked(&clip.path).len(), 2);
    assert!(clip.enabled);
}

/// What is no sequence is one of a single clip, itself: for looking at it before it is used.
#[test]
fn an_item_by_itself() {
    let mut stage = project();
    let film = |stage: &Stage| Timeline::read(stage, &p("/film")).unwrap();
    let t = film(&stage);
    let kinds: Vec<_> = t.tracks.iter().map(|t| t.info.kind.as_str()).collect();
    assert_eq!(kinds, ["video", "audio"]);
    assert_eq!(
        (t.duration(), t.sequence.frame_rate),
        (s(10.0), FrameRate::FPS_25)
    );
    let now = t.frame_at(s(4.0));
    assert_eq!(
        (now.video[0].clip_time, now.audio[0].clip_time),
        (s(4.0), s(4.0))
    );
    // It follows what the item becomes, and is gone with it.
    let mut t = t;
    edit(&mut stage, |tx| {
        set(tx, "/film", "duration", Value::Time(s(3.0)))
    });
    assert!(t.refresh(&stage) && t.duration() == s(3.0));
    let still = Timeline::read(&stage, &p("/still")).unwrap();
    assert_eq!((still.tracks.len(), still.duration()), (1, s(5.0)));
    assert!(Timeline::read(&stage, &p("/comp/layers")).is_none());
}
