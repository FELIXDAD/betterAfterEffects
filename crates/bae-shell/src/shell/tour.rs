//! Opt-in window capture aid. Only the preview-tour build reads input for its own window.
//! Events enter egui normally and never touch the desktop pointer or another application.
use egui::{Context, Event, Key, RawInput};
use std::time::Duration;

pub(super) fn active() -> bool {
    bae_platform::is_suite() && std::env::var_os("BETTER_TOUR").is_some()
}

// File-driven events have no native winit wake-up. A new command should
// trigger a redraw just like a native pointer event, without waiting for
// the idle tour timer. drive() still consumes only the newest command.
pub(super) fn due(ctx: &Context) -> bool {
    if ctx
        .data(|d| d.get_temp::<std::time::Instant>(egui::Id::new("tour.redraw")))
        .is_none_or(|t| t.elapsed() >= Duration::from_millis(28))
    {
        return true;
    }
    let Some(path) = std::env::var_os("BETTER_TOUR") else {
        return false;
    };
    let Ok(line) = std::fs::read_to_string(path) else {
        return false;
    };
    ctx.data(|d| d.get_temp::<String>(egui::Id::new("preview.tour")).as_ref() != Some(&line))
}

pub(super) fn drive(ctx: &Context, input: &mut RawInput) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("tour.redraw"), std::time::Instant::now()));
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
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("tour.inspect"), line.clone());
            d.insert_temp(egui::Id::new("tour.slots"), Vec::<[f32; 4]>::new());
        });
        return;
    }
    if word == "text" {
        if let Some((_, text)) = line.split_once(" text ") {
            input
                .events
                .push(Event::Text(text.trim_end_matches(['\r', '\n']).to_owned()));
        }
        return;
    }
    if word == "open" {
        if let Some((_, path)) = line.split_once(" open ") {
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("tour.open"),
                    std::path::PathBuf::from(path.trim()),
                )
            });
        }
        return;
    }
    let mut modifiers = egui::Modifiers::NONE;
    let mut button = egui::PointerButton::Primary;
    let mut plain = false;
    let mut word = word;
    while let Some((prefix, rest)) = word.split_once('-') {
        match prefix {
            "cmd" => {
                modifiers.command = true;
                modifiers.mac_cmd = cfg!(target_os = "macos");
                modifiers.ctrl = !modifiers.mac_cmd;
            }
            "key" => plain = true,
            "ctrl" => modifiers.ctrl = true,
            "shift" => modifiers.shift = true,
            "alt" => modifiers.alt = true,
            "middle" => button = egui::PointerButton::Middle,
            "right" => button = egui::PointerButton::Secondary,
            _ => break,
        }
        word = rest;
    }
    if matches!(
        word,
        "click" | "move" | "down" | "up" | "drop" | "wheel" | "scroll"
    ) {
        let mut next = || {
            it.next()
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or_default()
        };
        let pos = egui::pos2(next(), next());
        input.events.push(Event::PointerMoved(pos));
        input.events.push(Event::ModifiersChanged(modifiers));
        if word == "wheel" || word == "scroll" {
            input.events.push(Event::MouseWheel {
                unit: if word == "wheel" {
                    egui::MouseWheelUnit::Line
                } else {
                    egui::MouseWheelUnit::Point
                },
                delta: egui::vec2(next(), next()),
                phase: egui::TouchPhase::Move,
                modifiers,
            });
        } else if word == "drop" {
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
                    button,
                    pressed,
                    modifiers,
                });
            }
        }
        return;
    }
    let transition = match word {
        "keydown" => Some(true),
        "keyup" => Some(false),
        _ => None,
    };
    if transition.is_some() {
        let Some(name) = it.next() else { return };
        word = name;
    }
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
    if !plain && transition.is_none() && word.len() == 1 && word.as_bytes()[0].is_ascii_digit() {
        modifiers = egui::Modifiers::COMMAND | egui::Modifiers::ALT;
        modifiers.mac_cmd = cfg!(target_os = "macos");
    }
    input.events.push(Event::ModifiersChanged(modifiers));
    for pressed in [true, false] {
        if transition.is_some_and(|down| down != pressed) {
            continue;
        }
        input.events.push(Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        });
    }
}

pub(super) fn take_open(ctx: &Context) -> Option<std::path::PathBuf> {
    ctx.data_mut(|d| d.remove_temp::<std::path::PathBuf>(egui::Id::new("tour.open")))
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
    doc: &crate::document::Document,
    status: &crate::ui::StatusInfo,
    workspace: &str,
    craft: Option<&dyn bae_ui::Craft>,
) {
    use bae_model::PrimType;
    use serde_json::json;
    let Some(input) = ctx.data_mut(|d| d.remove_temp::<String>(egui::Id::new("tour.inspect")))
    else {
        return;
    };
    let stage = doc.stage();
    let mut labels = Vec::new();
    let mut bounds = Vec::new();
    let mut icons = Vec::new();
    let slots = ctx.data_mut(|d| d.remove_temp::<Vec<[f32; 4]>>(egui::Id::new("tour.slots")));
    for shape in &output.shapes {
        if let egui::Shape::Mesh(mesh) = &shape.shape
            && matches!(mesh.texture_id, egui::TextureId::Managed(n) if n != 0)
            && mesh.vertices.len() == 4
            && mesh.vertices[0].color.a() > 128
        {
            let r = mesh.calc_bounds();
            if (10.0..=24.0).contains(&r.width())
                && (r.width() - r.height()).abs() < 0.1
                && shape.clip_rect.contains_rect(r)
            {
                icons.push([r.left(), r.top(), r.right(), r.bottom()]);
            }
        }
        if let egui::Shape::Text(t) = &shape.shape {
            let at = t.pos + t.galley.size() * 0.5;
            if shape.clip_rect.contains(at) {
                labels.push(json!([t.galley.text(), at.x, at.y]));
                let r = egui::Rect::from_min_size(t.pos, t.galley.size());
                let visible = r.intersect(shape.clip_rect);
                bounds.push(json!([
                    r.left(),
                    r.top(),
                    r.right(),
                    r.bottom(),
                    r.width() - visible.width(),
                    r.height() - visible.height()
                ]));
            }
        }
    }
    let mut items = Vec::new();
    let mut values = serde_json::Map::new();
    for kind in [
        PrimType::COMP,
        PrimType::ASSET,
        PrimType::DRAWING,
        PrimType::PHOTO,
        PrimType::LAYER,
        PrimType::CLIP,
        PrimType::EFFECT,
        PrimType::SEQUENCE,
        PrimType::ART_LAYER,
        PrimType::ARTBOARD,
        PrimType::PHOTO_LAYER,
        PrimType::ART_GROUP,
        PrimType::FOLDER,
        PrimType::MARKER,
    ] {
        for path in stage.prims_of(&kind).iter() {
            if let Some(v) = stage.prim(path) {
                if v.is_a(&PrimType::CLIP) || v.is_a(&PrimType::EFFECT) {
                    let attrs = [
                        "enabled",
                        "anchor",
                        "head",
                        "tail",
                        "param:1003",
                        "param:1004",
                    ];
                    let read: serde_json::Map<_, _> = attrs
                        .into_iter()
                        .filter_map(|attr| Some((attr.to_owned(), json!(v.value(attr)?))))
                        .collect();
                    values.insert(path.to_string(), serde_json::Value::Object(read));
                }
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
    let selected = craft.map(|c| c.selection()).unwrap_or_default();
    let parts: Vec<_> = selected.parts.iter().map(|p| p.prim()).collect();
    let blend = ctx.data_mut(|d| d.remove_temp::<serde_json::Value>(egui::Id::new("blend.probe")));
    let status = json!({
        "bounds":bounds,"pixels_per_point":output.pixels_per_point,
        "slots":slots,"icons":icons,"language":format!("{:?}",bae_ui::i18n::lang()),
        "playing":craft.is_some_and(|c| c.playback().playing),
        "file":doc.location(),"dirty":doc.is_dirty(),"saving":doc.is_saving(),
        "notice":status.notice,"generation":doc.generation(),
        "blend":blend,"values":values,"cursor":format!("{:?}",output.platform_output.cursor_icon),"open":selected.open,"time":selected.time,"parts":parts,"request":input,"workspace":workspace,"items":items,"labels":labels,"drag":drag.as_deref().map(|d|&d.0),
    "down":ctx.input(|i|i.pointer.primary_down()),"hover":ctx.pointer_latest_pos().map(|p|[p.x,p.y]),
    "width":ctx.content_rect().width(),"height":ctx.content_rect().height(),"revision":stage.revision()});
    if let Some(file) = std::env::var_os("BETTER_TOUR") {
        let path = std::path::PathBuf::from(file).with_extension("status.json");
        let _ = std::fs::write(path, status.to_string());
    }
}
