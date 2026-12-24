//! Custom parameter rows populated from the displayed EXR frame.
use crate::{common::Edit, session::SharedSession};
use bae_effects::exr_controls::{self, CryptoSelection, IdChannel, Route, Routing};
use bae_model::ColdSort as _;
use bae_model::{PrimPath, Time, Value};
use bae_ui::tr;
use egui::{ComboBox, Ui};

pub(super) fn control(
    ui: &mut Ui,
    session: &SharedSession,
    effect: &PrimPath,
    name: &str,
    id: u32,
    value: Option<&Value>,
    time: Time,
) -> Option<Edit> {
    if !matches!(
        (name, id),
        ("Cryptomatte", 1) | ("EXtractoR", 13) | ("IDentifier", 5)
    ) {
        return None;
    }
    let layer = super::layer_of(effect)?;
    let info = session
        .lock()
        .channel_frame
        .as_ref()
        .filter(|frame| frame.time == time)
        .and_then(|f| f.layers.get(&layer))
        .cloned();
    let Some(info) = info else {
        ui.weak(tr("Source channels unavailable"));
        return Some(Edit::None);
    };
    let mut edit = Edit::None;
    ui.push_id(effect.as_str(), |ui| match name {
        "Cryptomatte" => {
            let mut sel: CryptoSelection = exr_controls::read(value);
            let mut changed = false;
            if sel.layer.is_empty()
                && let Some(first) = info.crypto.first()
            {
                sel.layer = first.name.clone();
            }
            ComboBox::from_id_salt("crypto-layer")
                .selected_text(&sel.layer)
                .show_ui(ui, |ui| {
                    for layer in &info.crypto {
                        if ui
                            .selectable_value(&mut sel.layer, layer.name.clone(), &layer.name)
                            .changed()
                        {
                            sel.objects.clear();
                            changed = true;
                        }
                    }
                });
            let Some(group) = info.crypto.iter().find(|l| l.name == sel.layer) else {
                return;
            };
            let label = if sel.objects.is_empty() {
                tr("No object selected").to_string()
            } else {
                sel.objects
                    .iter()
                    .map(|id| {
                        group
                            .manifest
                            .get(id)
                            .cloned()
                            .unwrap_or_else(|| format!("<{id:08x}>"))
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            ComboBox::from_id_salt("crypto-object")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(sel.objects.is_empty(), tr("No object selected"))
                        .clicked()
                    {
                        sel.objects.clear();
                        changed = true;
                    }
                    let rows: Vec<_> = group.manifest.iter().collect();
                    let height = ui.spacing().interact_size.y;
                    egui::ScrollArea::vertical().id_salt("manifest").show_rows(
                        ui,
                        height,
                        rows.len(),
                        |ui, range| {
                            for &(&id, name) in &rows[range] {
                                let mut selected = sel.objects.contains(&id);
                                if ui.checkbox(&mut selected, name).changed() {
                                    if selected {
                                        sel.objects.insert(id);
                                    } else {
                                        sel.objects.remove(&id);
                                    }
                                    changed = true;
                                }
                            }
                        },
                    );
                })
                .response
                .on_hover_text(tr(
                    "Click to select, Shift-click to add, Alt-click to remove",
                ));
            if changed {
                edit = Edit::Commit(exr_controls::value(&sel));
            }
        }
        "EXtractoR" => {
            let mut settings: Routing = exr_controls::read(value);
            let mut changed = false;
            ui.vertical(|ui| {
                ComboBox::from_id_salt("extract-layer")
                    .selected_text(tr("Layers"))
                    .show_ui(ui, |ui| {
                        let mut layers = std::collections::BTreeMap::<&str, Vec<&str>>::new();
                        for ch in &info.channels {
                            if let Some((layer, _)) = ch.name.rsplit_once('.') {
                                layers.entry(layer).or_default().push(&ch.name);
                            }
                        }
                        for (name, mut names) in layers {
                            if ui.button(name).clicked() {
                                names.cold_sort_by_key(|s| {
                                    match s
                                        .rsplit('.')
                                        .next()
                                        .unwrap_or("")
                                        .to_ascii_lowercase()
                                        .as_str()
                                    {
                                        "r" | "red" | "x" => 0,
                                        "g" | "green" | "y" => 1,
                                        "b" | "blue" | "z" => 2,
                                        "a" | "alpha" | "w" => 3,
                                        _ => 4,
                                    }
                                });
                                settings.channels = std::array::from_fn(|i| {
                                    let src = if names.len() == 1 && i < 3 {
                                        names.first()
                                    } else {
                                        names.get(i)
                                    };
                                    src.map_or(Route::Copy, |s| Route::Channel((*s).to_owned()))
                                });
                                changed = true;
                                ui.close();
                            }
                        }
                    });
                for (i, dest) in settings.channels.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(["R", "G", "B", "A"][i]);
                        let label = match dest {
                            Route::Copy => tr("Copy source").to_string(),
                            Route::Channel(name) => name.clone(),
                        };
                        ComboBox::from_id_salt(i)
                            .selected_text(label)
                            .show_ui(ui, |ui| {
                                changed |= ui
                                    .selectable_value(dest, Route::Copy, tr("Copy source"))
                                    .changed();
                                for c in &info.channels {
                                    changed |= ui
                                        .selectable_value(
                                            dest,
                                            Route::Channel(c.name.clone()),
                                            &c.name,
                                        )
                                        .changed();
                                }
                            });
                    });
                }
            });
            if changed {
                edit = Edit::Commit(exr_controls::value(&settings));
            }
        }
        _ => {
            let mut settings: IdChannel = exr_controls::read(value);
            let label = if settings.name.is_empty() {
                "Object ID"
            } else {
                &settings.name
            };
            ComboBox::from_id_salt("id-channel")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for c in &info.channels {
                        if ui
                            .selectable_value(&mut settings.name, c.name.clone(), &c.name)
                            .changed()
                        {
                            edit = Edit::Commit(exr_controls::value(&settings));
                        }
                    }
                });
        }
    });
    Some(edit)
}
