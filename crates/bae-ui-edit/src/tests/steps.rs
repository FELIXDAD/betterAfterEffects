//! What keys do in small steps.

use super::*;

/// The level of the first sound, in dB.
fn level(b: &Bench) -> Option<f64> {
    let t = b.timeline();
    let track = t.tracks.iter().find(|t| t.info.kind == TrackKind::Audio)?;
    let view = b.stage.prim(&track.clips()[0].path)?;
    view.value("audio:level")?.as_f64()
}

#[test]
fn a_clip_gets_louder() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    b.plain();
    let louder = |b: &mut Bench, by: i64| b.action("edit.volume", json!({ "by": by }));
    // Nothing is selected: it says so.
    louder(&mut b, 1);
    assert_eq!((level(&b), b.said.len()), (None, 1));
    b.click(at("V1", 1.0));
    louder(&mut b, 1);
    assert_eq!(level(&b), Some(1.0));
    louder(&mut b, -6);
    assert_eq!(level(&b), Some(-5.0));
    for _ in 0..4 {
        louder(&mut b, 6);
    }
    assert_eq!(level(&b), Some(15.0), "no louder than it can be");
    assert!(b.stage.undo(&b.author).is_some());
    assert_eq!(level(&b), Some(13.0));
}

#[test]
fn by_frames_in_its_place_and_between_its_neighbours() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.film(2.0, 4.0);
    b.film(4.0, 6.0);
    b.plain();
    b.click(at("V1", 3.0));
    // To the right: what was earlier is seen, in the same place.
    b.action("edit.slip", json!({"frames": 5}));
    assert_eq!(b.picture()[0], "V1 0-2@4 2-4@3.8 4-6@4");
    assert_eq!(b.picture()[1], "A1 0-2@4 2-4@3.8 4-6@4");
    b.action("edit.slip", json!({"frames": -5}));
    assert_eq!(b.picture()[0], "V1 0-2@4 2-4@4 4-6@4");
    // Between them it goes to the right, and they give way.
    b.action("edit.slide", json!({"frames": 1}));
    assert_eq!(b.picture()[0], "V1 0-2.04@4 2.04-4.04@4 4.04-6@4.04");
}

#[test]
fn pages_and_what_is_around_the_playhead() {
    let mut b = Bench::new();
    b.film(0.0, 20.0);
    b.film(20.0, 40.0);
    b.plain();
    let from = |b: &Bench| b.session.lock().view().unwrap().from;
    let page = {
        let mut session = b.session.lock();
        let view = session.view().unwrap();
        Time::from_seconds(f64::from(view.wide) / view.scale)
    };
    b.action("edit.page", json!({"by": 1}));
    assert_eq!(from(&b), page);
    b.action("edit.page", json!({"by": -1}));
    b.action("edit.page", json!({"by": -1}));
    assert_eq!(from(&b), Time::ZERO);

    b.session.lock().go_to(s(10.0));
    b.action("edit.play_around", json!({"what": "playhead"}));
    let now = |b: &Bench| {
        let session = b.session.lock();
        (session.plays(), session.playhead())
    };
    assert_eq!(now(&b), (Some(1.0), s(7.0)));
    b.session.lock().stop();
    b.session.lock().go_to(s(10.0));
    b.action("edit.play_around", json!({"what": "to_out"}));
    assert_eq!(now(&b), (Some(1.0), s(10.0)));
    b.session.lock().stop();
    // At its very end there is nothing left.
    b.session.lock().go_to(s(40.0));
    b.action("edit.play_around", json!({"what": "to_out"}));
    assert_eq!(now(&b), (None, s(40.0)));
}

#[test]
fn a_nested_sequence_is_shown() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    b.film(4.0, 8.0);
    b.plain();
    b.click(at("V1", 5.0));
    b.action("edit.nest", Value::Null);
    b.session.lock().sync(&b.stage);
    let outer = b.session.lock().active.clone().unwrap();
    b.session.lock().go_to(s(5.0));
    b.action("edit.show_nested", Value::Null);
    let inner = b.session.lock().active.clone().unwrap();
    assert_ne!(inner, outer);
    b.session.lock().sync(&b.stage);
    assert_eq!(b.session.lock().playhead(), s(1.0));
    // In there is none.
    b.said.clear();
    b.action("edit.show_nested", Value::Null);
    assert_eq!(b.said, [bae_ui::action::ids::NOTICE]);
}
