//! Edit ▸ Paste of what other programs copied.

use std::sync::{Arc, Mutex};

use super::*;
use crate::actions::ids;
use crate::artwork::Source;

/// What another program copied: its number and, for artwork, the PDF.
#[derive(Default)]
struct Fake(Mutex<(u64, Option<Vec<u8>>)>);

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
        None
    }
    fn pdf(&self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().1.clone()
    }
    fn text(&self) -> Option<String> {
        None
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

/// Edit ▸ Paste pastes whatever was copied last: artwork of another program (a layer for
/// each object, above the selected layer, selected, one undo step) or BAE's own layers.
#[test]
fn paste_takes_what_was_copied_last() {
    let mut h = Harness::new();
    let (comp, solid, shape) = h.comp_with_layers();
    let mut tl = TimelinePanel::default();
    let clip = Arc::new(Fake::default());
    h.session().lock().artwork.source = Some(clip.clone());
    let run = |h: &mut Harness, tl: &mut TimelinePanel, id: &str| {
        let r = h.action(tl, Invocation::new(id));
        h.apply(r);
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
    // What cannot be read leaves BAE's own copy to paste.
    clip.copy(Some(b"no PDF".to_vec()));
    assert_eq!(run(&mut h, &mut tl, ids::PASTE).len(), 7);
}
