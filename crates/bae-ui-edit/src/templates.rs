//! Motion Graphics templates After Effects made (`.mogrt`): the composition in one comes into the
//! project and, as a clip, over what is at the playhead. What it publishes is in Properties, each
//! clip with its own values.

use std::path::PathBuf;

use bae_anim::Evaluator;
use bae_edit::query::Clip;
use bae_interop_ae::mogrt;
use bae_model::essential::{self, Property};
use bae_model::{PrimPath, PrimType, Stage, Time, Value};
use bae_ui::action::ids::NOTICE;
use bae_ui::files::{OpenRequest, ProjectFile, SharedFilePicker};
use bae_ui::theme::color as colors;
use bae_ui::{Actions, Invocation, PanelContext, tr};
use bae_ui_panels::values::{self, Edit, Scrub};
use egui::{Ui, vec2};
use serde_json::json;

use crate::session::{EditSession, SharedEdit};

pub(crate) const USE: &str = "edit.use_template";

/// Those of the program's templates that nobody has put into the sequence yet: the comps there
/// were before.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Awaited(Vec<PrimPath>);

impl Awaited {
    /// The composition that came: the one that publishes something, else the largest of the
    /// project that came.
    pub fn came(&self, stage: &Stage) -> Option<PrimPath> {
        let all = stage.prims_of(&PrimType::COMP);
        let new: Vec<&PrimPath> = all.iter().filter(|c| !self.0.contains(c)).collect();
        let layers = |c: &PrimPath| {
            let folder = bae_motion::query::layers_folder(c);
            stage.children(&folder).len()
        };
        let own = |c: &&&PrimPath| !essential::properties(stage, c).is_empty();
        let best = new.iter().find(own);
        let best = best.or_else(|| new.iter().max_by_key(|c| layers(c)));
        best.map(|c| (*c).clone())
    }
}

/// Unpacks a template on another thread and brings in what is in it.
pub(crate) fn import(cx: &mut PanelContext<'_>, file: PathBuf) {
    let Some(actions) = cx.resources.get::<Actions>().cloned() else {
        return;
    };
    let project = cx.resources.get::<ProjectFile>();
    let project = project.and_then(|p| Some(p.get()?.parent()?.to_owned()));
    let work = move || {
        let done = match mogrt::unpack(&file) {
            Ok(aep) => {
                let params = json!({ "file": aep, "project_dir": project });
                Invocation::with_params("ae.import", params)
            }
            Err(why) => {
                let text = format!("{}: {why}", file.display());
                Invocation::with_params(NOTICE, json!({ "text": text }))
            }
        };
        actions.send(done);
    };
    let thread = std::thread::Builder::new().name("template".into());
    if let Err(why) = thread.spawn(work) {
        cx.notice(why.to_string());
    }
}

/// Asks for a template, and has it put into the sequence once it is there.
pub(crate) fn run(shared: &SharedEdit, cx: &mut PanelContext<'_>) {
    let extension = vec!["mogrt".to_owned()];
    let request = OpenRequest {
        title: tr("Install Motion Graphics Template...").to_owned(),
        filters: vec![(tr("Motion Graphics Template").to_owned(), extension)],
        ..OpenRequest::default()
    };
    let chosen = SharedFilePicker::open(cx.resources, &request);
    let Some(file) = chosen.into_iter().next() else {
        return;
    };
    let mut session = shared.lock();
    session.sync(cx.stage);
    if session.timeline().is_some() {
        let all = cx.stage.prims_of(&PrimType::COMP);
        session.template = Some(Awaited(all.to_vec()));
    }
    drop(session);
    import(cx, file);
}

/// Puts one that came over everything that is at the playhead.
pub(crate) fn place(session: &mut EditSession, cx: &mut PanelContext<'_>) {
    let Some(comp) = session.template.as_ref().and_then(|t| t.came(cx.stage)) else {
        return;
    };
    session.template = None;
    let Some(sequence) = session.timeline().map(|t| t.sequence.path.clone()) else {
        return;
    };
    let now = session.playhead();
    session.pasted(now, Time::MAX);
    let params = json!({"sequence": sequence, "source": comp, "at": now});
    cx.invoke_with("graphic.place", params);
}

/// What a clip's composition publishes, with the values it has there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Published {
    clip: PrimPath,
    time: Time,
    all: Vec<(Property, Value)>,
}

impl Published {
    pub fn of(stage: &Stage, eval: &mut Evaluator, clip: &Clip, time: Time) -> Option<Self> {
        let comp = clip.source.as_ref()?;
        let all = essential::properties(stage, comp).into_iter();
        let all = all.filter_map(|p| {
            // (What the clip says itself goes before what the composition has.)
            let own = p.override_attr();
            let said = stage.prim(&clip.path)?.attr(&own).is_some();
            let value = match said {
                true => eval.evaluate_attribute(stage, &clip.path, &own, time),
                false => eval.evaluate_attribute(stage, &p.target, &p.attr, time),
            };
            Some((p, value.ok()?))
        });
        let all: Vec<_> = all.collect();
        (!all.is_empty()).then(|| Published {
            clip: clip.path.clone(),
            time,
            all,
        })
    }
}

/// A text that is typed: the property it is of.
pub(crate) type Typed = Option<(PrimPath, String)>;

/// The rows of what a template publishes.
pub(crate) fn rows(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    shared: &SharedEdit,
    of: &Published,
    typed: &mut Typed,
) {
    let wide = ui.available_width();
    for (property, value) in &of.all {
        let attr = property.override_attr();
        let edit = ui
            .horizontal(|ui| {
                let name = vec2((wide * 0.4).max(60.0), 22.0);
                let (rect, _) = ui.allocate_exact_size(name, egui::Sense::hover());
                let at = rect.left_center();
                let font = bae_ui::theme::body();
                let p = ui.painter_at(rect);
                let ink = colors::TEXT_DIM;
                p.text(at, egui::Align2::LEFT_CENTER, &property.name, font, ink);
                editor(ui, property, value, typed)
            })
            .inner;
        let (value, done) = match edit {
            Edit::None | Edit::Typing => continue,
            Edit::Cancel => {
                shared.lock().scrub = None;
                continue;
            }
            Edit::Live(value) => (value, false),
            Edit::Commit(value) => (value, true),
        };
        if done {
            let params = json!({
                "path": of.clip, "attr": attr, "time": of.time, "value": value,
            });
            cx.invoke_with("attr.set_at", params);
        }
        let now = std::time::Instant::now();
        shared.lock().scrub = Some(Scrub {
            auto_key: false,
            path: of.clip.clone(),
            attr,
            value,
            peers: Vec::new(),
            time: of.time,
            committed: done.then(|| (cx.stage.revision(), now)),
        });
    }
}

fn editor(ui: &mut Ui, property: &Property, value: &Value, typed: &mut Typed) -> Edit {
    let id = ui.id().with(&property.path);
    let Value::TextDocument(doc) = value else {
        let dims = if matches!(value, Value::Vec3(_)) {
            3
        } else {
            2
        };
        let name = &property.name;
        return values::value_editor(ui, id, &property.attr, value, dims, name, false, None);
    };
    let own = typed.take().filter(|(of, _)| *of == property.path);
    let mut text = own.map_or_else(|| doc.text.clone(), |(_, text)| text);
    let field = egui::TextEdit::multiline(&mut text)
        .desired_rows(1)
        .desired_width(ui.available_width());
    let r = ui.add(field);
    if r.has_focus() {
        *typed = Some((property.path.clone(), text));
        return Edit::Typing;
    }
    if !r.lost_focus() || text == doc.text {
        return Edit::None;
    }
    let mut doc = (**doc).clone();
    doc.set_text(&text);
    Edit::Commit(Value::TextDocument(Box::new(doc)))
}

/// Files that are templates: they come into the project, the others are still to be imported.
pub(crate) fn among(cx: &mut PanelContext<'_>, files: Vec<PathBuf>) -> Vec<PathBuf> {
    let (own, rest): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| mogrt::is_template(f));
    for file in own {
        import(cx, file);
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry};

    /// The composition that publishes something is the one that is meant, whatever else came.
    #[test]
    fn which_one_came() {
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let mut commands = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut commands);
        let mut comp = |stage: &mut Stage, name: &str, layers: usize| {
            let run = |stage: &mut Stage, id: &str, params| {
                let done = commands.execute(stage, &author, id, params);
                done.unwrap_or_else(|e| panic!("{id}: {e}")).output
            };
            let long = Time::from_seconds(5.0);
            let new = json!({"name": name, "width": 640, "height": 360, "duration": long});
            let made = run(stage, "comp.create", new)["path"].clone();
            for _ in 0..layers {
                let text = json!({"comp": made, "text": "Name", "position": [10.0, 10.0]});
                run(stage, "text.create", text);
            }
            PrimPath::new(made.as_str().unwrap()).unwrap()
        };
        let before = comp(&mut stage, "Before", 1);
        let awaited = Awaited(vec![before]);
        assert_eq!(awaited.came(&stage), None);
        let small = comp(&mut stage, "Background", 1);
        assert_eq!(awaited.came(&stage), Some(small));
        let main = comp(&mut stage, "Lower Third", 3);
        assert_eq!(awaited.came(&stage), Some(main));
    }
}
