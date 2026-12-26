//! Edit ▸ Paste of what other programs copied.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::actions::ids;
use crate::artwork::{Job, Paster, Source, Target};

/// What another program copied: its number and, for artwork, the PDF or Illustrator's own data.
#[derive(Default)]
struct Fake(Mutex<(u64, Option<Vec<u8>>)>, std::sync::atomic::AtomicBool);

const OWN: &[u8] = b"%!PS-Adobe";

impl Fake {
    fn copy(&self, pdf: Option<Vec<u8>>) {
        let mut c = self.0.lock().unwrap();
        *c = (c.0 + 1, pdf);
    }
}

impl Source for Fake {
    fn sequence(&self) -> Option<u64> {
        Some(self.0.lock().unwrap().0)
    }
    fn glance(&self) -> (Option<u64>, bool) {
        let copied = self.0.lock().unwrap();
        (Some(copied.0), copied.1.is_some())
    }
    fn native(&self) -> Option<Vec<u8>> {
        let data = self.0.lock().unwrap().1.clone();
        data.filter(|d| d.starts_with(OWN))
    }
    fn pdf(&self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().1.clone()
    }
    fn text(&self) -> Option<String> {
        None
    }
    fn interrupted(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::Relaxed)
    }
}

fn two_squares() -> Vec<u8> {
    let art = "1 0 0 rg 0 0 40 40 re f 0 0 1 rg 60 0 40 40 re f";
    format!(
        "%PDF-1.6\n1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n\
         2 0 obj\n<</Type/Pages/Kids[3 0 R]/Count 1>>\nendobj\n\
         3 0 obj\n<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 40]/Contents 4 0 R>>\nendobj\n\
         4 0 obj\n<</Length {}>>stream\n{art}\nendstream\nendobj\n\
         trailer\n<</Root 1 0 R>>\nstartxref\n0\n%%EOF\n",
        art.len()
    )
    .into_bytes()
}

/// Puts `placement` into the project, as slowly as can be.
fn place(h: &mut Harness, mut placement: crate::artwork::Placement) {
    let session = h.session();
    let mut run = |i: &Invocation| Ok(h.run(&i.id, i.params.clone()));
    while placement.work(Duration::ZERO, Duration::ZERO, &session, &mut run) {}
}

/// A drawing of many objects comes in many commands. It is what it would be in one, shown only
/// when it is whole, and one undo step.
#[test]
fn a_large_drawing_arrives_whole() {
    use std::fmt::Write as _;
    let mut art = String::from("%!PS-Adobe-3.0\r%AI5_BeginLayer\r(L) Ln\r0 0 0 0 1 0 0 Xa\ru\r");
    for i in 0..400 {
        let end = i + 1;
        write!(art, "{i} 0 m\r{i} 9 L\r{end} 9 L\rf\r").unwrap();
        write!(art, "%_/XMLUID : (N{i}) ; (AI10_ArtUID) ,\r").unwrap();
    }
    art += "U\r9 () XW\r-9 0 m\r-9 9 L\r-5 9 L\rf\rLB\r%AI5_EndLayer--\r";
    let copied = bae_interop_ai::read_native(art.as_bytes());
    let mut h = Harness::new();
    let (comp, solid, _) = h.comp_with_layers();
    h.session().lock().selected_layers = vec![solid.clone()];
    let target = Target::of(&h.stage, &h.session()).unwrap();
    let job = Job::new(Default::default());
    let mut placement = None;
    job.place(copied, target, |p| placement = Some(p));
    let mut placement = placement.unwrap();
    let session = h.session();
    let mut turns = 0;
    loop {
        let mut run = |i: &Invocation| Ok(h.run(&i.id, i.params.clone()));
        let more = placement.work(Duration::ZERO, Duration::ZERO, &session, &mut run);
        turns += 1;
        // Never seen in pieces.
        let layers = query::comp_layers(&h.stage, &comp);
        if let Some(group) = layers.get(2).filter(|_| layers.len() == 4) {
            let on = query::attr_spec(&h.stage, group, "enabled").is_none();
            assert_eq!(on, !more, "after {turns} turns");
        }
        if !more {
            break;
        }
    }
    assert!(turns > 10, "{turns}");
    let layers = query::comp_layers(&h.stage, &comp);
    assert_eq!((layers.len(), &layers[3]), (4, &solid));
    // Wherever in the layer they are.
    let inside = format!("{}/", layers[2]);
    let names: Vec<_> = (h.stage.traverse().iter())
        .filter(|p| p.to_string().starts_with(&inside) && p.name().starts_with('N'))
        .map(|p| p.name().to_owned())
        .collect();
    let expected: Vec<_> = (0..400).rev().map(|i| format!("N{i}")).collect();
    assert_eq!(names, expected);
    h.stage.undo(&h.author).unwrap();
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 2, "one step");
}

/// Objects with opacity masks have these as mattes: also where a drawing comes in many commands
/// each is the layer above, and stays turned off.
#[test]
fn opacity_masks_are_the_layers_above() {
    use std::fmt::Write as _;
    let mut art = String::from("%!PS-Adobe-3.0\r%AI5_BeginLayer\r(L) Ln\r0 0 0 0 1 0 0 Xa\r");
    for i in 0..49 {
        // (An open zigzag, for a layer that comes in parts; and now and then a small one.)
        let points = if i % 3 == 0 { 2 } else { 40 };
        write!(art, "u\r").unwrap();
        for k in 0..points {
            write!(art, "{k} 0 m\r{k} 9 L\r{} 9 L\rf\r", k + 1).unwrap();
        }
        write!(
            art,
            "U\r%_/ArtDictionary :\r%_/XMLUID : (N{i}) ; (AI10_ArtUID) ,\r%_/Mask :\r\
             %_1 /Bool (Clipping) ,\r%_0 /Bool (Inverted) ,\r%_0 /Bool (Disabled) ,\r%_X=\r\
             %_0 0 m\r%_0 9 L\r%_9 9 L\r%_f\r%_X+\r%_ (Art) ,\r%_; (AI9_Mask) ,\r%_;\r%_\r\
             9 () XW\r"
        )
        .unwrap();
    }
    art += "LB\r%AI5_EndLayer--\r";
    let copied = bae_interop_ai::read_native(art.as_bytes());
    let mut h = Harness::new();
    let (comp, ..) = h.comp_with_layers();
    let target = Target::of(&h.stage, &h.session()).unwrap();
    let mut placement = None;
    Job::new(Default::default()).place(copied, target, |p| placement = Some(p));
    place(&mut h, placement.unwrap());
    let layers = query::comp_layers(&h.stage, &comp);
    let set = |layer: &PrimPath, attr: &str| {
        query::attr_spec(&h.stage, layer, attr).and_then(|s| s.value.clone())
    };
    let mut masked = 0;
    for (at, layer) in layers.iter().enumerate() {
        let Some(matte) = set(layer, "track_matte_layer") else {
            continue;
        };
        masked += 1;
        assert_eq!(matte, Value::PrimRef(layers[at - 1].clone()));
        assert_eq!(set(&layers[at - 1], "enabled"), Some(Value::Bool(false)));
        assert_eq!(set(layer, "enabled"), None);
    }
    assert_eq!(masked, 49);
}

/// A text on a path still runs along it when it is in the comp: along the mask of its own layer.
/// And its font is said to be missing.
#[test]
fn a_text_keeps_its_path() {
    use bae_interop_ai::{AiDocument, AiItem, AiLayer, AiText, AiTextPath, Artboard, Copied};
    let mut text = AiText::new("Along", "NoSuchFont-Regular", 24.0);
    let path = kurbo::BezPath::from_svg("M0 0C10 40 60 40 90 0").unwrap();
    text.path = Some(Box::new(AiTextPath {
        path: bae_vector::path::from_bez_path(&path).remove(0),
        margins: [5.0, 0.0],
        reversed: false,
    }));
    let mut layer = AiLayer::new("Layer");
    layer.items.push(AiItem::Text(text));
    let mut board = Artboard::new("", [100.0, 100.0]);
    board.layers.push(layer);
    let copied = Copied {
        title: String::new(),
        doc: AiDocument {
            artboards: vec![board],
            ..AiDocument::default()
        },
        boards: Vec::new(),
    };
    let mut h = Harness::new();
    let (comp, ..) = h.comp_with_layers();
    let target = Target::of(&h.stage, &h.session()).unwrap();
    let mut placement = None;
    let job = Job::new(Default::default());
    job.place(Ok(copied), target, |p| placement = Some(p));
    place(&mut h, placement.unwrap());
    assert_eq!(job.progress().missing_fonts, ["NoSuchFont-Regular"]);
    let layer = &query::comp_layers(&h.stage, &comp)[0];
    let on = query::attr_spec(&h.stage, layer, "text:path").and_then(|s| s.value.clone());
    let mask = on.as_ref().and_then(|v| v.as_prim_ref()).unwrap();
    assert!(
        h.stage.prim(mask).is_some() && layer.is_ancestor_of(mask),
        "{mask}"
    );
}

/// Texts that are to be shapes are shapes only: no text is left, and one step takes them back.
#[test]
fn texts_become_shapes_where_that_is_asked_for() {
    use bae_interop_ai::{
        AiDocument, AiGroup, AiItem, AiLayer, AiMask, AiText, Artboard, Copied, Placing,
    };
    let mut layer = AiLayer::new("Layer");
    // The one below multiplies, and is seen through a third one.
    for (text, y) in [("Ab", 20.0), ("c", 60.0)] {
        let mut text = AiText::new(text, "ArialMT", 24.0);
        text.position = [10.0, y];
        layer.items.push(AiItem::Text(text));
    }
    let mut masked = AiGroup::new(Some("c".into()));
    masked.items.extend(layer.items.pop());
    masked.blend = bae_vector::BlendMode::Multiply;
    let mask = AiItem::Text(AiText::new("m", "ArialMT", 24.0));
    let (inverted, items) = (true, vec![mask]);
    masked.mask = Some(Box::new(AiMask { inverted, items }));
    layer.items.push(AiItem::Group(masked));
    let mut board = Artboard::new("", [100.0, 100.0]);
    board.layers.push(layer);
    let copied = Copied {
        title: String::new(),
        doc: AiDocument {
            artboards: vec![board],
            ..AiDocument::default()
        },
        boards: Vec::new(),
    };
    let mut h = Harness::new();
    let (comp, ..) = h.comp_with_layers();
    let target = Target::of(&h.stage, &h.session()).unwrap();
    let mut placement = None;
    let placing = Placing {
        outlines: true,
        ..Placing::default()
    };
    Job::new(placing).place(Ok(copied), target, |p| placement = Some(p));
    place(&mut h, placement.unwrap());
    let layers = query::comp_layers(&h.stage, &comp);
    assert_eq!(layers.len(), 5);
    let set = |layer: &PrimPath, attr: &str| {
        query::attr_spec(&h.stage, layer, attr).and_then(|s| s.value.clone())
    };
    let token = |v: &str| Some(Value::Enum(v.into()));
    for layer in &layers[..3] {
        assert_eq!(set(layer, "kind"), token("shape"), "{layer}");
    }
    let [_, matte, masked, ..] = &layers[..] else {
        unreachable!()
    };
    assert_eq!(set(masked, "blend_mode"), token("multiply"));
    assert_eq!(set(masked, "track_matte"), token("luma_inverted"));
    let above = Some(Value::PrimRef(matte.clone()));
    assert_eq!(set(masked, "track_matte_layer"), above);
    assert_eq!(set(matte, "enabled"), Some(Value::Bool(false)));
    assert_eq!(set(&layers[0], "blend_mode"), None);
    h.stage.undo(&h.author).unwrap();
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 2, "one step");
}

/// A group with a clip among other things is a comp of its own, and a layer shows it.
#[test]
fn a_group_that_is_a_comp_is_shown() {
    let square = "0 0 m\r0 9 L\r9 9 L\r9 0 L\r0 0 L\rf\r";
    let art = format!(
        "%!PS-Adobe-3.0\r%AI5_BeginLayer\r(L) Ln\r0 0 0 0 1 0 0 Xa\ru\r{square}q\r{square}\
         1 1 m\r1 5 L\r5 5 L\rh\rW\rn\rQ\r9 () XW\rU\r%_/XMLUID : (Card) ; (AI10_ArtUID) ,\r\
         9 () XW\rLB\r%AI5_EndLayer--\r"
    );
    let copied = bae_interop_ai::read_native(art.as_bytes());
    let mut h = Harness::new();
    let (comp, ..) = h.comp_with_layers();
    let target = Target::of(&h.stage, &h.session()).unwrap();
    let mut placement = None;
    Job::new(Default::default()).place(copied, target, |p| placement = Some(p));
    place(&mut h, placement.unwrap());
    let layers = query::comp_layers(&h.stage, &comp);
    let source = query::attr_spec(&h.stage, &layers[0], "source").and_then(|s| s.value.clone());
    let shown = source.as_ref().and_then(|v| v.as_prim_ref()).unwrap();
    assert_eq!(query::comp_layers(&h.stage, shown).len(), 2);
    h.stage.undo(&h.author).unwrap();
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 2, "one step");
}

/// Edit ▸ Paste pastes whatever was copied last: artwork of another program (a layer for
/// each object, above the selected layer, selected, one undo step) or BAE's own layers.
#[test]
fn paste_takes_what_was_copied_last() {
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let mut tl = TimelinePanel::default();
    let clip = Arc::new(Fake::default());
    h.session().lock().artwork.source = Some(clip.clone());
    // What the app does with its window: the paste comes back from its thread in parts.
    let (send, placements) = std::sync::mpsc::channel();
    let send = Mutex::new(send);
    let paster = Paster::new(move |p| send.lock().unwrap().send(p).unwrap());
    h.resources.insert(paster);
    let said = Arc::new(Mutex::new(0));
    let notices = said.clone();
    let actions = bae_ui::Actions::new(move |_| *notices.lock().unwrap() += 1);
    h.resources.insert(actions);
    let run = |h: &mut Harness, tl: &mut TimelinePanel, id: &str| {
        let artwork = id == ids::PASTE && h.session().lock().artwork.is_last();
        let r = h.action(tl, Invocation::new(id));
        h.apply(r);
        if artwork && let Ok(p) = placements.recv_timeout(Duration::from_secs(5)) {
            place(h, p);
        }
        h.frame("timeline", tl, Vec::new());
        query::comp_layers(&h.stage, &comp)
    };
    let is_last = |h: &Harness| h.session().lock().artwork.is_last();
    assert!(!is_last(&h), "nothing was copied");
    clip.copy(Some(two_squares()));
    assert!(is_last(&h));
    h.session().lock().selected_layers = vec![solid.clone()];
    let layers = run(&mut h, &mut tl, ids::PASTE);
    assert_eq!(layers.len(), 4);
    assert_eq!([&layers[0], &layers[3]], [&shape, &solid]);
    assert_eq!(h.session().lock().selected_layers, layers[1..3]);
    let position = |l| {
        let v = query::attr_spec(&h.stage, l, "transform:position");
        v.and_then(|a| a.value.clone())
    };
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let (x, y) = (f64::from(info.width) / 2., f64::from(info.height) / 2.);
    assert_eq!(position(&layers[1]), Some(Value::Vec3([x + 30., y, 0.])));
    assert_eq!(position(&layers[2]), Some(Value::Vec3([x - 30., y, 0.])));
    h.stage.undo(&h.author).unwrap();
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 2, "one step");

    // Copied in BAE after it: that is pasted.
    h.session().lock().selected_layers = vec![solid.clone()];
    run(&mut h, &mut tl, ids::COPY);
    assert!(!is_last(&h));
    assert_eq!(run(&mut h, &mut tl, ids::PASTE).len(), 3);
    // Text copied elsewhere is no artwork; artwork copied again is.
    clip.copy(None);
    assert_eq!(run(&mut h, &mut tl, ids::PASTE).len(), 4);
    clip.copy(Some(two_squares()));
    assert_eq!(run(&mut h, &mut tl, ids::PASTE).len(), 6);
    // What cannot be read is said, not taken for something copied before.
    clip.copy(Some(b"no PDF".to_vec()));
    h.action(&mut tl, Invocation::new(ids::PASTE));
    let end = Instant::now() + Duration::from_secs(5);
    while *said.lock().unwrap() == 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(*said.lock().unwrap(), 1);
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 6);
    // So is a copy of Illustrator's that did not get through; what BAE has is not pasted for it.
    clip.copy(None);
    clip.1.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(run(&mut h, &mut tl, ids::PASTE).len(), 6);
    assert_eq!(*said.lock().unwrap(), 2);
    // Another project in the window: other programs' copies are pasted as before.
    clip.1.store(false, std::sync::atomic::Ordering::Relaxed);
    clip.copy(Some(two_squares()));
    let shared = h.session();
    shared.replace_project();
    assert!(is_last(&h));
    shared.lock().open_comp(&comp);
    assert_eq!(run(&mut h, &mut tl, ids::PASTE).len(), 8);
    // What was copied in BAE went with its project; that there is nothing is said.
    h.session().lock().selected_layers = vec![solid.clone()];
    run(&mut h, &mut tl, ids::COPY);
    shared.replace_project();
    shared.lock().open_comp(&comp);
    clip.copy(None);
    assert_eq!(run(&mut h, &mut tl, ids::PASTE).len(), 8);
    assert_eq!(*said.lock().unwrap(), 3);
    // And that no comp is open to paste it into.
    clip.1.store(false, std::sync::atomic::Ordering::Relaxed);
    clip.copy(Some(two_squares()));
    h.session().lock().close_comp(&comp);
    h.action(&mut tl, Invocation::new(ids::PASTE));
    assert_eq!(*said.lock().unwrap(), 4);
    assert!(placements.try_recv().is_err());
    assert_eq!(query::comp_layers(&h.stage, &comp).len(), 8);
}
