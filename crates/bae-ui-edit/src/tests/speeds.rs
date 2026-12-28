//! The line on a clip that says how fast it goes.

use super::*;
use crate::session::Tool;

/// `on` of a track 64 high: V1 is from 150 to 214.
fn on(seconds: f32, y: f32) -> Pos2 {
    pos2(ZERO + seconds * SECOND, y)
}

#[test]
fn it_is_dragged_split_and_pulled_apart() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    b.plain();
    let path = b.track(TrackKind::Video, 1);
    b.session.lock().view().unwrap().high.insert(path, 64.0);
    b.frame(Vec::new());
    b.click(on(1.0, 200.0));
    assert_eq!(b.selected(), 2);
    b.action("edit.clip_line", json!({"of": "speed"}));
    b.frame(Vec::new());
    let clip = |b: &Bench| b.timeline().tracks[0].clips()[0].clone();
    assert!(b.session.lock().speeds.shown.contains(&clip(&b).path));
    // A hundred percent is in the middle of 177 to 206; two thirds up are two hundred.
    let usual = 191.5;
    b.drag(on(1.0, usual), on(1.0, usual - 4.8));
    let is = clip(&b);
    assert!((170.0..240.0).contains(&is.place.speed), "{:?}", is.place);
    assert!(!is.remapped);
    // (The sound stays as it is, and what the picture shows too.)
    assert_eq!(b.picture()[1], "A1 0-4@4");
    assert!(b.stage.undo(&b.author).is_some());
    b.frame(Vec::new());
    // The pen makes a point; what is behind it goes for itself then.
    b.session.lock().tool = Tool::Pen;
    b.click(on(2.0, usual));
    assert!(clip(&b).remapped);
    assert_eq!(b.picture()[0], "V1 0-4@4");
    assert!(b.session.lock().speeds.point.is_some());
    b.session.lock().tool = Tool::Selection;
    b.drag(on(3.0, usual), on(3.0, usual - 4.8));
    let faster = clip(&b).place.end();
    assert!(s(2.5) < faster && faster < s(3.4), "{faster:?}");
    // Its right half is taken along: it gets faster by and by.
    b.drag(on(2.0, 169.0) + egui::vec2(2.5, 0.0), on(2.4, 169.0));
    let course = clip(&b).course.unwrap();
    let point = course.ramp().unwrap().points[0];
    assert_eq!(point.from, s(6.0));
    assert!(point.to > s(6.5), "{point:?}");
    // Without it everything goes as what was before it.
    b.action("edit.clear", Value::Null);
    let is = clip(&b);
    assert!(!is.remapped && is.place.speed == 100.0, "{is:?}");
    // (Its end was on a frame each time.)
    let end = is.place.end().as_seconds();
    assert!((end - 4.0).abs() < 0.1, "{end}");
}
