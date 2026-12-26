//! The Timeline while a preview runs, against After Effects 26.2.1.

use bae_ui::theme::color;

use super::*;
use crate::common;
use crate::timeline::PREVIEW_LINE;

/// The indicator and the time stay where they were, and a red line without a handle goes along
/// with the pictures, over the layers or the Graph Editor; stopping takes the line away and
/// the indicator to the picture shown last.
#[test]
fn a_preview_has_a_line_of_its_own() {
    for graph in [false, true] {
        let mut h = H::new();
        h.keys(ROT, &[(0.5, float(10.0)), (3.0, float(90.0))]);
        let info = query::comp_info(&h.stage, &h.comp).unwrap();
        let session = h.session();
        session.lock().set_time(&info, Time::from_seconds(1.0));
        let mut tl = h.bars();
        session.lock().graph_editor = graph;
        h.painted_text = Some(Vec::new());
        let lines = |h: &mut H, tl: &mut TimelinePanel| {
            h.frame(tl, Vec::new(), Modifiers::NONE);
            let of = |color| {
                let lines = h.painted_lines.iter().filter(move |(_, c)| *c == color);
                lines.map(|(line, _)| *line).collect::<Vec<_>>()
            };
            (of(color::PLAYHEAD), of(PREVIEW_LINE))
        };
        let says = |h: &H, time: Time| {
            let time = common::timecode(&info, time);
            h.painted_text.iter().flatten().any(|(t, _)| *t == time)
        };
        let (at, preview) = lines(&mut h, &mut tl);
        assert!(!at.is_empty() && preview.is_empty());
        session.lock().play(&info);
        // As the clock does.
        let shown = info.frame_rate.snap(Time::from_seconds(2.0));
        session.lock().show_at(&info, shown);
        let (while_playing, preview) = lines(&mut h, &mut tl);
        assert_eq!(while_playing, at, "graph: {graph}");
        let [line] = preview[..] else {
            panic!("{preview:?}")
        };
        let second = x_of(&tl, 1.0) - x_of(&tl, 0.0);
        assert!((line.left() - at[0].left() - second).abs() < 1.0);
        assert!(line.top() >= tl.last_work_area.unwrap().bottom());
        assert!(says(&h, Time::from_seconds(1.0)) && !says(&h, shown));
        session.lock().stop_preview(&info);
        let (at, preview) = lines(&mut h, &mut tl);
        assert_eq!(at[0].left(), line.left());
        assert!(preview.is_empty() && says(&h, shown));
    }
}
