//! Opt-in window capture aid. Only the preview-tour build reads input for its own window.
//! Events enter egui normally and never touch the desktop pointer or another application.
use egui::{Context, Event, Key, RawInput};
use std::time::Duration;

pub(super) fn active() -> bool {
    bae_platform::is_suite() && std::env::var_os("BETTER_TOUR").is_some()
}

pub(super) fn drive(ctx: &Context, input: &mut RawInput) {
    let Some(file) = std::env::var_os("BETTER_TOUR") else {
        return;
    };
    input.focused = true;
    ctx.request_repaint_after(Duration::from_millis(32));
    let Ok(line) = std::fs::read_to_string(&file) else {
        return;
    };
    let id = egui::Id::new("preview.tour");
    if ctx.data_mut(|d| {
        let last = d.get_temp_mut_or_default::<String>(id);
        if *last == line {
            return true;
        }
        *last = line.clone();
        false
    }) {
        return;
    }
    input
        .events
        .push(Event::ModifiersChanged(Default::default()));
    let mut it = line.split_whitespace().skip(1);
    let Some(word) = it.next() else { return };
    eprintln!("input {line} viewport {:?}", ctx.content_rect());
    if word == "capture" {
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("tour.capture"),
                std::path::PathBuf::from(file),
            )
        });
        return;
    }
    if word == "inspect" {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("tour.inspect"), line.clone()));
        return;
    }
    let alt = word.starts_with("alt-");
    let word = word.strip_prefix("alt-").unwrap_or(word);
    let middle = word.starts_with("middle-");
    let word = word.strip_prefix("middle-").unwrap_or(word);
    if matches!(word, "click" | "move" | "down" | "up" | "drop") {
        let mut next = || {
            it.next()
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or_default()
        };
        let pos = egui::pos2(next(), next());
        input.events.push(Event::PointerMoved(pos));
        let modifiers = egui::Modifiers {
            alt,
            ..Default::default()
        };
        input.events.push(Event::ModifiersChanged(modifiers));
        if word == "drop" {
            for path in it {
                input
                    .dropped_files
                    .push(std::sync::Arc::new(File(path.into())));
            }
        } else if word != "move" {
            for pressed in [true, false] {
                if (word == "up" && pressed) || (word == "down" && !pressed) {
                    continue;
                }
                input.events.push(Event::PointerButton {
                    pos,
                    button: if middle {
                        egui::PointerButton::Middle
                    } else {
                        egui::PointerButton::Primary
                    },
                    pressed,
                    modifiers,
                });
            }
        }
        return;
    }
    let mut modifiers = egui::Modifiers::NONE;
    let key = if let Some(key) = Key::from_name(word) {
        key
    } else if let Ok(chord) = bae_ui::keymap::Chord::parse(word) {
        modifiers.alt = chord.alt;
        modifiers.command = chord.command;
        modifiers.ctrl = chord.command && !cfg!(target_os = "macos");
        modifiers.mac_cmd = chord.command && cfg!(target_os = "macos");
        modifiers.shift = chord.shift;
        chord.key
    } else {
        return;
    };
    if word.len() == 1 && word.as_bytes()[0].is_ascii_digit() {
        modifiers = egui::Modifiers::COMMAND | egui::Modifiers::ALT;
        modifiers.mac_cmd = cfg!(target_os = "macos");
    }
    input.events.push(Event::ModifiersChanged(modifiers));
    for pressed in [true, false] {
        input.events.push(Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        });
    }
}

pub(super) fn take_capture(ctx: &Context) -> Option<std::path::PathBuf> {
    ctx.data_mut(|d| d.remove_temp(egui::Id::new("tour.capture")))
}

// Use the same readback as the eyedropper, even when the Metal surface
// is obscured by another application. Never capture the desktop.
pub(super) fn capture(path: &std::path::Path, image: &egui::ColorImage) -> anyhow::Result<()> {
    let tmp = path.with_extension("capture.tmp");
    let out = path.with_extension("capture.png");
    let [w, h] = image.size.map(|v| v as u32);
    let mut png = png::Encoder::new(std::fs::File::create(&tmp)?, w, h);
    png.set_color(png::ColorType::Rgba);
    let mut writer = png.write_header()?;
    let bytes: Vec<_> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
    writer.write_image_data(&bytes)?;
    writer.finish()?;
    std::fs::rename(tmp, out)?;
    Ok(())
}

#[derive(Debug)]
struct File(std::path::PathBuf);

impl egui::DroppedFile for File {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// Read back the live window's labels and references for gesture tests.
pub(super) fn inspect(
    ctx: &Context,
    output: &egui::FullOutput,
    stage: &bae_model::Stage,
    workspace: &str,
) {
    use bae_model::PrimType;
    use serde_json::json;
    let Some(input) = ctx.data_mut(|d| d.remove_temp::<String>(egui::Id::new("tour.inspect")))
    else {
        return;
    };
    let mut labels = Vec::new();
    for shape in &output.shapes {
        if let egui::Shape::Text(t) = &shape.shape {
            let at = t.pos + t.galley.size() * 0.5;
            if shape.clip_rect.contains(at) {
                labels.push(json!([t.galley.text(), at.x, at.y]));
            }
        }
    }
    let mut items = Vec::new();
    for kind in [
        PrimType::COMP,
        PrimType::ASSET,
        PrimType::DRAWING,
        PrimType::PHOTO,
        PrimType::LAYER,
        PrimType::CLIP,
        PrimType::SEQUENCE,
        PrimType::ART_LAYER,
        PrimType::ARTBOARD,
        PrimType::PHOTO_LAYER,
        PrimType::ART_GROUP,
    ] {
        for path in stage.prims_of(&kind).iter() {
            if let Some(v) = stage.prim(path) {
                items.push(json!([
                    kind.as_str(),
                    path,
                    v.value("name").and_then(|v| v.as_str()),
                    v.value("source").and_then(|v| v.as_prim_ref())
                ]));
            }
        }
    }
    let drag = egui::DragAndDrop::payload::<bae_ui::drag::ItemDrag>(ctx);
    let status = json!({"request":input,"workspace":workspace,"items":items,"labels":labels,"drag":drag.as_deref().map(|d|&d.0),
    "down":ctx.input(|i|i.pointer.primary_down()),"hover":ctx.pointer_latest_pos().map(|p|[p.x,p.y]),
    "width":ctx.content_rect().width(),"height":ctx.content_rect().height(),"revision":stage.revision()});
    if let Some(file) = std::env::var_os("BETTER_TOUR") {
        let path = std::path::PathBuf::from(file).with_extension("status.json");
        let _ = std::fs::write(path, status.to_string());
    }
}
