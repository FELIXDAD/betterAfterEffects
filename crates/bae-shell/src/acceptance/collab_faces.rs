//! The others on a shared project as faces in the toolbar (#737): one circle
//! per person in their color with the first letter of their name, their
//! name and where they are for screen readers and on hover, a click goes
//! where they are; six people: four faces and "+2". Nothing while the
//! project is not shared or nobody else is on it.

use std::time::Instant;

use bae_ui::presence::{Collaborator, Collaborators};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use super::*;

/// Someone on `comp` at `time` with `selection` selected.
fn person(
    id: &str,
    name: &str,
    comp: &PrimPath,
    time: bae_model::Time,
    selection: &[PrimPath],
) -> Collaborator {
    Collaborator {
        id: id.to_owned(),
        name: name.to_owned(),
        author: None,
        color: egui::Color32::from_rgb(0xd9, 0x4f, 0xc4),
        selection: selection.to_vec(),
        open: vec![comp.clone()],
        playhead: Some((comp.clone(), time)),
        property: None,
        panel: None,
        editing: Vec::new(),
        elsewhere: None,
    }
}

/// The toolbar as it is with the project shared through a folder.
fn shared(h: &mut Ui, peers: usize) {
    let view = crate::collab::SyncView {
        place: crate::document::SharedPlace::Folder("/Volumes/NAS/Film.bae".into()),
        read_only: false,
        status: Some(bae_sync::ConnectionStatus {
            state: bae_sync::ConnectionState::Online {
                since: Instant::now(),
            },
            access: bae_sync::Access::Write,
            unsynced: false,
            branches_withheld: false,
            peers,
            generation: 0,
        }),
        last_error: None,
        not_written: 0,
        pending_download: false,
        too_large: false,
        history_too_large: false,
        presence_too_large: false,
    };
    let sync = h
        .state()
        .app
        .resources()
        .get::<crate::collab::SharedSync>()
        .cloned()
        .expect("the toolbar's sharing state");
    sync.set(Some(view));
    settle(h);
}

fn set_others(h: &mut Ui, people: Vec<Collaborator>) {
    h.state()
        .app
        .resources()
        .get::<Collaborators>()
        .expect("the collaborators")
        .set(people);
    settle(h);
}

/// Buttons whose accessible name starts with `name`.
fn faces_named(h: &Ui, name: &str) -> Vec<egui::Rect> {
    h.query_all_by_role(egui::accesskit::Role::Button)
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l == name || l.starts_with(&format!("{name} ")))
        })
        .map(|n| n.rect())
        .collect()
}

/// Buttons whose accessible name is `name`.
fn buttons(h: &Ui, name: &str) -> Vec<egui::Rect> {
    h.query_all_by_role(egui::accesskit::Role::Button)
        .filter(|n| n.accesskit_node().label().is_some_and(|l| l == name))
        .map(|n| n.rect())
        .collect()
}

/// A window wide enough for five faces next to the status.
fn wide() -> Ui {
    gui_sized(Gui::new(), egui::vec2(2400.0, 1000.0))
}

#[test]
fn the_others_show_as_faces_in_the_toolbar() {
    let mut h = wide();
    new_comp(&mut h);
    new_solid(&mut h);
    let comp = h.state().active_comp().expect("a comp");
    let layer = h.state().layers()[0].clone();
    let at = bae_model::Time(bae_model::Time::ONE_SECOND.0 * 2);
    let xiaolin = person("c-1", "小林", &comp, at, std::slice::from_ref(&layer));
    let alex = person("c-2", "alex", &comp, bae_model::Time(0), &[]);

    // Not shared: nobody's face, even with others known.
    set_others(&mut h, vec![xiaolin.clone(), alex.clone()]);
    assert!(faces_named(&h, "小林").is_empty(), "a face without sharing");

    // Shared, nobody else on it: none either.
    set_others(&mut h, Vec::new());
    shared(&mut h, 0);
    assert!(faces_named(&h, "小林").is_empty());

    // Two people: two faces with their first letters; screen readers hear
    // the name and where they are.
    set_others(&mut h, vec![xiaolin.clone(), alex.clone()]);
    shared(&mut h, 2);
    let face = faces_named(&h, "小林");
    assert_eq!(face.len(), 1, "no face for 小林");
    // The faces say how many: the status only "Online".
    assert!(find_text(&h, "Online").is_some());
    assert!(find_text(&h, "Online · 2 others").is_none());
    assert_eq!(faces_named(&h, "alex").len(), 1, "no face for alex");
    let place = h.state().name(&layer);
    assert!(
        h.query_all_by_role(egui::accesskit::Role::Button).any(|n| n
            .accesskit_node()
            .label()
            .is_some_and(|l| l.starts_with("小林 ") && l.ends_with(&place))),
        "the face does not say where 小林 is"
    );
    assert!(find_text(&h, "小").is_some(), "no 小 on the face");
    assert!(find_text(&h, "A").is_some(), "no A on alex's face");

    // A click goes where 小林 is: the comp at 2 s, the layer selected.
    h.state().session().lock().set_time(
        &bae_motion::query::comp_info(h.state().stage(), &comp).unwrap(),
        bae_model::Time(0),
    );
    h.state().session().lock().selected_layers.clear();
    click_at(&mut h, face[0].center());
    settle(&mut h);
    assert_eq!(h.state().now(), at, "the click did not go to 小林's time");
    assert_eq!(h.state().selected_layers(), [layer]);

    // Six people: four faces and "+2".
    let six: Vec<Collaborator> = (1..=6)
        .map(|i| {
            person(
                &format!("p-{i}"),
                &format!("P{i}"),
                &comp,
                bae_model::Time(0),
                &[],
            )
        })
        .collect();
    set_others(&mut h, six);
    shared(&mut h, 6);
    for i in 1..=4 {
        assert_eq!(
            faces_named(&h, &format!("P{i}")).len(),
            1,
            "no face for P{i}"
        );
    }
    assert!(faces_named(&h, "P5").is_empty() && faces_named(&h, "P6").is_empty());
    assert!(find_text(&h, "+2").is_some(), "no +2 for the two more");
}

/// Narrower windows: with room for a face next to "Online", the status
/// leaves the count to the faces (fewer of them, the rest in "+N"); without
/// room for one, no face and the status keeps the count. The tools keep
/// their place either way.
#[test]
fn faces_give_way_in_a_narrow_window() {
    for (width, faces) in [(1440.0, true), (1300.0, false)] {
        let mut h = gui_sized(Gui::new(), egui::vec2(width, 900.0));
        new_comp(&mut h);
        let comp = h.state().active_comp().expect("a comp");
        let tools = |h: &Ui| {
            h.query_all_by_role(egui::accesskit::Role::RadioButton)
                .count()
        };
        let tools_before = tools(&h);
        let six: Vec<Collaborator> = (1..=6)
            .map(|i| {
                person(
                    &format!("p-{i}"),
                    &format!("P{i}"),
                    &comp,
                    bae_model::Time(0),
                    &[],
                )
            })
            .collect();
        set_others(&mut h, six);
        shared(&mut h, 6);
        let shown = (1..=6)
            .filter(|i| !faces_named(&h, &format!("P{i}")).is_empty())
            .count();
        let more = (1..=6).find(|n| find_text(&h, &format!("+{n}")).is_some());
        if faces {
            assert!(shown >= 1, "no face at {width} pt");
            assert_eq!(shown + more.unwrap_or(0), 6, "faces and +N at {width} pt");
            assert!(
                find_text(&h, "Online").is_some(),
                "no short status at {width} pt"
            );
            assert!(find_text(&h, "Online · 6 others").is_none());
        } else {
            assert_eq!((shown, more), (0, None), "faces at {width} pt");
            assert!(
                find_text(&h, "Online · 6 others").is_some(),
                "the status lost the count at {width} pt"
            );
        }
        assert_eq!(tools(&h), tools_before, "the faces took the tools' place");
    }
}

/// Window ▸ Collaborators: a row's Follow button goes where they are and
/// keeps the view on theirs ("Following", a frame and a bar in the viewer);
/// it stops on a second click, on the bar, on Esc, or when the user moves
/// the time themselves. A face in the toolbar follows too; the name alone
/// goes there once.
#[test]
fn follow_keeps_the_view_on_them_until_the_user_moves() {
    let mut h = wide();
    new_comp(&mut h);
    new_solid(&mut h);
    let comp = h.state().active_comp().expect("a comp");
    let layer = h.state().layers()[0].clone();
    let info = bae_motion::query::comp_info(h.state().stage(), &comp).unwrap();
    let sec = |s: i64| bae_model::Time(bae_model::Time::ONE_SECOND.0 * s);
    let at = |s: i64| person("c-1", "小林", &comp, sec(s), std::slice::from_ref(&layer));
    set_others(&mut h, vec![at(2)]);
    shared(&mut h, 1);
    assert!(h.state_mut().menu("shell.window.collaborators"));
    settle(&mut h);
    to_front(&mut h, "collaborators");
    settle(&mut h);
    let following = |h: &Ui| {
        h.state()
            .app
            .resources()
            .get::<Collaborators>()
            .unwrap()
            .following()
    };
    let bar = "Following 小林 · Press Esc or click here to stop";

    // Follow: there at once, the button says so, the viewer too.
    h.state().session().lock().selected_layers.clear();
    settle(&mut h);
    let button = buttons(&h, "Follow 小林");
    assert_eq!(button.len(), 1, "no Follow button");
    click_at(&mut h, button[0].center());
    settle(&mut h);
    assert_eq!(following(&h).as_deref(), Some("c-1"));
    assert_eq!(h.state().now(), sec(2));
    assert_eq!(h.state().selected_layers(), std::slice::from_ref(&layer));
    assert_eq!(buttons(&h, "Following 小林").len(), 1);
    assert!(find_text(&h, bar).is_some(), "no bar in the viewer");
    // Her time moves: so does the view.
    set_others(&mut h, vec![at(3)]);
    assert_eq!(h.state().now(), sec(3));
    // The button again: stops.
    let button = buttons(&h, "Following 小林");
    click_at(&mut h, button[0].center());
    settle(&mut h);
    assert_eq!(following(&h), None);
    assert!(find_text(&h, bar).is_none());
    set_others(&mut h, vec![at(4)]);
    assert_eq!(h.state().now(), sec(3), "still following");

    // The user's own move stops it.
    let button = buttons(&h, "Follow 小林");
    click_at(&mut h, button[0].center());
    settle(&mut h);
    assert_eq!(h.state().now(), sec(4));
    h.state().session().lock().set_time(&info, sec(1));
    settle(&mut h);
    assert_eq!(following(&h), None, "the user's move did not stop it");
    set_others(&mut h, vec![at(5)]);
    assert_eq!(h.state().now(), sec(1));

    // A face in the toolbar follows; Esc stops.
    let face = faces_named(&h, "小林");
    click_at(&mut h, face[0].center());
    settle(&mut h);
    assert_eq!(following(&h).as_deref(), Some("c-1"));
    assert_eq!(h.state().now(), sec(5));
    key(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    settle(&mut h);
    assert_eq!(following(&h), None, "Esc did not stop it");

    // The bar in the viewer stops it too.
    click_at(&mut h, face[0].center());
    settle(&mut h);
    let stop = find_text(&h, bar).expect("the bar");
    click_at(&mut h, stop.center());
    settle(&mut h);
    assert_eq!(following(&h), None, "the bar did not stop it");

    // The name alone goes there once.
    set_others(&mut h, vec![at(6)]);
    let row = faces_named(&h, "小林")
        .into_iter()
        .find(|r| r.width() > 100.0)
        .expect("the row");
    click_at(&mut h, egui::pos2(row.left() + 30.0, row.center().y));
    settle(&mut h);
    assert_eq!(h.state().now(), sec(6));
    assert_eq!(following(&h), None);

    // From one to another: the view goes on with the second.
    let other = |s: i64| person("c-2", "阿丽", &comp, sec(s), &[]);
    set_others(&mut h, vec![at(6), other(2)]);
    for (name, id, time) in [("小林", "c-1", 6), ("阿丽", "c-2", 2)] {
        let face = faces_named(&h, name);
        click_at(&mut h, face[0].center());
        settle(&mut h);
        assert_eq!(following(&h).as_deref(), Some(id), "{name}");
        assert_eq!(h.state().now(), sec(time), "{name}");
    }
    set_others(&mut h, vec![at(6), other(4)]);
    assert_eq!(h.state().now(), sec(4));
}
