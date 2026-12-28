//! File > New: items without a file.

use bae_model::{PrimType, Value as Of};

use super::*;

/// As large as the sequence, beside what was imported, and clips as others are; what is over the
/// others has their picture.
#[test]
fn new_items_of_the_project() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    for window in [
        "pr.adjustment_layer",
        "pr.black_video",
        "pr.transparent_video",
    ] {
        assert_eq!(b.dialog(window, &[]).as_deref(), Some("item.new"));
    }
    let red = Said::Color([1.0, 0.0, 0.0, 1.0]);
    let wide = [("color", red), ("width", Said::Number(400.0))];
    b.dialog("pr.color_matte", &wide).unwrap();
    let kinds: Vec<_> = {
        let all = b.stage.prims_of(&PrimType::ASSET);
        let all = all.iter();
        let own = all.filter(|p| p.as_str().starts_with("/assets/"));
        let said = own.map(|p| {
            let view = b.stage.prim(p).unwrap();
            let word = |attr: &str| view.value(attr).and_then(Of::as_str).unwrap().to_owned();
            let wide = view.value("width").and_then(Of::as_f64).unwrap();
            let color = match view.value("solid_color") {
                Some(Of::Color(c)) => Some(*c),
                _ => None,
            };
            (word("name"), word("kind"), wide, color)
        });
        said.collect()
    };
    let item =
        |name: &str, kind: &str, wide: f64, color| (name.to_owned(), kind.to_owned(), wide, color);
    let mut wanted = vec![
        item("Adjustment Layer", "adjustment", 1920.0, None),
        item("Black Video", "solid", 1920.0, Some([0.0, 0.0, 0.0, 1.0])),
        item("Transparent Video", "solid", 1920.0, Some([0.0; 4])),
        item("Color Matte", "solid", 400.0, Some([1.0, 0.0, 0.0, 1.0])),
    ];
    let mut kinds = kinds;
    kinds.sort_by(|a, b| a.0.cmp(&b.0));
    wanted.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(kinds, wanted);

    // The adjustment layer as a clip: five seconds, over the film, without a sound.
    let over = {
        let all = b.stage.prims_of(&PrimType::ASSET);
        let all = all.iter();
        let mut own = all.filter(|p| {
            let view = b.stage.prim(p).unwrap();
            view.value("kind").and_then(Of::as_str) == Some("adjustment")
        });
        own.next().unwrap().clone()
    };
    let track = b.track(TrackKind::Video, 2);
    b.run(
        "clip.place",
        json!({"source": over, "at": s(1.0), "video": track}),
    );
    assert_eq!(b.picture()[..2], ["V1 0-4@4", "V2 1-6@0"]);
    let sequence = b.timeline().sequence.path.clone();
    let mut eval = bae_anim::Evaluator::new();
    let now = eval.evaluate_comp(&b.stage, &sequence, s(2.0)).unwrap();
    assert_eq!(now.layers[0].kind, bae_model::LayerKind::Adjustment);
}

/// Edit > Duplicate, Remove Unused, Consolidate Duplicates, and File > New > Sequence From Clip,
/// of what is selected in the project.
#[test]
fn items_of_the_menu_bar() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    let items = |b: &Bench| b.stage.prims_of(&PrimType::ASSET).len();
    let first = items(&b);
    let cut = b.timeline().sequence.path.clone();
    // Nothing is selected: nothing happens.
    b.session.lock().items.clear();
    for id in ["edit.duplicate", "edit.sequence_from_clip"] {
        b.said.clear();
        b.action(id, Value::Null);
        assert!(b.said.is_empty(), "{:?}", b.said);
    }

    let film = PrimPath::new("/film").unwrap();
    b.session.lock().items = vec![film.clone()];
    b.action("edit.duplicate", Value::Null);
    assert_eq!(items(&b), first + 1);
    // The film is in the sequence, its copy is not; whatever else nothing shows goes, too.
    b.action("edit.clean", Value::Null);
    assert!(b.stage.has_prim(&film));
    assert_eq!(b.picture(), ["V1 0-4@4", "A1 0-4@4"]);
    let left = items(&b);
    b.said.clear();
    b.action("edit.clean", Value::Null);
    b.action("edit.clean", json!({"what": "same"}));
    assert!(b.said.is_empty() && items(&b) == left, "{:?}", b.said);

    b.action("edit.sequence_from_clip", Value::Null);
    b.session.lock().sync(&b.stage);
    assert_eq!(b.stage.prims_of(&PrimType::SEQUENCE).len(), 2);
    // It is the one that is open now, and can be copied itself.
    let made = b.session.lock().active.clone().unwrap();
    assert_ne!(made, cut);
    b.session.lock().items = vec![made];
    b.action("edit.duplicate", Value::Null);
    assert_eq!(b.stage.prims_of(&PrimType::SEQUENCE).len(), 3);
}

/// Make Subclip of what a clip shows, of an item, and of what the source monitor has marked;
/// Edit Subclip.
#[test]
fn subclips_from_the_key_to_the_item() {
    let mut b = Bench::new();
    let (program, source) = SharedEdit::both();
    b.session = program.clone();
    b.film(0.0, 4.0);
    program.lock().sync(&b.stage);
    let film = PrimPath::new("/film").unwrap();
    let parts = |b: &Bench| -> Vec<(PrimPath, String)> {
        let all = b.stage.prims_of(&PrimType::ASSET);
        let all = all.iter();
        let own = all.filter(|p| bae_edit::query::whole(&b.stage, p) != **p);
        own.map(|p| (p.clone(), crate::name_of(&b.stage, p)))
            .collect()
    };
    let part = |b: &Bench, p: &PrimPath| bae_edit::query::source(&b.stage, p).unwrap().part;
    let ends = |from: f64, to: f64| Some((s(from), s(to)));

    // Nothing is selected.
    b.action("edit.make_subclip", Value::Null);
    assert!(b.said.is_empty(), "{:?}", b.said);

    // Of a clip: the part it shows.
    let clip = b.timeline().tracks[0].clips()[0].path.clone();
    program.lock().selected = [clip].into();
    b.action("edit.make_subclip", Value::Null);
    assert_eq!(b.said, ["pr.subclip"]);
    let made = b.dialog("pr.subclip", &[]);
    assert_eq!(made.as_deref(), Some("subclip.create"));
    let first = parts(&b).remove(0);
    assert!(first.1.ends_with("001"), "{}", first.1);
    assert_eq!(part(&b, &first.0), ends(4.0, 8.0));

    // Of an item, of which the source monitor has marked something.
    program.lock().selected.clear();
    program.lock().items = vec![film.clone()];
    source.lock().show(&film);
    source.lock().sync(&b.stage);
    source.lock().mark((Some(s(1.0)), Some(s(3.0))));
    b.action("edit.make_subclip", Value::Null);
    b.dialog("pr.subclip", &[("restrict", Said::On(false))])
        .unwrap();
    let all = parts(&b);
    let second = all.iter().find(|(_, name)| name.ends_with("002"));
    let second = second.unwrap().0.clone();
    assert_eq!(part(&b, &second), ends(1.0, 3.0));

    // Its start is typed, and then moved.
    program.lock().items = vec![film.clone(), second.clone()];
    b.said.clear();
    b.action("edit.edit_subclip", Value::Null);
    assert_eq!(b.said, ["pr.edit_subclip"]);
    let typed = [("start", Said::Text("00:00:02:00".into()))];
    assert_eq!(
        b.dialog("pr.edit_subclip", &typed).as_deref(),
        Some("subclip.edit")
    );
    assert_eq!(part(&b, &second), ends(2.0, 3.0));
    b.action("edit.edit_subclip", Value::Null);
    let moved = [("end_by", Said::Text("00:00:02:00".into()))];
    b.dialog("pr.edit_subclip", &moved).unwrap();
    assert_eq!(part(&b, &second), ends(2.0, 5.0));

    // In the source monitor it is marked by itself, and what goes into the sequence is that.
    let shown = {
        let mut source = source.lock();
        source.show(&second);
        source.sync(&b.stage);
        source.marks()
    };
    assert_eq!(shown, (Some(s(2.0)), Some(s(5.0))));
    program.lock().go_to(s(10.0));
    b.action("edit.overwrite", Value::Null);
    assert_eq!(b.picture()[0], "V1 0-4@4 10-13@2");
}

/// Modify Clip: another rate is made of a film, its timecode begins elsewhere, and its clips play
/// one channel; only what is another one is written, in one step.
#[test]
fn footage_is_modified() {
    let mut b = Bench::new();
    b.film(0.0, 4.0);
    let film = PrimPath::new("/film").unwrap();
    b.run(
        "attr.set",
        json!({
            "path": "/film", "attr": "frame_rate",
            "value": {"type": "frame_rate", "value": {"num": 50, "den": 1}},
        }),
    );
    b.session.lock().sync(&b.stage);
    b.session.lock().items = vec![film.clone()];
    let ask = |b: &mut Bench, page: u32| {
        b.action("edit.modify", json!({"page": page}));
        assert!(b.session.lock().modifies.is_some());
    };
    let finish = |b: &mut Bench, set: &[(&'static str, Said)]| {
        // (What the window does is an action, which makes the commands.)
        let window = windows::tables().get("pr.modify").unwrap();
        let side = dialogs::Dialogs::new(b.session.clone());
        let mut requests = PanelRequests::default();
        let cx = PanelContext::new(
            &b.id,
            "Timeline",
            &b.stage,
            &b.author,
            &b.resources,
            &mut requests,
        );
        let mut values = Values::new();
        window.each(&mut |part| {
            values.extend(part.is.clone().map(|v| (part.id, v)));
        });
        side.opens(&cx, window, &mut values);
        let first = values.clone();
        values.extend(set.iter().cloned());
        let all = values.iter().map(|(id, v)| ((*id).to_owned(), v.json()));
        let done = side.runs(&cx, window, window.runs.unwrap(), all.collect());
        let done = done.unwrap();
        b.said.clear();
        b.action(&done.id, done.params);
        first
    };
    let text = |t: &str| Said::Text(t.into());

    ask(&mut b, 2);
    let first = finish(
        &mut b,
        &[("rate_from", text("assume")), ("rate", Said::Number(25.0))],
    );
    assert_eq!(
        (&first["rate"], &first["page"]),
        (&Said::Number(50.0), &Said::Number(2.0))
    );
    let rate = |b: &Bench| match b.stage.prim(&film).unwrap().value("frame_rate") {
        Some(Of::FrameRate(rate)) => rate.as_f64(),
        other => panic!("{other:?}"),
    };
    assert_eq!(rate(&b), 25.0);
    // Nothing else was touched.
    ask(&mut b, 3);
    finish(&mut b, &[("timecode", text("01:00:00:00"))]);
    assert_eq!(b.said, ["attr.set_many"]);
    let start = Timeline::read(&b.stage, &film)
        .unwrap()
        .sequence
        .start_timecode;
    assert_eq!(start, s(3600.0));
    ask(&mut b, 0);
    let first = finish(
        &mut b,
        &[("format", text("mono")), ("left", Said::Number(1.0))],
    );
    assert_eq!(first["timecode"], text("01:00:00:00"));
    let t = b.timeline();
    let sound = t.tracks.iter().find(|t| t.info.kind == TrackKind::Audio);
    let sound = &sound.unwrap().clips()[0].path;
    let own = b
        .stage
        .prim(sound)
        .unwrap()
        .value("source_channels")
        .cloned();
    assert_eq!(own, Some(Of::FloatList(vec![1.0])));
    // OK without a change writes nothing.
    ask(&mut b, 0);
    finish(&mut b, &[]);
    assert!(b.said.is_empty(), "{:?}", b.said);
}

/// The window of Auto Reframe Sequence: the name follows the shape until the user writes one.
#[test]
fn a_sequence_in_another_shape() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.plain();
    let side = dialogs::Dialogs::new(b.session.clone());
    let window = windows::table("pr.auto_reframe");
    let mut values = Values::new();
    window.each(&mut |part| values.extend(part.is.clone().map(|v| (part.id, v))));
    let text = |t: &str| Said::Text(t.to_owned());
    let mut requests = PanelRequests::default();
    let cx = PanelContext::new(
        &b.id,
        "Timeline",
        &b.stage,
        &b.author,
        &b.resources,
        &mut requests,
    );
    side.opens(&cx, window, &mut values);
    assert_eq!(values["name"], text("Cut (1x1)"));
    let ratio = window.part("ratio").unwrap();
    values.insert("ratio", text("vertical"));
    side.changed(&cx, window, ratio, &mut values);
    assert_eq!(values["name"], text("Cut (9x16)"));
    values.insert("name", text("Mine"));
    values.insert("ratio", text("portrait"));
    side.changed(&cx, window, ratio, &mut values);
    assert_eq!(values["name"], text("Mine"));
}
