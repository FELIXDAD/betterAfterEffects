//! The Lumetri Color panel on clips of the sequence.

use bae_motion::effect::effects_of;
use bae_ui_panels::table::{Is, Side, Step};

use super::*;
use crate::lumetri::{self, Lumetri, PANEL};

#[test]
fn its_controls_are_parameters_of_the_effect() {
    assert_eq!(lumetri::wrong(), Vec::<String>::new());
}

#[test]
fn a_clip_is_graded() {
    let mut b = Bench::with_effects();
    b.film(0.0, 2.0);
    b.film(2.0, 4.0);
    b.plain();
    b.session.lock().go_to(s(1.0));
    let mut panel = Lumetri::new(b.session.clone());
    let window = windows::table(PANEL);
    let part = |id: &str| window.part(id).unwrap_or_else(|| panic!("{id}"));
    let mut tell = |b: &mut Bench, id: &str, value: Option<(Said, Step)>| -> Is {
        let mut requests = PanelRequests::default();
        let mut cx = PanelContext::new(
            &b.id,
            "Lumetri Color",
            &b.stage,
            &b.author,
            &b.resources,
            &mut requests,
        );
        if let Some((value, step)) = value {
            panel.set(&mut cx, part(id), value, step);
        }
        let is = panel.is(&cx, part(id));
        b.apply(requests);
        b.session.lock().sync(&b.stage);
        is
    };
    let number = |n: f64| Said::Number(n);
    // Nothing is selected: as it is at first, and gray.
    assert_eq!(
        tell(&mut b, "vignette_feather", None),
        Is::Idle(Some(number(50.0)))
    );
    b.click(at("V1", 1.0));
    assert_eq!(tell(&mut b, "exposure", None), Is::Now(number(0.0)));
    assert_eq!(tell(&mut b, "clear_effect", None), Is::Idle(None));

    // Dragged: the clip gets the effect with the first value, and all of it is one step to undo.
    let clips: Vec<PrimPath> = {
        let t = b.timeline();
        t.tracks[0].clips().iter().map(|c| c.path.clone()).collect()
    };
    for n in [0.5, 0.8, 1.1] {
        tell(&mut b, "exposure", Some((number(n), Step::Going)));
        assert_eq!(effects_of(&b.stage, &clips[0]).len(), 1, "{n}");
    }
    tell(&mut b, "exposure", Some((number(1.2), Step::Done)));
    assert_eq!(tell(&mut b, "exposure", None), Is::Now(number(1.2)));
    assert!(effects_of(&b.stage, &clips[1]).is_empty());
    let exposure = |b: &Bench, clip: &PrimPath| {
        let effect = effects_of(&b.stage, clip).into_iter().next()?;
        b.stage.prim(&effect)?.value("param:0011")?.as_f64()
    };
    assert_eq!(exposure(&b, &clips[0]), Some(1.2));
    assert!(b.stage.undo(&b.author).is_some());
    assert!(effects_of(&b.stage, &clips[0]).is_empty());
    assert!(b.stage.redo(&b.author).is_some());

    // Two at once: the other one gets it too.
    b.session.lock().select(&clips[1], true, false);
    assert_eq!(tell(&mut b, "exposure", None), Is::Mixed);
    assert_eq!(tell(&mut b, "contrast", None), Is::Now(number(0.0)));
    tell(&mut b, "contrast", Some((number(20.0), Step::Done)));
    assert_eq!(tell(&mut b, "contrast", None), Is::Now(number(20.0)));
    assert_eq!(effects_of(&b.stage, &clips[1]).len(), 1);
    // Switched off, back to what it was at first, and away.
    tell(&mut b, "basic", Some((Said::On(false), Step::Done)));
    assert_eq!(tell(&mut b, "basic", None), Is::Now(Said::On(false)));
    tell(&mut b, "clear_effect", Some((Said::On(true), Step::Done)));
    assert!(clips.iter().all(|c| effects_of(&b.stage, c).is_empty()));
}

/// Every wheel and curve can be drawn, with and without a clip.
#[test]
fn it_can_be_drawn() {
    let mut b = Bench::new();
    b.film(0.0, 2.0);
    b.plain();
    let mut panel = Lumetri::new(b.session.clone());
    let window = windows::table(PANEL);
    for select in [false, true] {
        if select {
            b.click(at("V1", 1.0));
        }
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(420.0, 2400.0))),
            ..Default::default()
        };
        let mut requests = PanelRequests::default();
        let ctx = b.ctx.clone();
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = PanelContext::new(
                &b.id,
                "Lumetri Color",
                &b.stage,
                &b.author,
                &b.resources,
                &mut requests,
            );
            egui::CentralPanel::default().show(ui, |ui| {
                for id in [
                    "tint_wheels",
                    "rgb_curves",
                    "hue_sat",
                    "color_wheels",
                    "key_ranges",
                    "white_balance",
                    "key_colors",
                ] {
                    let part = window.part(id).unwrap();
                    assert!(panel.own(ui, &mut cx, part), "{id}");
                }
                bae_ui_panels::table::show(ui, &mut cx, window, &mut panel);
            });
        });
        output.textures_delta.clear();
        assert!(requests.invocations.is_empty());
    }
}

/// A file somebody chose.
struct Chosen(std::path::PathBuf);

impl bae_ui::files::FilePicker for Chosen {
    fn open(&self, _: &bae_ui::files::OpenRequest) -> Vec<std::path::PathBuf> {
        vec![self.0.clone()]
    }
}

/// A table from a file goes into the project, is switched off and on again, and a clip without
/// the effect gets it with the table.
#[test]
fn a_table_from_a_file() {
    let folder = std::env::temp_dir().join(format!("bae-lumetri-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Warm.cube");
    let corners = (0..8).map(|i| [i & 1, i >> 1 & 1, i >> 2 & 1]);
    let lines = corners.map(|[r, g, b]| format!("{r} {g} {}\n", f64::from(b) * 0.5));
    let table = format!("LUT_3D_SIZE 2\n{}", lines.collect::<String>());
    std::fs::write(&file, table).unwrap();

    let mut b = Bench::with_effects();
    b.film(0.0, 2.0);
    b.plain();
    b.resources
        .insert(bae_ui::files::SharedFilePicker::new(Chosen(file)));
    b.click(at("V1", 1.0));
    let mut panel = Lumetri::new(b.session.clone());
    let part = windows::table(PANEL).part("look").unwrap();
    let mut tell = |b: &mut Bench, value: Option<&str>| -> (Is, Vec<String>) {
        let mut requests = PanelRequests::default();
        let mut cx = PanelContext::new(
            &b.id,
            "Lumetri Color",
            &b.stage,
            &b.author,
            &b.resources,
            &mut requests,
        );
        if let Some(value) = value {
            panel.set(&mut cx, part, Said::Text(value.to_owned()), Step::Done);
        }
        b.apply(requests);
        let mut nothing = PanelRequests::default();
        let cx = PanelContext::new(
            &b.id,
            "Lumetri Color",
            &b.stage,
            &b.author,
            &b.resources,
            &mut nothing,
        );
        let all = panel.choices(&cx, part).unwrap();
        let names = all.into_iter().map(|(_, name)| name).collect();
        (panel.is(&cx, part), names)
    };
    let is = |id: &str| Is::Now(Said::Text(id.to_owned()));
    assert_eq!(
        tell(&mut b, None),
        (is("none"), names(&["None", "Browse..."]))
    );
    let all = names(&["None", "Warm.cube", "Browse..."]);
    assert_eq!(tell(&mut b, Some("browse")), (is("custom"), all.clone()));
    assert_eq!(tell(&mut b, Some("none")), (is("none"), all.clone()));
    assert_eq!(tell(&mut b, Some("custom")), (is("custom"), all));
    std::fs::remove_dir_all(&folder).unwrap();
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|name| (*name).to_owned()).collect()
}
