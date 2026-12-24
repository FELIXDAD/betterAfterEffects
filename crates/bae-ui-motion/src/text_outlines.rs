//! Layer ▸ Create ▸ Create Shapes from Text / Create Masks from Text and
//! Animation ▸ Animate Text ▸ Enable Per-character 3D: the selected text layers
//! at the current time go to `bae-motion`'s `text.create_shapes`,
//! `text.create_masks` and `text.per_character_3d`. Like AE, the new layers
//! are selected afterwards.
//!
//! Edit ▸ Paste Text and Match Formatting / Paste Text Formatting Only (AE
//! 25+) work while the Type tool edits text, as in AE (with only layers
//! selected AE does nothing): the first types the clipboard's plain text at
//! the insertion point, where it takes the formatting; the second gives the
//! selected characters the formatting of the characters last copied in the
//! Type tool (or of the copied text layer) with `text.paste_formatting`.

use bae_model::{LayerKind, PrimPath, Stage};
use bae_motion::query;
use bae_ui::{ActionHandler, Invocation, PanelContext};
use serde_json::json;

use crate::common;
use crate::menus::WORKSPACE;
use crate::session::Pending;
use crate::why;

pub(crate) const CREATE_SHAPES: &str = "motion.layer.create_shapes_from_text";
pub(crate) const CREATE_MASKS: &str = "motion.layer.create_masks_from_text";
pub(crate) const PER_CHAR_3D: &str = "motion.anim.enable_per_character_3d";
pub(crate) const PASTE_MATCH: &str = "motion.edit.paste_text_and_match_formatting";
pub(crate) const PASTE_FORMATTING: &str = "motion.edit.paste_text_formatting_only";
pub(crate) const CONVERT_TO_TEXT: &str = "motion.layer.convert_to_editable_text";
pub(crate) const SHAPES_FROM_VECTOR: &str = "motion.layer.create_shapes_from_vector_layer";
const ACTIONS: [&str; 9] = [
    CREATE_SHAPES,
    CREATE_MASKS,
    PER_CHAR_3D,
    PASTE_MATCH,
    PASTE_FORMATTING,
    CONVERT_TO_TEXT,
    SHAPES_FROM_VECTOR,
    crate::dialogs::auto_trace::ACTION,
    crate::dialogs::photoshop_layers::ACTION,
];

/// Titles of the actions that have AE shortcuts, for the Keyboard Shortcuts
/// window (the others are named by their menu items).
pub(crate) const TITLES: &[(&str, &str)] = &[
    (PASTE_MATCH, "Paste Text and Match Formatting"),
    (PASTE_FORMATTING, "Paste Text Formatting Only"),
];

/// Chinese of the command titles (undo steps; AE 26 zh_CN).
pub(crate) const ZH: &[(&str, &str)] = &[
    // $$$/AE/BEE/LStr/0727
    ("Create Outlines", "创建轮廓"),
    // $$$/AE/TextCmd/TogglePerChar3D
    ("Toggle Per-character 3D", "切换逐字 3D 化"),
    // $$$/AE/PasteTextFormatting/PasteTextFormattingOnly
    ("Paste Text Formatting Only", "仅粘贴文本格式"),
    // $$$/AE/KB/S/General/PasteTextMatchFormatting
    ("Paste Text and Match Formatting", "粘贴文本并匹配格式"),
    // $$$/AE/BEE/LStr/0711
    ("Convert to Text Layer", "转换为文本图层"),
    ("Create Shapes from Vector Layer", "从矢量图层创建形状"),
    (
        "Select a layer showing Illustrator or PDF footage.",
        "请选择显示 Illustrator 或 PDF 素材的图层。",
    ),
    // $$$/AE/BEE/LStr/0713
    (
        "Unable to create outlines from the selected characters.",
        "无法从选定字符创建轮廓。",
    ),
];

/// The selected layers that are unlocked text layers.
pub(crate) fn selected_texts(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| {
            query::layer_kind(stage, l).as_deref() == Some("text") && !query::is_locked(stage, l)
        })
        .cloned()
        .collect()
}

/// The selected unlocked layers that show Illustrator / PDF footage (Layer ▸
/// Create ▸ Create Shapes from Vector Layer).
pub(crate) fn vector_layers(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| {
            !query::is_locked(stage, l)
                && bae_motion::vector_outlines::vector_source(stage, l).is_some()
        })
        .cloned()
        .collect()
}

/// The selected unlocked layers that show Photoshop type (Layer ▸ Create ▸
/// Convert to Editable Text).
pub(crate) fn photoshop_type_layers(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| {
            !query::is_locked(stage, l)
                && bae_motion::text_convert::photoshop_text(stage, l).is_some()
        })
        .cloned()
        .collect()
}

/// The Type tool is the current tool (it may be editing text).
pub(crate) fn typing(cx: &PanelContext<'_>) -> bool {
    crate::tools::shared(cx.resources)
        .lock()
        .current()
        .is_type()
}

/// The system clipboard's text, line breaks as `\n`.
pub(crate) fn clipboard_text() -> Option<String> {
    let alone = bae_platform::clipboard::alone();
    let text = arboard::Clipboard::new().ok()?.get_text().ok()?;
    drop(alone);
    Some(text.replace("\r\n", "\n").replace('\r', "\n")).filter(|t| !t.is_empty())
}

/// The formatting Paste Text Formatting Only pastes: of the characters last
/// copied in the Type tool, else of the first text layer on the clipboard.
pub(crate) fn copied_formatting(
    s: &crate::session::Session,
) -> Option<(bae_model::TextStyle, bae_model::ParagraphStyle)> {
    if let Some(f) = &s.text_format_clipboard {
        return Some(f.clone());
    }
    s.layer_clipboard.iter().find_map(|l| {
        match l
            .tree
            .spec
            .attrs
            .get(bae_motion::text::SOURCE)?
            .value
            .as_ref()?
        {
            bae_model::Value::TextDocument(d) => Some((d.style.clone(), d.paragraph.clone())),
            _ => None,
        }
    })
}

/// The Type tool's selected characters get the copied formatting.
fn paste_formatting(cx: &mut PanelContext<'_>, session: &crate::session::SharedSession) {
    if !typing(cx) {
        return;
    }
    let (selection, formatting) = {
        let s = session.lock();
        (s.text_selection.clone(), copied_formatting(&s))
    };
    let (Some((layer, time, range)), Some((style, paragraph))) = (selection, formatting) else {
        return;
    };
    if range.is_empty() || query::is_locked(cx.stage, &layer) {
        return;
    }
    cx.invoke_with(
        "text.paste_formatting",
        json!({"layers": [layer], "time": time, "range": range, "style": style, "paragraph": paragraph}),
    );
}

pub(crate) struct Actions;

impl ActionHandler for Actions {
    fn actions(&self) -> Vec<String> {
        ACTIONS.map(str::to_owned).to_vec()
    }

    fn workspace(&self) -> Option<&str> {
        Some(WORKSPACE)
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let id = inv.id.as_str();
        if !ACTIONS.contains(&id) {
            return false;
        }
        let session = common::session(cx.resources);
        if id == crate::dialogs::auto_trace::ACTION {
            crate::dialogs::auto_trace::open(cx);
            return true;
        }
        if id == crate::dialogs::photoshop_layers::ACTION {
            crate::dialogs::photoshop_layers::run(cx);
            return true;
        }
        if id == PASTE_MATCH {
            if typing(cx)
                && let Some(text) = clipboard_text()
            {
                session.lock().text_paste = Some(text);
            }
            return true;
        }
        if id == PASTE_FORMATTING {
            paste_formatting(cx, &session);
            return true;
        }
        if id == SHAPES_FROM_VECTOR {
            let Some(info) = common::active_comp(cx.stage, &session) else {
                return true;
            };
            let layers = vector_layers(cx.stage, &session.lock().selected_layers);
            if !layers.is_empty() {
                let label = crate::prefs::layer_label(
                    &crate::prefs::current(cx.resources),
                    LayerKind::Shape,
                );
                cx.invoke_with(
                    "layer.create_shapes_from_vector",
                    json!({"layers": layers, "label": label}),
                );
                session.lock().expect(Pending::NewLayers {
                    comp: info.path.clone(),
                    before: query::comp_layers(cx.stage, &info.path),
                });
            } else {
                why::say(cx, id, why::NO_VECTOR);
            }
            return true;
        }
        if id == CONVERT_TO_TEXT {
            let layers = photoshop_type_layers(cx.stage, &session.lock().selected_layers);
            if !layers.is_empty() {
                cx.invoke_with(
                    "layer.convert_to_editable_text",
                    json!({ "layers": layers }),
                );
            } else {
                why::say(cx, id, why::NO_PS_TEXT);
            }
            return true;
        }
        let Some(info) = common::active_comp(cx.stage, &session) else {
            why::say(cx, id, why::NO_COMP);
            return true;
        };
        let (now, layers) = {
            let s = session.lock();
            (s.time(&info.path), s.selected_layers.clone())
        };
        let texts = selected_texts(cx.stage, &layers);
        if texts.is_empty() {
            why::say(cx, id, why::NO_TEXT);
            return true;
        }
        if id == PER_CHAR_3D {
            cx.invoke_with("text.per_character_3d", json!({ "layers": texts }));
            return true;
        }
        let (command, kind) = if id == CREATE_SHAPES {
            ("text.create_shapes", LayerKind::Shape)
        } else {
            ("text.create_masks", LayerKind::Solid)
        };
        let label = crate::prefs::layer_label(&crate::prefs::current(cx.resources), kind);
        cx.invoke_with(
            command,
            json!({"layers": texts, "time": now, "label": label}),
        );
        session.lock().expect(Pending::NewLayers {
            comp: info.path.clone(),
            before: query::comp_layers(cx.stage, &info.path),
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_app::Resources;
    use bae_model::{AuthorId, CommandRegistry};
    use bae_ui::{PanelId, PanelRequests};

    use crate::session::SharedSession;

    /// The menu item converts the selected text layer at the current time and
    /// selects the new shape layer (AE deselects the text layer).
    #[test]
    fn create_shapes_from_text_selects_the_new_layer() {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, id: &str, params| {
            reg.execute(stage, &author, id, params)
                .map(|o| o.output)
                .map_err(|e| e.to_string())
        };
        let path = |v: &serde_json::Value| PrimPath::new(v["path"].as_str().unwrap()).unwrap();
        let comp = path(
            &run(
                &mut stage,
                "comp.create",
                json!({"width": 640, "height": 360, "fps": 30}),
            )
            .unwrap(),
        );
        let text = path(
            &run(
                &mut stage,
                "text.create",
                json!({"comp": comp, "text": "Hi", "position": [100.0, 200.0], "font": "ArialMT", "font_size": 80.0}),
            )
            .unwrap(),
        );
        let mut resources = Resources::new();
        resources.insert(SharedSession::default());
        let session = resources.get::<SharedSession>().unwrap().clone();
        {
            let mut s = session.lock();
            s.open_comp(&comp);
            s.selected_layers = vec![text.clone()];
        }
        let mut requests = PanelRequests::default();
        let id = PanelId::new("timeline");
        let author = AuthorId::new("user:test").unwrap();
        let mut cx = PanelContext::new(&id, "Timeline", &stage, &author, &resources, &mut requests);
        assert!(Actions.handle(&Invocation::new(CREATE_SHAPES), &mut cx));
        assert_eq!(requests.invocations.len(), 1);
        let inv = &requests.invocations[0];
        assert_eq!(inv.id, "text.create_shapes");
        if run(&mut stage, &inv.id, inv.params.clone()).is_err() {
            return; // no font on this machine: nothing to outline
        }
        session.lock().sync(&stage);
        let layers = query::comp_layers(&stage, &comp);
        assert_eq!(layers.len(), 2);
        assert_eq!(session.lock().selected_layers, vec![layers[0].clone()]);
        assert_eq!(
            query::layer_kind(&stage, &layers[0]).as_deref(),
            Some("shape")
        );
    }

    /// Paste Text Formatting Only while the Type tool has characters selected:
    /// the formatting of the characters copied in the Type tool goes onto them.
    #[test]
    fn paste_formatting_formats_the_type_tools_selection() {
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let comp = reg
            .execute(
                &mut stage,
                &author,
                "comp.create",
                json!({"width": 64, "height": 64, "fps": 30}),
            )
            .unwrap()
            .output["path"]
            .clone();
        let made = reg
            .execute(
                &mut stage,
                &author,
                "text.create",
                json!({"comp": comp, "text": "Hello", "position": [1.0, 30.0]}),
            )
            .unwrap()
            .output;
        let text = PrimPath::new(made["path"].as_str().unwrap()).unwrap();
        let mut resources = Resources::new();
        resources.insert(SharedSession::default());
        resources.insert(crate::SharedTools::default());
        crate::tools::shared(&resources)
            .lock()
            .set(crate::Tool::TypeHorizontal);
        let session = resources.get::<SharedSession>().unwrap().clone();
        let copied = bae_model::TextDocument::new("x", "TimesNewRomanPSMT", 90.0);
        {
            let mut s = session.lock();
            s.text_selection = Some((text.clone(), bae_model::Time::ZERO, 1..3));
            s.text_format_clipboard = Some((copied.style.clone(), copied.paragraph.clone()));
        }
        let mut requests = PanelRequests::default();
        let id = PanelId::new("viewer");
        let mut cx = PanelContext::new(
            &id,
            "Composition",
            &stage,
            &author,
            &resources,
            &mut requests,
        );
        assert!(Actions.handle(&Invocation::new(PASTE_FORMATTING), &mut cx));
        let inv = &requests.invocations[0];
        reg.execute(&mut stage, &author, &inv.id, inv.params.clone())
            .unwrap();
        let doc =
            bae_motion::text_paste::document_at(&stage, &text, bae_model::Time::ZERO).unwrap();
        assert_eq!(doc.text, "Hello");
        assert_eq!(doc.style_at(0).font_size, bae_motion::text::DEFAULT_SIZE);
        assert_eq!(doc.style_at(1).font, "TimesNewRomanPSMT");
        assert_eq!(doc.style_at(3).font_size, bae_motion::text::DEFAULT_SIZE);
    }
}
