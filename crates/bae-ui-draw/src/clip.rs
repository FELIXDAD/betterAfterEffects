//! Edit ▸ Cut, Copy and the ways to paste: what is copied stays in the program, for all documents of
//! the project, and is on the system's clipboard as Illustrator has it, for that and for BAE. What
//! another program copied last is pasted instead: artwork, an SVG, a text.
// Covers in part: `ai:menu/cut`, `ai:menu/copy`: whole paths where only some anchors are selected

use std::path::Path;
use std::sync::Arc;

use bae_draw::commands::{Copied, copied, new_name};
use bae_model::PrimPath;
use bae_ui::files::ProjectFile;
use bae_ui::{Invocation, PanelContext};
use bae_vector::kurbo::Rect;
use serde_json::json;

use crate::canvas::sources::CanvasSources;
use crate::i18n::tr;
use crate::open::{self, aside};
use crate::state::{self, DrawState};

pub const CUT: &str = "edit.cut";
pub const COPY: &str = "edit.copy";
pub const PASTE: &str = "edit.paste";
const FRONT: &str = "draw.paste_front";
const BACK: &str = "draw.paste_back";
const IN_PLACE: &str = "draw.paste_in_place";
// Covers in part: `ai:menu/pasteInAllArtboard`: not compared in a window yet
const ALL_BOARDS: &str = "draw.paste_all_artboards";
// Covers in part: `ai:menu/pasteWithoutFormatting`: objects are pasted as they are, not while a text is typed
const PLAIN: &str = "draw.paste_plain";

pub const ACTIONS: &[&str] = &[CUT, COPY, PASTE, FRONT, BACK, IN_PLACE, ALL_BOARDS, PLAIN];

/// What was copied, topmost first, and what it covered.
#[derive(Clone, Debug, Default)]
pub struct Clipboard {
    art: Arc<[Copied]>,
    area: Option<Rect>,
}

impl Clipboard {
    pub fn is_empty(&self) -> bool {
        self.art.is_empty()
    }
}

/// Whether something was copied, here or elsewhere: what the latter is, is asked when it is pasted.
pub fn can_paste(state: &DrawState) -> bool {
    let (_, now, own) = state.outside.state();
    !state.clipboard.is_empty() || now.is_some() && now != own
}

/// `false`: it is none of [`ACTIONS`].
pub fn act(id: &str, cx: &mut PanelContext<'_>) -> bool {
    if !ACTIONS.contains(&id) {
        return false;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let selection = state.selection(cx.stage);
    match id {
        CUT | COPY => {
            if selection.is_empty() {
                return true;
            }
            let (art, area) = copied(cx.stage, &selection);
            state.clipboard = Clipboard {
                art: art.into(),
                area,
            };
            state.outside.copied_here();
            offer(cx, &mut state, &selection);
            if id == CUT {
                state.select(Vec::new());
                cx.invoke_with("art.delete", json!({"objects": selection}));
            }
        }
        _ => paste(id, cx, &mut state, &selection),
    }
    true
}

fn paste(id: &str, cx: &mut PanelContext<'_>, state: &mut DrawState, selection: &[PrimPath]) {
    let Some(drawing) = state.drawing(cx.stage) else {
        return;
    };
    if from_outside(cx, state, &drawing) {
        return;
    }
    let Clipboard { art, area } = state.clipboard.clone();
    let Some(layer) = state.layer(cx.stage).filter(|_| !art.is_empty()) else {
        return;
    };
    let mut params = json!({"within": layer, "art": *art});
    if id == ALL_BOARDS {
        return on_all(cx, state, &drawing, &params, art.len());
    }
    match id {
        // In the middle of what is seen.
        PASTE | PLAIN => {
            let look = state.looks.get(&drawing).map(|l| l.middle);
            if let (Some([x, y]), Some(area)) = (look, area) {
                let from = area.center();
                params["move"] = json!([x - from.x, y - from.y]);
            }
        }
        // Where it was, before or behind what is selected.
        FRONT | BACK => {
            let ordered = bae_draw::commands::in_order(cx.stage, selection.to_vec());
            let by = match id {
                FRONT => ordered.first(),
                _ => ordered.last(),
            };
            let within = by.and_then(PrimPath::parent);
            match (by, within) {
                (Some(by), Some(within)) => {
                    let all = bae_draw::query::artwork(cx.stage, &within);
                    let at = all.iter().position(|p| p == by).unwrap_or(0);
                    params["within"] = json!(within);
                    // (Behind it is before the next one.)
                    let at = if id == FRONT { at } else { at + 1 };
                    match all.get(at) {
                        Some(next) => params["above"] = json!(next),
                        None => params["back"] = true.into(),
                    }
                }
                _ => params["back"] = (id == BACK).into(),
            }
        }
        _ => {}
    }
    let names: Vec<String> = art.iter().map(|_| new_name("art")).collect();
    params["prims"] = json!(names);
    state.select_after(cx.stage, names);
    cx.invoke_with("art.paste", params);
}

/// Puts what was just copied on the system's clipboard, for other programs, as soon as it is made.
fn offer(cx: &PanelContext<'_>, state: &mut DrawState, objects: &[PrimPath]) {
    let (Some(offer), Some(drawing)) = (state.outside.to_offer(), state.drawing(cx.stage)) else {
        return;
    };
    let stage = cx.stage.reading_copy();
    let project = cx.resources.get::<ProjectFile>().cloned();
    let objects = objects.to_vec();
    aside(cx.resources, "copy artwork", move |_| {
        if offer.is_over() {
            return Ok(());
        }
        let sources = CanvasSources::new(project.unwrap_or_default());
        match bae_interop_ai::copy_of(&stage, &drawing, &objects, &sources) {
            Ok(data) => {
                let there = offer.put(data);
                tracing::info!(
                    "copied {} objects for other programs: {there}",
                    objects.len()
                );
            }
            Err(why) => tracing::warn!("nothing for other programs on the clipboard: {why}"),
        }
        Ok(())
    });
}

/// Pastes what another program copied, if that was the last copy: into the middle of what is seen.
fn from_outside(cx: &mut PanelContext<'_>, state: &mut DrawState, drawing: &PrimPath) -> bool {
    let look = state.looks.get(drawing).map(|l| l.middle);
    let middle = look.or_else(|| {
        let board = state.board(cx.stage)?;
        let info = bae_draw::query::artboard_info(cx.stage, &board)?;
        Some([0, 1].map(|i| info.origin[i] + info.size[i] / 2.0))
    });
    let middle = middle.unwrap_or_default();
    let project = cx.resources.get::<ProjectFile>().and_then(ProjectFile::get);
    let done = Invocation::with_params(open::PUT, json!({ "middle": middle }));
    let folder = open::folder(project.as_deref(), Path::new("Pasted"));
    if let Some(copy) = state.outside.last() {
        aside(cx.resources, "paste artwork", move |actions| {
            let native = copy.native();
            let read = bae_interop_ai::copied_drawing(native.as_deref(), || copy.pdf());
            let read = read.map_err(|why| tr(NOT_READ).replace("{why}", &why))?;
            open::give(actions, read, &folder, done);
            Ok(())
        });
        return true;
    }
    let Some(text) = state.outside.last_text() else {
        return false;
    };
    if bae_interop_ai::sniff(text.as_bytes()) == bae_interop_ai::FileKind::Svg {
        aside(cx.resources, "paste artwork", move |actions| {
            let read = bae_interop_ai::read_bytes("SVG", text.as_bytes());
            let doc = read.map_err(|why| tr(NOT_READ).replace("{why}", &why.to_string()))?;
            open::give(actions, bae_interop_ai::drawing_of(&doc), &folder, done);
            Ok(())
        });
        return true;
    }
    let Some(layer) = state.layer(cx.stage) else {
        return true;
    };
    let mut source = crate::canvas::letters::first_style();
    source.text = text.replace("\r\n", "\r").replace('\n', "\r");
    let name = new_name("art");
    let new = json!({
        "within": layer,
        "in_drawing": true,
        "prims": [name],
        "objects": [{ "kind": "text", "at": middle, "source": source }],
    });
    state.select_after(cx.stage, vec![name]);
    cx.invoke_with("art.create", new);
    true
}

const NOT_READ: &str = "What was copied could not be pasted: {why}";

pub const ZH: &[(&str, &str)] = &[(NOT_READ, "复制的内容粘贴不进来：{why}")];

/// Onto each artboard, where it was on the one in use.
fn on_all(
    cx: &mut PanelContext<'_>,
    state: &mut DrawState,
    drawing: &PrimPath,
    params: &serde_json::Value,
    count: usize,
) {
    let stage = cx.stage;
    let info = |board: &PrimPath| bae_draw::query::artboard_info(stage, board);
    let Some(from) = state.board(stage).as_ref().and_then(info) else {
        return;
    };
    let boards = bae_draw::query::artboards(stage, drawing).into_iter();
    let mut names = Vec::new();
    let mut all = Vec::new();
    for board in boards.filter_map(|board| info(&board)) {
        let own: Vec<String> = (0..count).map(|_| new_name("art")).collect();
        let mut params = params.clone();
        params["move"] = json!([0, 1].map(|i| board.origin[i] - from.origin[i]));
        params["prims"] = json!(own);
        names.extend(own);
        all.push(("art.paste", params));
    }
    state.select_after(stage, names);
    crate::edits::as_one(cx, all);
}

#[cfg(test)]
mod tests {
    use bae_draw::query;
    use bae_model::Value;

    use super::*;
    use crate::testing::{Desk, rectangle};

    fn names(desk: &Desk) -> String {
        let layer = query::layers(&desk.stage, &desk.drawing).remove(0);
        let all = query::artwork(&desk.stage, &layer);
        let name = |p: &PrimPath| desk.stage.prim(p).unwrap().display_name();
        all.iter().map(name).collect::<Vec<_>>().join(" ")
    }

    fn left(desk: &Desk, path: &PrimPath) -> [f64; 2] {
        let to = bae_draw::place::in_drawing(&desk.stage, &path.parent().unwrap());
        let is = bae_draw::place::bounds(&desk.stage, path, to).unwrap();
        [is.x0, is.y0]
    }

    #[test]
    fn what_is_copied_is_pasted() {
        let one = |name: &str, x: f64| bae_draw::NewArt {
            name: Some(name.into()),
            ..rectangle(
                [x, 100.0, 40.0, 40.0],
                &[("transform:opacity", Value::Float(50.0))],
            )
        };
        let mut desk = Desk::new(vec![one("A", 100.0), one("B", 200.0), one("C", 300.0)]);
        let act = |desk: &mut Desk, id: &str| {
            desk.go(|cx| assert!(super::act(id, cx)));
        };
        let now = |desk: &Desk| desk.state.lock().selection(&desk.stage);
        let a = desk.objects[0].clone();
        desk.state.lock().select(vec![a.clone()]);
        act(&mut desk, COPY);
        // Before and behind B.
        desk.state.lock().select(vec![desk.objects[1].clone()]);
        act(&mut desk, FRONT);
        assert_eq!(names(&desk), "A A B C");
        let new = now(&desk);
        assert_eq!((new.len(), left(&desk, &new[0])), (1, [100.0, 100.0]));
        assert_ne!(new[0], a);
        let opacity = desk
            .stage
            .prim(&new[0])
            .unwrap()
            .value("transform:opacity")
            .cloned();
        assert_eq!(opacity, Some(Value::Float(50.0)));
        desk.state.lock().select(vec![desk.objects[1].clone()]);
        act(&mut desk, BACK);
        assert_eq!(names(&desk), "A A B A C");
        desk.undo();
        desk.undo();
        assert_eq!(names(&desk), "A B C");
        // Into the middle of what is seen; what was cut is still there to be pasted, often.
        let look = bae_ui_panels::view::Look {
            zoom: 1.0,
            middle: [500.0, 500.0],
            turned: 0.0,
        };
        let drawing = desk.drawing.clone();
        desk.state.lock().looks.insert(drawing, look);
        desk.state.lock().select(desk.objects[..2].to_vec());
        act(&mut desk, CUT);
        assert_eq!((names(&desk).as_str(), now(&desk).len()), ("C", 0));
        act(&mut desk, PASTE);
        assert_eq!(names(&desk), "A B C");
        // (Both are 140 wide and 40 high.)
        let new = now(&desk);
        assert_eq!(left(&desk, &new[0]), [430.0, 480.0]);
        assert_eq!(left(&desk, &new[1]), [530.0, 480.0]);
        act(&mut desk, IN_PLACE);
        assert_eq!(names(&desk), "A B A B C");
        assert_eq!(left(&desk, &now(&desk)[0]), [100.0, 100.0]);
        // On each artboard it is where it is on the one in use.
        let drawing = desk.drawing.clone();
        let one = query::artboards(&desk.stage, &drawing).remove(0);
        let from = query::artboard_info(&desk.stage, &one).unwrap().origin;
        let new = json!({"drawing": drawing, "name": "Two", "size": [400, 300],
            "origin": [from[0] + 2000.0, from[1] + 30.0]});
        desk.go(|cx| cx.invoke_with("artboard.create", new));
        desk.state.lock().choose_board(one);
        act(&mut desk, ALL_BOARDS);
        let new = now(&desk);
        assert_eq!(new.len(), 4);
        let mut all: Vec<[f64; 2]> = new.iter().map(|p| left(&desk, p)).collect();
        all.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let wanted = [
            [100.0, 100.0],
            [200.0, 100.0],
            [2100.0, 130.0],
            [2200.0, 130.0],
        ];
        assert_eq!(all, wanted);
        desk.undo();
        assert_eq!(names(&desk), "A B A B C", "one step");
    }

    /// What another program copied.
    struct Elsewhere(&'static str);

    impl bae_ui_artwork::Source for Elsewhere {
        fn sequence(&self) -> Option<u64> {
            Some(7)
        }
        fn glance(&self) -> (Option<u64>, bool) {
            (Some(7), false)
        }
        fn native(&self) -> Option<Vec<u8>> {
            None
        }
        fn pdf(&self) -> Option<Vec<u8>> {
            None
        }
        fn text(&self) -> Option<String> {
            Some(self.0.to_owned())
        }
    }

    #[test]
    fn a_text_from_another_program_is_a_text() {
        let mut desk = Desk::new(vec![rectangle([100.0, 100.0, 40.0, 40.0], &[])]);
        assert!(!can_paste(&desk.state.lock()));
        desk.state.lock().outside.source = Some(Arc::new(Elsewhere("One\r\nTwo")));
        assert!(can_paste(&desk.state.lock()));
        desk.go(|cx| assert!(super::act(PASTE, cx)));
        let new = desk.state.lock().selection(&desk.stage);
        let text = desk.stage.prim(&new[0]).unwrap();
        let source = text.value("text:source").cloned();
        let Some(Value::TextDocument(source)) = source else {
            panic!("{source:?}")
        };
        assert_eq!(source.text, "One\rTwo");
        // What is copied here after that counts.
        desk.state.lock().select(vec![desk.objects[0].clone()]);
        desk.go(|cx| assert!(super::act(COPY, cx)));
        desk.go(|cx| assert!(super::act(PASTE, cx)));
        let new = desk.state.lock().selection(&desk.stage);
        assert!(
            desk.stage
                .prim(&new[0])
                .unwrap()
                .is_a(&bae_model::PrimType::ART_PATH)
        );
    }
}
