//! What Properties says of clips, and does to them.

use bae_model::Value as Of;
use bae_ui_panels::table::{Is, Side as _, Step};

use super::*;
use crate::properties::{PANEL, Properties};

struct Look {
    b: Bench,
    panel: Properties,
}

impl Look {
    fn new() -> Self {
        let mut b = Bench::new();
        b.film(0.0, 8.0);
        b.film(8.0, 16.0);
        b.plain();
        let panel = Properties::new(b.session.clone());
        Look { b, panel }
    }

    /// Does something with a control, then what comes of it, and says what it says.
    fn tell(&mut self, id: &str, value: Option<(Said, Step)>) -> Is {
        let part = windows::table(PANEL).part(id);
        let part = part.unwrap_or_else(|| panic!("{id}"));
        let Look { b, panel } = self;
        let mut done = PanelRequests::default();
        let mut cx = PanelContext::new(
            &b.id,
            "Properties",
            &b.stage,
            &b.author,
            &b.resources,
            &mut done,
        );
        if let Some((value, step)) = value {
            panel.set(&mut cx, part, value, step);
        }
        b.apply(done);
        b.session.lock().sync(&b.stage);
        let mut nothing = PanelRequests::default();
        let cx = PanelContext::new(
            &b.id,
            "Properties",
            &b.stage,
            &b.author,
            &b.resources,
            &mut nothing,
        );
        panel.is(&cx, part)
    }

    fn set(&mut self, id: &str, value: f64) -> Is {
        self.tell(id, Some((Said::Number(value), Step::Done)))
    }

    fn select(&mut self, i: usize, more: bool) -> [PrimPath; 2] {
        let t = self.b.timeline();
        let own = |k: TrackKind| {
            let mut all = t.tracks.iter().filter(|t| t.info.kind == k);
            all.next().unwrap().clips()[i].path.clone()
        };
        let clip = own(TrackKind::Video);
        self.b.session.lock().select(&clip, more, false);
        [clip, own(TrackKind::Audio)]
    }

    fn value(&self, clip: &PrimPath, attr: &str) -> Option<Of> {
        self.b.stage.prim(clip)?.value(attr).cloned()
    }
}

fn number(n: f64) -> Is {
    Is::Now(Said::Number(n))
}

#[test]
fn a_clip_is_in_properties() {
    let mut l = Look::new();
    assert_eq!(l.tell("x", None), Is::NotDone);
    let [film, sound] = l.select(0, false);
    // (What nobody said: in the middle, as large as it is.)
    for (id, wanted) in [
        ("x", 960.0),
        ("y", 540.0),
        ("scale", 100.0),
        ("volume", 0.0),
    ] {
        assert_eq!(l.tell(id, None), number(wanted), "{id}");
    }
    assert_eq!(l.tell("uniform", None), Is::Now(Said::On(true)));
    assert_eq!(l.tell("align_left", None), Is::Now(Said::On(false)));
    assert_eq!(l.tell("size", None), Is::NotDone);

    l.set("scale", 50.0);
    assert_eq!(l.tell("scale_width", None), number(50.0));
    l.tell("uniform", Some((Said::On(false), Step::Done)));
    l.set("scale", 80.0);
    let scale = l.value(&film, "transform:scale");
    assert_eq!(scale, Some(Of::Vec2([50.0, 80.0])));
    l.set("crop_left", 25.0);
    assert_eq!(l.value(&film, "crop:left"), Some(Of::Float(25.0)));
    l.set("volume", -6.0);
    assert_eq!(l.value(&sound, "audio:level"), Some(Of::Float(-6.0)));
    assert_eq!(l.set("volume", -96.0), number(-96.0));
    let silent = l.value(&sound, "audio:level");
    assert_eq!(silent, Some(Of::Float(f64::NEG_INFINITY)));

    // While it is dragged it is only seen.
    let going = l.tell("x", Some((Said::Number(1000.0), Step::Going)));
    assert_eq!(going, number(1000.0));
    assert_eq!(l.value(&film, "transform:position"), None);
    assert!(l.b.session.lock().scrub.is_some());
    let back = l.tell("x", Some((Said::Number(960.0), Step::Back)));
    assert_eq!(back, number(960.0));
    assert!(l.b.session.lock().scrub.is_none());
}

/// What not all of them have in common is not said; what is set is set for all.
#[test]
fn several_clips_are_in_properties() {
    let mut l = Look::new();
    let [first, _] = l.select(0, false);
    l.set("rotation", 45.0);
    let [second, _] = l.select(1, true);
    assert_eq!(l.tell("rotation", None), Is::Mixed);
    assert_eq!(l.tell("opacity", None), number(100.0));
    l.b.said.clear();
    assert_eq!(l.set("opacity", 70.0), number(70.0));
    assert_eq!(l.b.said, ["attr.set_many"]);
    for clip in [&first, &second] {
        let is = l.value(clip, "transform:opacity");
        assert_eq!(is, Some(Of::Float(70.0)));
    }
    assert_eq!(l.value(&second, "transform:rotation"), None);
}

/// Essential Sound: a kind, the switches of that kind, and what goes with them.
#[test]
fn a_sound_is_of_a_kind() {
    use crate::essential::{Essential, PANEL};
    use bae_motion::effect::effects_of;

    let mut b = Bench::with_effects();
    b.film(0.0, 8.0);
    b.plain();
    let mut panel = Essential::new(b.session.clone());
    let sound = {
        let t = b.timeline();
        let mut all = t.tracks.iter().filter(|t| t.info.kind == TrackKind::Audio);
        all.next().unwrap().clips()[0].path.clone()
    };
    let mut tell = |b: &mut Bench, id: &str, value: Option<Said>, press: bool| -> Is {
        let part = windows::table(PANEL).part(id);
        let part = part.unwrap_or_else(|| panic!("{id}"));
        let mut done = PanelRequests::default();
        let mut cx = PanelContext::new(
            &b.id,
            "Essential Sound",
            &b.stage,
            &b.author,
            &b.resources,
            &mut done,
        );
        if let Some(value) = value {
            panel.set(&mut cx, part, value, Step::Done);
        }
        if press {
            panel.press(&mut cx, part);
        }
        b.apply(done);
        b.session.lock().sync(&b.stage);
        let mut nothing = PanelRequests::default();
        let cx = PanelContext::new(
            &b.id,
            "Essential Sound",
            &b.stage,
            &b.author,
            &b.resources,
            &mut nothing,
        );
        panel.is(&cx, part)
    };
    let text = |v: &str| Is::Now(Said::Text(v.to_owned()));
    assert_eq!(tell(&mut b, "kind", None, false), text("nothing"));
    b.session.lock().select(&sound, false, false);
    assert_eq!(tell(&mut b, "kind", None, false), text("none"));
    tell(&mut b, "dialogue", None, true);
    assert_eq!(tell(&mut b, "kind", None, false), text("dialogue"));

    let on = Is::Now(Said::On(true));
    assert_eq!(tell(&mut b, "rumble", Some(Said::On(true)), false), on);
    assert_eq!(tell(&mut b, "rumble_by", None, false), number(5.0));
    let more = tell(&mut b, "rumble_by", Some(Said::Number(8.0)), false);
    assert_eq!(more, number(8.0));
    assert_eq!(tell(&mut b, "eq", Some(Said::On(true)), false), on);
    assert_eq!(tell(&mut b, "eq_preset", None, false), text("podcast"));
    let radio = Some(Said::Text("radio".to_owned()));
    assert_eq!(tell(&mut b, "eq_preset", radio, false), text("radio"));
    assert_eq!(effects_of(&b.stage, &sound).len(), 2);
    let off = tell(&mut b, "rumble", Some(Said::On(false)), false);
    assert_eq!(off, Is::Now(Said::On(false)));
    assert_eq!(effects_of(&b.stage, &sound).len(), 1);
    assert_eq!(
        tell(&mut b, "volume", Some(Said::Number(-12.0)), false),
        number(-12.0)
    );
    assert_eq!(tell(&mut b, "mute", Some(Said::On(true)), false), on);
    tell(&mut b, "clear_kind", None, true);
    assert_eq!(tell(&mut b, "kind", None, false), text("none"));
}
