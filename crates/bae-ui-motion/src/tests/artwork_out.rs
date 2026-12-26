//! Edit ▸ Copy for Illustrator, and the frame as a PDF and an SVG.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bae_interop_ai::{AiItem, read_bytes, read_native};

use super::*;
use crate::actions::ids;
use crate::artwork::Source;

/// The system clipboard: its number, Illustrator's own data, a PDF.
#[derive(Default)]
struct Board(Mutex<(u64, [Option<Vec<u8>>; 2])>);

impl Board {
    fn now(&self) -> u64 {
        self.0.lock().unwrap().0
    }

    /// Another program copies something.
    fn copy(&self, artwork: Option<Vec<u8>>) {
        let mut board = self.0.lock().unwrap();
        *board = (board.0 + 1, [None, artwork]);
    }

    /// Waits until something is on it after `number`.
    fn wait(&self, number: u64) -> bool {
        let end = Instant::now() + Duration::from_secs(20);
        while self.now() == number && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.now() != number
    }
}

impl Source for Board {
    fn sequence(&self) -> Option<u64> {
        Some(self.now())
    }
    fn glance(&self) -> (Option<u64>, bool) {
        let board = self.0.lock().unwrap();
        (Some(board.0), board.1[1].is_some())
    }
    fn native(&self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().1[0].clone()
    }
    fn pdf(&self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().1[1].clone()
    }
    fn text(&self) -> Option<String> {
        None
    }
    fn offer(&self, [native, pdf]: [Vec<u8>; 2], at: Option<u64>) -> Option<u64> {
        let mut board = self.0.lock().unwrap();
        (Some(board.0) == at).then(|| {
            *board = (board.0 + 1, [Some(native), Some(pdf)]);
            board.0
        })
    }
}

/// A shape layer in the comp, a red rectangle.
fn with_a_rectangle(h: &mut Harness) -> (PrimPath, PrimPath) {
    let (comp, ..) = h.comp_with_layers();
    let made = h.run(
        "layer.create",
        json!({"comp": comp, "kind": "shape", "name": "Card (1)", "shape": "star", "size": [100, 100]}),
    );
    let layer: PrimPath = serde_json::from_value(made["path"].clone()).unwrap();
    (comp, layer)
}

/// What is copied in BAE is there for Illustrator, too, and BAE still pastes its own layers.
#[test]
fn copied_layers_are_there_for_illustrator() {
    let mut h = Harness::new();
    let (comp, layer) = with_a_rectangle(&mut h);
    let board = Arc::new(Board::default());
    h.session().lock().artwork.source = Some(board.clone());
    let mut tl = TimelinePanel::default();
    let run = |h: &mut Harness, tl: &mut TimelinePanel, id: &str| {
        let r = h.action(tl, Invocation::new(id));
        h.apply(r);
        h.frame("timeline", tl, Vec::new());
        query::comp_layers(&h.stage, &comp)
    };
    let before = run(&mut h, &mut tl, ids::DESELECT_ALL).len();
    h.session().lock().selected_layers = vec![layer.clone()];
    run(&mut h, &mut tl, ids::COPY);
    assert!(board.wait(0), "nothing on the clipboard");
    let native = board.native().unwrap();
    let copied = read_native(&native).unwrap();
    let info = query::comp_info(&h.stage, &comp).unwrap();
    let size = [info.width, info.height].map(f64::from);
    assert_eq!(copied.board_size(), Some(size));
    let [item] = copied.doc.artboards[0].layers[0].items.as_slice() else {
        panic!("{:?}", copied.doc)
    };
    assert_eq!(item.name(), Some("Card (1)"));
    assert!(matches!(item, AiItem::Path(_) | AiItem::Group(_)));
    assert!(read_bytes("", &board.pdf().unwrap()).is_ok());
    // It is BAE's own copy: Paste makes the layer again, not artwork of it.
    let at = Instant::now();
    while h.session().lock().artwork.is_last() && at.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!h.session().lock().artwork.is_last());
    let layers = run(&mut h, &mut tl, ids::PASTE);
    assert_eq!(layers.len(), before + 1);
    // What another program copies after that is the last copy, and is left alone.
    board.copy(Some(b"%PDF-1.6".to_vec()));
    assert!(h.session().lock().artwork.is_last());
    // A copy of what Illustrator has nothing for leaves the clipboard as it is.
    let number = board.now();
    h.session().lock().selected_layers = vec![layer.clone()];
    h.session().lock().selected_props = vec![(layer, "transform:opacity".into())];
    run(&mut h, &mut tl, ids::COPY);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(board.now(), number);
    assert!(!h.session().lock().artwork.is_last());
}

/// Somebody copies elsewhere while BAE's copy is made: theirs stays. And of two copies in BAE only
/// the last one goes there.
#[test]
fn a_later_copy_is_not_replaced() {
    let board = Arc::new(Board::default());
    let mut clipboard = crate::artwork::Clipboard::default();
    clipboard.source = Some(board.clone());
    clipboard.copied_here();
    board.copy(None);
    assert!(!clipboard.offer(clipboard.turn_to_offer()));
    assert_eq!(board.now(), 1);
    clipboard.copied_here();
    let old = clipboard.turn_to_offer();
    clipboard.copied_here();
    assert!(!clipboard.offer(old));
    assert!(clipboard.offer(clipboard.turn_to_offer()));
    assert_eq!(board.now(), 2);
    assert!(!clipboard.is_last());
}

#[test]
fn a_frame_is_a_pdf_and_an_svg() {
    let mut h = Harness::new();
    let (comp, _) = with_a_rectangle(&mut h);
    h.session().lock().open_comp(&comp);
    let dir = tempfile::tempdir().unwrap();
    let mut viewer = CompositionViewer::new(None);
    let mut export = |h: &mut Harness, id: &str, file: &str| {
        let path = dir.path().join(file);
        let params = json!({ "path": path });
        h.action(&mut viewer, Invocation::with_params(id, params));
        std::fs::read(path).unwrap()
    };
    let pdf = export(&mut h, ids::EXPORT_FRAME_PDF, "frame.pdf");
    let read = read_bytes("frame", &pdf).unwrap();
    let names: Vec<_> = (read.artboards[0].layers.iter())
        .map(|l| l.name.as_str())
        .collect();
    assert!(names.contains(&"Card (1)"), "{names:?}");
    let svg = export(&mut h, ids::EXPORT_FRAME_SVG, "frame.svg");
    let svg = String::from_utf8(svg).unwrap();
    assert!(svg.contains("data-name=\"Card (1)\""), "{svg}");
}

#[test]
fn what_layers_became_is_said_in_chinese() {
    let known = |s: &str| {
        bae_ui::i18n::has_translation(s) || crate::i18n::all().iter().any(|(en, _)| *en == s)
    };
    let said = bae_interop_ai::Became::ALL.iter().map(|b| b.text());
    let missing: Vec<_> = said.filter(|s| !known(s)).collect();
    assert!(missing.is_empty(), "no Chinese for {missing:?}");
}
