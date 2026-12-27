//! Captions: on the timeline, in the Text panel, and with the keys.

use bae_model::Time;
use egui::Key;

use super::*;
use crate::captions::{self, CAPTION};
use crate::text::Text;

/// The middle of the first caption track, `seconds` in: right below the ruler.
fn over(seconds: f64) -> Pos2 {
    pos2(ZERO + seconds as f32 * SECOND, 72.0)
}

impl Bench {
    fn captions(&mut self) -> Vec<String> {
        self.session.lock().sync(&self.stage);
        let all = self.picture();
        all.into_iter().filter(|t| t.starts_with('C')).collect()
    }

    fn said_there(&self) -> Vec<String> {
        let t = self.timeline();
        let own = captions::tracks(&t).flat_map(|t| t.clips());
        own.map(|c| c.caption.as_deref().unwrap().to_owned())
            .collect()
    }

    /// A frame of the Text panel; what it asks for is done.
    fn text(&mut self, panel: &mut Text, events: Vec<Event>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(760.0, 640.0))),
            events,
            ..Default::default()
        };
        let mut requests = PanelRequests::default();
        let ctx = self.ctx.clone();
        let window = windows::table(captions::TEXT);
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = PanelContext::new(
                &self.id,
                "Text",
                &self.stage,
                &self.author,
                &self.resources,
                &mut requests,
            );
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    bae_ui_panels::table::show(ui, &mut cx, window, panel);
                });
        });
        output.textures_delta.clear();
        self.words.clear();
        for shape in &output.shapes {
            words(&shape.shape, &mut self.words);
        }
        let asked = requests.invocations.iter();
        let own: Vec<_> = asked.filter(|i| i.id == CAPTION).cloned().collect();
        self.apply(requests);
        for Invocation { id, params } in own {
            self.action(&id, params);
        }
    }

    /// Commands about text, too.
    fn text_commands(&mut self, requests: PanelRequests) {
        for Invocation { id, params } in requests.invocations {
            self.run(&id, params);
        }
    }

    fn has(&self, word: &str) -> bool {
        self.words.iter().any(|w| w == word)
    }
}

fn file(b: &mut Bench) {
    let text = "1\n00:00:01,000 --> 00:00:02,000\none\n\n2\n00:00:02,000 --> 00:00:04,000\ntwo\n\n3\n00:00:05,000 --> 00:00:06,000\nand one more\n";
    let sequence = b.timeline().sequence.path.clone();
    b.run(
        "caption.import",
        json!({"sequence": sequence, "file": text}),
    );
}

#[test]
fn a_caption_on_the_timeline() {
    let mut b = Bench::new();
    b.film(0.0, 8.0);
    b.plain();
    b.session.lock().go_to(s(1.0));
    b.action(CAPTION, json!({"what": "add"}));
    b.frame(Vec::new());
    // Three seconds, selected, on a track of its own below the ruler; the others stay where they
    // are, and so does the playhead.
    assert_eq!(b.captions(), ["C1 1-4@0"]);
    assert_eq!(b.selected(), 1);
    assert_eq!(b.session.lock().playhead(), s(1.0));
    assert!(
        b.has("New caption") && b.has("C1") && b.has("Subtitle"),
        "{:?}",
        b.words
    );
    // Not a second one there.
    b.said.clear();
    b.action(CAPTION, json!({"what": "add"}));
    assert_eq!(b.said, [bae_ui::action::ids::NOTICE]);

    b.drag(over(2.0), over(3.0));
    assert_eq!(b.captions(), ["C1 2-5@0"]);
    b.drag(over(4.97), over(6.0));
    assert_eq!(b.captions(), ["C1 2-6.04@0"]);
    assert_eq!(b.picture()[..2], ["V1 0-8@4", "A1 0-8@4"]);
    // A clip of the pictures is taken hold of where it always was.
    b.click(at("V1", 3.0));
    assert_eq!(b.selected(), 2);
    // Cut, joined to one again, copied, deleted.
    b.click(over(3.0));
    b.session.lock().go_to(s(3.0));
    b.action(CAPTION, json!({"what": "split"}));
    assert_eq!(b.captions(), ["C1 2-3@0 3-6.04@1"]);
    b.action(CAPTION, json!({"what": "merge"}));
    assert_eq!(b.captions(), ["C1 2-6.04@0"]);
    b.action("edit.copy", Value::Null);
    b.session.lock().go_to(s(7.0));
    b.action("edit.paste", Value::Null);
    assert_eq!(b.captions(), ["C1 2-6.04@0 7-11.04@0"]);
    assert_eq!(b.selected(), 1);
    b.action("edit.clear", Value::Null);
    assert_eq!(b.captions(), ["C1 2-6.04@0"]);
}

#[test]
fn which_tracks_are_seen_and_where_the_next_one_is() {
    let mut b = Bench::new();
    b.plain();
    file(&mut b);
    file(&mut b);
    b.frame(Vec::new());
    let shown = |b: &Bench| captions::shown(&b.timeline());
    assert_eq!(shown(&b), Some("show_all"));
    b.action(CAPTION, json!({"what": "hide_all"}));
    assert_eq!(shown(&b), Some("hide_all"));
    assert!(b.timeline().frame_at(s(1.5)).captions.is_empty());
    b.action(CAPTION, json!({"what": "show_all"}));
    // Of the second track one is selected: that is the one that is meant.
    let second = b.track(TrackKind::Caption, 2);
    b.session.lock().captions = Some(second.clone());
    b.frame(Vec::new());
    b.action(CAPTION, json!({"what": "show_active"}));
    assert_eq!(shown(&b), Some("show_active"));
    let t = b.timeline();
    assert!(captions::tracks(&t).all(|t| t.info.enabled == (t.info.path == second)));

    for (what, to) in [
        ("next", 1.0),
        ("next", 2.0),
        ("next", 5.0),
        ("next", 5.0),
        ("previous", 2.0),
    ] {
        b.action(CAPTION, json!({ "what": what }));
        assert_eq!(b.session.lock().playhead(), s(to), "{what}");
    }
    let own = b.session.lock().chosen();
    assert!(own.len() == 1 && second.is_prefix_of(&own[0]), "{own:?}");
}

#[test]
fn the_list_of_what_is_said() {
    let mut b = Bench::new();
    b.plain();
    let mut panel = Text::new(b.session.clone());
    // Nothing is there yet: it says what can be done.
    b.text(&mut panel, Vec::new());
    assert!(b.has("Import captions from file"), "{:?}", b.words);
    file(&mut b);
    b.text(&mut panel, Vec::new());
    for word in [
        "one",
        "two",
        "and one more",
        "00:00:02:00",
        "00:00:06:00",
        "C1: Subtitle",
    ] {
        assert!(b.has(word), "{word}: {:?}", b.words);
    }

    // Written: all of it is selected first, Escape keeps what was written (PR-TEXT-119, 120).
    let first = {
        let t = b.timeline();
        captions::tracks(&t).next().unwrap().clips()[0].path.clone()
    };
    b.action(CAPTION, json!({"what": "write", "clip": first}));
    for _ in 0..3 {
        b.text(&mut panel, Vec::new());
    }
    b.text(&mut panel, vec![Event::Text("2468".into())]);
    b.text(&mut panel, Vec::new());
    assert_eq!(
        b.said_there()[0],
        "one",
        "it is not written before it is done"
    );
    let escape = |pressed| Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    b.text(&mut panel, vec![escape(true)]);
    b.text(&mut panel, vec![escape(false)]);
    assert_eq!(b.said_there(), ["2468", "two", "and one more"]);
    assert!(b.stage.undo(&b.author).is_some());
    assert_eq!(b.said_there()[0], "one");

    // Looked for: those that have it; where none has all of them stay (PR-TEXT-117).
    panel.search = "ONE".to_owned();
    b.text(&mut panel, Vec::new());
    assert!(
        b.has("2 found") && b.has("and one more") && !b.has("two"),
        "{:?}",
        b.words
    );
    panel.search = "2468".to_owned();
    b.text(&mut panel, Vec::new());
    assert!(b.has("Nothing found") && b.has("two"), "{:?}", b.words);
}

/// Ten thousand captions: a frame of the list and of the timeline draws only what is seen.
#[test]
fn many_captions() {
    let mut b = Bench::new();
    let mut text = String::new();
    for i in 0..10_000 {
        let (m, s) = (i / 60, i % 60);
        let (h, m) = (m / 60, m % 60);
        text +=
            &format!("{i}\n{h:02}:{m:02}:{s:02},000 --> {h:02}:{m:02}:{s:02},800\nline {i}\n\n");
    }
    let sequence = b.timeline().sequence.path.clone();
    b.run(
        "caption.import",
        json!({"sequence": sequence, "file": text}),
    );
    b.plain();
    let mut panel = Text::new(b.session.clone());
    b.text(&mut panel, Vec::new());
    let lines = |b: &Bench| b.words.iter().filter(|w| w.starts_with("line ")).count();
    assert!((5..20).contains(&lines(&b)), "{}", lines(&b));
    b.frame(Vec::new());
    assert!((5..30).contains(&lines(&b)), "{}", lines(&b));
    assert_eq!(
        b.timeline()
            .frame_at(Time::from_seconds(9_999.5))
            .captions
            .len(),
        1
    );
}

/// The Properties panel says how the captions look that are selected, and changes them.
#[test]
fn how_captions_look_is_in_properties() {
    use bae_edit::captions::Look;
    use bae_ui_panels::table::{Is, Side, Step};

    use crate::properties::{PANEL, Properties};

    let mut b = Bench::new();
    b.plain();
    file(&mut b);
    b.captions();
    let mut panel = Properties::new(b.session.clone());
    let window = windows::table(PANEL);
    let part = |id: &str| window.part(id).unwrap_or_else(|| panic!("{id}"));
    let mut tell = |b: &mut Bench, id: &str, value: Option<Said>| -> Is {
        let mut requests = PanelRequests::default();
        let mut cx = PanelContext::new(
            &b.id,
            "Properties",
            &b.stage,
            &b.author,
            &b.resources,
            &mut requests,
        );
        match value {
            Some(value) => panel.set(&mut cx, part(id), value, Step::Done),
            None if id == "to_track" => panel.press(&mut cx, part(id)),
            None => {}
        }
        let is = panel.is(&cx, part(id));
        b.apply(requests);
        is
    };
    let clips = |b: &Bench| -> Vec<PrimPath> {
        let t = b.timeline();
        let own = captions::tracks(&t).flat_map(|t| t.clips());
        own.map(|c| c.path.clone()).collect()
    };
    let number = |n: f64| Is::Now(Said::Number(n));
    // Nothing is selected: it is what it was, only to be seen.
    assert_eq!(tell(&mut b, "caption", None), Is::NotDone);
    let all = clips(&b);
    b.session.lock().select(&all[0], false, true);
    assert_eq!(tell(&mut b, "size", None), number(48.0));
    assert_eq!(tell(&mut b, "stroke", None), Is::Now(Said::On(false)));
    assert_eq!(tell(&mut b, "shadow_distance", None), number(3.0));
    assert_eq!(tell(&mut b, "kerning", None), Is::NotDone);

    tell(&mut b, "size", Some(Said::Number(60.0)));
    tell(&mut b, "stroke", Some(Said::On(true)));
    tell(&mut b, "align", Some(Said::Text("left".into())));
    tell(&mut b, "vertical", Some(Said::Text("top".into())));
    tell(&mut b, "offset_y", Some(Said::Number(12.0)));
    let look = |b: &Bench, i: usize| Look::of(&b.stage, &all[i], &b.timeline().sequence);
    let own = look(&b, 0);
    assert_eq!(own.text.style.font_size, 60.0);
    assert_eq!(own.text.style.stroke_width, 4.0);
    assert!(own.text.style.stroke_color.is_some());
    assert_eq!((own.area.as_str(), own.offset), ("top_left", [0.0, 12.0]));
    assert_eq!(look(&b, 1).text.style.font_size, 48.0);
    // Two that look otherwise; what is set is set for both.
    b.session.lock().select(&all[1], true, true);
    assert_eq!(tell(&mut b, "size", None), Is::Mixed);
    assert_eq!(tell(&mut b, "tracking", None), number(0.0));
    tell(&mut b, "tracking", Some(Said::Number(55.0)));
    assert_eq!(look(&b, 0).text.style.tracking, 55.0);
    assert_eq!(look(&b, 1).text.style.tracking, 55.0);
    assert_eq!(look(&b, 1).text.style.font_size, 48.0);
    // All of the track as the first one.
    let wanted = look(&b, 0);
    tell(&mut b, "to_track", None);
    for i in 0..3 {
        assert_eq!(look(&b, i), wanted, "{i}");
    }

    // It can be drawn, with what it says and which one it is.
    b.session.lock().select(&all[2], false, true);
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(420.0, 900.0))),
        ..Default::default()
    };
    let mut requests = PanelRequests::default();
    let ctx = b.ctx.clone();
    let mut output = ctx.run_ui(input, |ui| {
        let mut cx = PanelContext::new(
            &b.id,
            "Properties",
            &b.stage,
            &b.author,
            &b.resources,
            &mut requests,
        );
        egui::CentralPanel::default().show(ui, |ui| {
            bae_ui_panels::table::show(ui, &mut cx, window, &mut panel);
        });
    });
    output.textures_delta.clear();
    let mut said = Vec::new();
    for shape in &output.shapes {
        words(&shape.shape, &mut said);
    }
    for word in ["C1: Subtitle", "3/3", "and one more"] {
        assert!(said.iter().any(|w| w == word), "{word}: {said:?}");
    }
    assert!(said.iter().all(|w| w != "Crop"), "{said:?}");
}

/// Text of the sequence's own: with Ctrl+T, read and written in the Text panel, looked after in
/// Properties.
#[test]
fn text_in_the_sequence() {
    use bae_motion::graphics::texts;
    use bae_ui_panels::table::{Is, Side, Step};

    use crate::properties::{PANEL, Properties};

    let mut b = Bench::new();
    b.film(0.0, 8.0);
    b.plain();
    b.session.lock().go_to(s(2.0));
    let new = json!({"what": "text"});
    b.action("edit.graphic", new.clone());
    b.frame(Vec::new());
    assert_eq!(b.picture()[..2], ["V1 0-8@4", "V2 2-7@0"]);
    assert_eq!(b.selected(), 1);
    assert_eq!(b.session.lock().playhead(), s(2.0));
    // On the clip is what it says.
    assert!(b.has("New text layer"), "{:?}", b.words);
    // While it is selected another one is in the same graphic.
    b.action("edit.graphic", new);
    assert_eq!(b.picture()[..2], ["V1 0-8@4", "V2 2-7@0"]);

    let mut panel = Text::new(b.session.clone());
    let part = windows::table(captions::TEXT).part("page").unwrap();
    let resources = Resources::default();
    let mut requests = PanelRequests::default();
    let mut cx = PanelContext::new(
        &b.id,
        "Text",
        &b.stage,
        &b.author,
        &resources,
        &mut requests,
    );
    panel.set(&mut cx, part, Said::Number(2.0), Step::Done);
    b.text(&mut panel, Vec::new());
    let both = |b: &Bench| b.words.iter().filter(|w| *w == "New text layer").count();
    assert_eq!(both(&b), 2, "{:?}", b.words);
    assert!(b.has("00:00:02:00") && b.has("00:00:07:00"));

    // The upper one is the first in Properties; what is changed there is its own.
    let mut look = Properties::new(b.session.clone());
    let window = windows::table(PANEL);
    let part = |id: &str| window.part(id).unwrap_or_else(|| panic!("{id}"));
    let mut tell = |b: &mut Bench, id: &str, value: Option<Said>| -> Is {
        let mut requests = PanelRequests::default();
        let mut cx = PanelContext::new(
            &b.id,
            "Properties",
            &b.stage,
            &b.author,
            &resources,
            &mut requests,
        );
        if let Some(value) = value {
            look.set(&mut cx, part(id), value, Step::Done);
        }
        let is = look.is(&cx, part(id));
        b.text_commands(requests);
        is
    };
    let number = |n: f64| Is::Now(Said::Number(n));
    assert_eq!(tell(&mut b, "size", None), number(100.0));
    assert_eq!(tell(&mut b, "x", None), number(960.0));
    assert_eq!(tell(&mut b, "caption", None), Is::NotDone);
    tell(&mut b, "size", Some(Said::Number(64.0)));
    tell(&mut b, "x", Some(Said::Number(100.0)));
    tell(&mut b, "stroke", Some(Said::On(true)));
    tell(&mut b, "scale", Some(Said::Number(50.0)));
    assert_eq!(tell(&mut b, "size", None), number(64.0));
    assert_eq!(tell(&mut b, "x", None), number(100.0));
    assert_eq!(tell(&mut b, "stroke", None), Is::Now(Said::On(true)));
    assert_eq!(tell(&mut b, "stroke_width", None), number(4.0));
    assert_eq!(tell(&mut b, "scale_width", None), number(50.0));
    let comp = b.stage.prims_of(&bae_model::PrimType::COMP)[0].clone();
    let layers = texts(&b.stage, &comp);
    let size = |b: &Bench, i: usize| {
        let view = b.stage.prim(&layers[i].0).unwrap();
        match view.value("text:source") {
            Some(bae_model::Value::TextDocument(doc)) => doc.style.font_size,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!((size(&b, 0), size(&b, 1)), (64.0, 100.0));
}
