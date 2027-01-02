//! Edit one parameter without changing the document or invoking the plug-in.
use super::{
    Category, EffectDef, Text,
    personal::{self, Book, Entry, Store},
};
use bae_model::effect::ParamKind;
use bae_ui::{
    PanelContext,
    dialog::{self, Outcome},
    files::{OpenRequest, SaveRequest, SharedFilePicker},
    theme::color,
    tr,
};

pub(crate) const EDIT_ACTION: &str = "Edit Parameter Translation...";
const TITLE: &str = "Edit Parameter Translation";
const IMPORT_TITLE: &str = "Import Personal Dictionary";

pub(crate) fn available(name: &str, id: u32) -> bool {
    crate::effects::chinese()
        && crate::effects::definition(name).is_some_and(|def| {
            def.match_name == name
                && personal::vendor(&def).is_some()
                && def.param(id).is_some_and(|p| {
                    !p.name.is_empty() && id != 0 && !matches!(p.kind, ParamKind::GroupEnd)
                })
        })
}

#[derive(Clone, Debug)]
struct Preview {
    incoming: Book,
    scoped: bool,
    added: usize,
    conflicts: usize,
    replace: bool,
}

#[derive(Clone, Debug)]
pub struct Editor {
    store: Store,
    draft: Entry,
    initial: Entry,
    default: String,
    default_note: String,
    group: String,
    reset: bool,
    preview: Option<Preview>,
    message: String,
}

pub(crate) fn open(cx: &PanelContext<'_>, name: &str, id: u32) {
    let Some(def) = crate::effects::definition(name) else {
        return;
    };
    let Some(dirs) = cx.resources.get::<bae_platform::AppDirs>() else {
        return;
    };
    let Ok(store) = Store::open(dirs) else {
        crate::dialogs::alert(
            cx,
            tr(TITLE),
            tr("Cannot read the personal dictionary. The file was left untouched.").into(),
        );
        return;
    };
    if let Some(editor) = Editor::new(store, &def, id) {
        crate::dialogs::shared(cx.resources).lock().open = Some(
            crate::dialogs::Dialog::ParameterTranslation(Box::new(editor)),
        );
    } else {
        crate::dialogs::alert(
            cx,
            tr(TITLE),
            tr("This parameter has no unique translation key.").into(),
        );
    }
}

impl Editor {
    #[cfg(test)]
    pub(crate) fn test_edit_and_restore(
        &mut self,
        dirs: &bae_platform::AppDirs,
        check: impl FnOnce(),
    ) {
        let name = "CC Light Sweep";
        let label = || crate::effects::param_label_of(name, 4).unwrap();
        self.draft.value = "个人宽度".into();
        self.draft.note = "测试说明".into();
        self.apply().unwrap();
        assert_eq!(label(), "个人宽度");
        let path = dirs.config_file("personal-effect-labels.json");
        let saved = std::fs::read(&path).unwrap();
        check();
        assert_eq!(saved, std::fs::read(&path).unwrap());
        assert_eq!(
            super::resolve(name, Text::Parameter(4), "Width")
                .unwrap()
                .tooltip("Width")
                .unwrap(),
            "Width\n测试说明"
        );
        let reload = Store::open(dirs).unwrap();
        assert_eq!(reload.book.get(name, 4), Some(&self.draft));
        super::toggle_translations();
        assert_eq!(label(), "Width");
        super::toggle_translations();
        super::set_enabled("cc", Category::ParameterName, false);
        assert_eq!(label(), "Width");
        super::set_enabled("cc", Category::ParameterName, true);
        self.reset = true;
        self.apply().unwrap();
        assert_eq!(label(), "宽度");
        assert_eq!(Store::open(dirs).unwrap().book.len(), 0);
    }

    fn new(store: Store, def: &EffectDef, id: u32) -> Option<Self> {
        let param = def.param(id)?;
        let mut draft = Entry::new(def, param)?;
        let mut groups = vec![def.name.as_str()];
        for p in def.params.iter().take_while(|p| p.id != id) {
            match p.kind {
                ParamKind::GroupStart => groups.push(&p.name),
                ParamKind::GroupEnd if groups.len() > 1 => {
                    groups.pop();
                }
                _ => {}
            }
        }
        let base = super::base(def, Text::Parameter(id), &param.name);
        let default = base
            .as_ref()
            .map_or_else(|| param.name.clone(), |c| c.value.clone());
        let default_note = base
            .as_ref()
            .and_then(|c| c.term.as_ref())
            .map(|t| t.note.clone())
            .unwrap_or_default();
        if let Some(row) = store
            .book
            .get(&def.match_name, id)
            .filter(|row| row.matches(def, &param.name))
        {
            draft.value = row.value.clone();
            draft.note = row.note.clone();
        } else if let Some(c) = base {
            draft.value = c.value;
            draft.note = default_note.clone();
        }
        Some(Self {
            store,
            initial: draft.clone(),
            draft,
            default,
            default_note,
            group: groups.join(" / "),
            reset: false,
            preview: None,
            message: String::new(),
        })
    }

    fn import(&mut self, cx: &PanelContext<'_>, def: &EffectDef) {
        let request = OpenRequest {
            title: tr(IMPORT_TITLE).into(),
            filters: vec![("JSON".into(), vec!["json".into()])],
            ..Default::default()
        };
        let Some(path) = SharedFilePicker::open(cx.resources, &request)
            .into_iter()
            .next()
        else {
            return;
        };
        match Book::import(&path, def) {
            Ok((incoming, scoped)) => {
                let (added, conflicts) = self.store.book.clone().merge(&incoming, false);
                self.preview = Some(Preview {
                    incoming,
                    scoped,
                    added,
                    conflicts,
                    replace: false,
                });
                self.message.clear();
            }
            Err(_) => {
                self.message =
                    tr("Cannot import this file. Check the format, size and matching parameters.")
                        .into()
            }
        }
    }

    fn export(&mut self, cx: &PanelContext<'_>) {
        let request = SaveRequest {
            title: tr("Export Personal Dictionary").into(),
            filters: vec![("JSON".into(), vec!["json".into()])],
            directory: None,
            file_name: "personal-effect-labels.json".into(),
        };
        if let Some(mut path) = SharedFilePicker::save(cx.resources, &request) {
            if path.extension().is_none() {
                let mut json = path.clone();
                json.set_extension("json");
                if !json.exists() {
                    path = json;
                }
            }
            self.message = if self.store.book.write(&path).is_ok() {
                tr("Personal dictionary exported.")
            } else {
                tr("Could not export the personal dictionary.")
            }
            .into();
        }
    }

    fn apply(&mut self) -> std::io::Result<()> {
        let mut next = self.store.book.clone();
        if let Some(import) = &self.preview {
            next.merge(&import.incoming, import.replace);
        } else if self.reset {
            next.remove(&self.draft);
        } else {
            next.insert(self.draft.clone());
        }
        self.store.save(next)
    }

    fn form(&mut self, ui: &mut egui::Ui, cx: &PanelContext<'_>, def: &EffectDef) -> Outcome {
        ui.set_width(432.0);
        if self.group == self.draft.match_name {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&self.group);
                ui.weak(format!("·   ID {}", self.draft.id));
            });
        } else {
            ui.strong(&self.group);
            ui.weak(format!(
                "{}   ·   ID {}",
                self.draft.match_name, self.draft.id
            ));
        }
        ui.separator();
        if let Some(p) = &mut self.preview {
            ui.strong(if p.scoped {
                tr("Import matching labels for this effect only")
            } else {
                tr("Import personal labels for all effects in the file")
            });
            ui.label(format!(
                "{} {}    {} {}    {} {}",
                tr("New entries"),
                p.added,
                tr("Conflicts"),
                p.conflicts,
                tr("Unchanged"),
                p.incoming.len() - p.added - p.conflicts
            ));
            if p.conflicts > 0 {
                egui::ScrollArea::vertical()
                    .max_height(132.)
                    .show(ui, |ui| {
                        for (old, new) in self.store.book.conflicts(&p.incoming) {
                            ui.weak(format!("{} · {}  #{}", new.match_name, new.source, new.id));
                            ui.label(format!("{}  →  {}", old.value, new.value));
                            if old.note != new.note {
                                ui.label(format!(
                                    "{}   {}  →  {}",
                                    tr("Hover note"),
                                    old.note,
                                    new.note
                                ));
                            }
                        }
                    });
                ui.checkbox(
                    &mut p.replace,
                    tr("Replace conflicting personal translations"),
                );
            }
            ui.label(&self.message);
            return dialog::buttons_labeled(
                ui,
                p.added > 0 || (p.replace && p.conflicts > 0),
                tr("Import"),
                tr("Cancel"),
            );
        }
        // Size the label column to fit Restore and align the preview with the fields.
        // The text inside a dialog text edit starts 8 pt after the frame.
        const INSET: f32 = 8.0;
        const HEIGHT: f32 = 26.0;
        let labels = [
            "Original name",
            "Default translation",
            "Personal translation",
            "Hover note",
        ]
        .map(tr);
        let restore = tr("Restore default");
        let label_end = dialog::widest(ui, &labels).max(dialog::widest(ui, &[restore]) + 24.0);
        let field_x = label_end + dialog::LABEL_GAP;
        let start = |ui: &mut egui::Ui, label: &str, inset: f32| {
            dialog::label_to(ui, label_end, label);
            dialog::at_x(ui, field_x + inset);
        };
        for (label, value) in [(labels[0], &self.draft.source), (labels[1], &self.default)] {
            dialog::line(ui, HEIGHT, |ui| {
                start(ui, label, INSET);
                ui.add(egui::Label::new(value).truncate())
                    .on_hover_text(value);
            });
        }
        let has = self
            .store
            .book
            .get(&self.draft.match_name, self.draft.id)
            .is_some();
        for (label, value, limit) in [
            (labels[2], &mut self.draft.value, 128),
            (labels[3], &mut self.draft.note, 512),
        ] {
            dialog::line(ui, HEIGHT, |ui| {
                start(ui, label, 0.0);
                let field = dialog::text_edit(value, ui.available_width()).char_limit(limit);
                let r = ui.add(field);
                dialog::select_on_entry(&r, value);
                if r.changed() {
                    self.reset = false;
                    self.message.clear();
                }
            });
        }
        dialog::line(ui, HEIGHT, |ui| {
            if dialog::enabled_ui(ui, has, |ui| dialog::button(ui, restore, label_end)).clicked() {
                self.reset = true;
                self.draft.value = self.default.clone();
                self.draft.note = self.default_note.clone();
                self.message.clear();
            }
            let preview = if self.reset || self.draft.value.is_empty() {
                &self.default
            } else {
                &self.draft.value
            };
            dialog::at_x(ui, field_x);
            let right = ui.max_rect().width() - INSET;
            let caption = tr("Preview");
            let width =
                (ui.available_width() - dialog::widest(ui, &[caption]) - 3.0 * INSET).max(0.0);
            let mut rect = ui
                .max_rect()
                .shrink2(egui::vec2(0.0, (HEIGHT - dialog::CONTROL_H) / 2.0));
            rect.min.x = ui.cursor().left();
            ui.painter().rect_filled(rect, 3.0, color::ROW);
            ui.add_space(INSET);
            ui.allocate_ui(egui::vec2(width, HEIGHT), |ui| {
                ui.add(egui::Label::new(egui::RichText::new(preview).strong()).truncate())
                    .on_hover_text(preview);
            });
            dialog::label_to(ui, right, caption);
        });
        if !self.reset {
            if self.draft != self.initial && !self.draft.valid() {
                ui.label(tr(
                    "Enter a translation without blank lines or control characters.",
                ));
            } else if !super::selected(
                personal::vendor(def).unwrap_or_default(),
                Category::ParameterName,
            ) {
                ui.label(tr(
                    "Parameter translations are off. Saving will not enable them.",
                ));
            }
        }
        ui.separator();
        let dirty = self.reset || self.initial != self.draft;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !dirty,
                    egui::Button::new(tr("Import Personal Dictionary...")),
                )
                .clicked()
            {
                self.import(cx, def);
            }
            if ui
                .add_enabled(
                    !dirty && self.store.book.len() > 0,
                    egui::Button::new(tr("Export Personal Dictionary...")),
                )
                .clicked()
            {
                self.export(cx);
            }
            ui.weak(format!("{} {}", tr("Saved entries"), self.store.book.len()));
        });
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        ui.add_space(9.0);
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            if self.reset {
                ui.label(tr("Save to remove this personal translation."));
            }
            dialog::button_row(
                ui,
                self.reset || (dirty && self.draft.valid()),
                tr("Save"),
                tr("Cancel"),
            )
        })
    }

    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &PanelContext<'_>) -> bool {
        let Some(def) = crate::effects::definition(&self.draft.match_name) else {
            return false;
        };
        let id = egui::Id::new("edit-effect-translation");
        let title = if self.preview.is_some() {
            IMPORT_TITLE
        } else {
            TITLE
        };
        match dialog::window(ctx, id, tr(title), |ui| self.form(ui, cx, &def)) {
            Some(Outcome::Ok) => match self.apply() {
                Ok(()) => {
                    ctx.request_repaint();
                    false
                }
                Err(e) => {
                    self.message = if e.kind() == std::io::ErrorKind::AlreadyExists {
                        tr("Dictionary changed on disk. Reopen the editor.")
                    } else {
                        tr("Cannot save the personal dictionary. No changes applied.")
                    }
                    .into();
                    true
                }
            },
            Some(Outcome::Cancel) => self.preview.take().is_some(),
            _ => !dialog::closed_by_title_bar(ctx, id),
        }
    }
}
