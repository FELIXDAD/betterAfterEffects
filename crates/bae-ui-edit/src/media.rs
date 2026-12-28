//! The files of the project's items: linked again where they are missing, another one for an item,
//! none at all, and what is known of one; and items that are looked for by what they are.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_import::ImportDefaults;
use bae_model::{AssetFile, PrimPath, PrimType, Stage, StageSnapshot, UNDO_GROUP, UndoGroup};
use bae_motion::offline;
use bae_package::resolve::{plan_others, plan_relink_nearby};
use bae_package::{AssetLocator, RelinkPlan};
use bae_ui::action::ids::NOTICE;
use bae_ui::files::{OpenRequest, ProjectFile, SharedFilePicker};
use bae_ui::{Actions, Invocation, PanelContext, tr};
use bae_ui_panels::footage_status::{self, Found};
use bae_ui_panels::table::{Is, Part, Row, Side, Step, Value};
use serde_json::{Value as Json, json};

use crate::habits::Habits;
use crate::session::{EditSession, SharedEdit};

pub(crate) const LINK: &str = "edit.link_media";
pub(crate) const REPLACE: &str = "edit.replace_footage";
pub(crate) const FIND: &str = "edit.find";
pub(crate) const OFFLINE_WINDOW: &str = "pr.make_offline";
pub(crate) const NEW_OFFLINE: &str = "pr.offline_media";
pub(crate) const FIND_WINDOW: &str = "pr.find";

/// A file, or something that stands for one.
fn is_footage(stage: &Stage, item: &PrimPath) -> bool {
    let view = stage.prim(item).filter(|v| v.is_a(&PrimType::ASSET));
    view.is_some_and(|v| {
        let kind = v.value("kind").and_then(|k| k.as_str()).unwrap_or_default();
        !matches!(kind, "solid" | "adjustment" | "generator" | "subclip")
    })
}

/// The footage that is meant: what is selected in the project, or what the selected clips show;
/// of parts all of it.
pub(crate) fn meant(session: &EditSession, stage: &Stage, in_project: bool) -> Vec<PrimPath> {
    let clips = session.chosen();
    let t = session.timeline().filter(|_| !in_project);
    let shown = clips.iter().filter_map(|c| t?.clip(c)?.1.source.clone());
    let mut items: Vec<PrimPath> = shown.collect();
    if items.is_empty() {
        items.clone_from(&session.items);
    }
    let mut out = Vec::new();
    for item in items {
        let item = bae_edit::query::whole(stage, &item);
        if is_footage(stage, &item) && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// The items whose files are missing, in the order of the project.
fn missing(cx: &PanelContext<'_>) -> Vec<PrimPath> {
    let found = footage_status::found(cx.resources);
    let all = cx.stage.prims_of(&PrimType::ASSET);
    let all = all.iter();
    all.filter(|i| found.is_missing(i) && is_footage(cx.stage, i))
        .cloned()
        .collect()
}

/// Asks for a file for the item that is meant, and gives it to it. (Nothing is held while that
/// window waits.)
pub(crate) fn run(shared: &SharedEdit, cx: &mut PanelContext<'_>, id: &str) {
    let in_project = cx.panel.kind() == "edit_project";
    let (habits, items) = {
        let mut session = shared.lock();
        session.sync(cx.stage);
        (session.habits, meant(&session, cx.stage, in_project))
    };
    let gone = missing(cx);
    let item = match id {
        // The first of those that are missing, of the selected ones if there are.
        LINK => {
            let own = items.iter().find(|i| gone.contains(i)).cloned();
            let any = || gone.first().filter(|_| items.is_empty()).cloned();
            own.or_else(any)
        }
        _ => items.first().cloned(),
    };
    let Some(item) = item else {
        return cx.notice(match id {
            LINK => "No media is missing.",
            _ => "No clip is selected.",
        });
    };
    let name = offline::file_name(cx.stage, &item);
    let name = name.unwrap_or_else(|| crate::name_of(cx.stage, &item));
    let title = if id == LINK {
        "Link Media"
    } else {
        "Replace Footage"
    };
    let request = OpenRequest {
        title: format!("{} ({name})", tr(title)),
        ..OpenRequest::default()
    };
    let file = SharedFilePicker::open(cx.resources, &request);
    if let Some(file) = file.into_iter().next() {
        give(cx, habits, item, file);
    }
}

/// `item` gets `file`. Where its own is missing, the others that are too are looked for beside it.
fn give(cx: &mut PanelContext<'_>, habits: &Habits, item: PrimPath, file: PathBuf) {
    let Some(actions) = cx.resources.get::<Actions>().cloned() else {
        return;
    };
    let job = Job {
        stage: StageSnapshot::take(cx.stage),
        project: cx.resources.get::<ProjectFile>().and_then(|p| p.get()),
        library: bae_ui_panels::media_library::for_reading(cx.resources),
        defaults: crate::project::defaults(cx, habits),
        item,
        file,
    };
    let work = move || job.run().into_iter().for_each(|inv| actions.send(inv));
    let thread = std::thread::Builder::new().name("link media".into());
    if let Err(why) = thread.spawn(work) {
        cx.notice(why.to_string());
    }
}

struct Job {
    stage: StageSnapshot,
    project: Option<PathBuf>,
    library: Arc<bae_media::MediaLibrary>,
    defaults: ImportDefaults,
    item: PrimPath,
    file: PathBuf,
}

fn notice(text: &str) -> Invocation {
    Invocation::with_params(NOTICE, json!({ "text": text }))
}

impl Job {
    fn run(self) -> Vec<Invocation> {
        let stage = match self.stage.restore() {
            Ok(stage) => stage,
            Err(why) => return vec![notice(&why.to_string())],
        };
        let Some(view) = stage.prim(&self.item) else {
            return Vec::new();
        };
        let own = AssetFile::from_prim(&view);
        let name = offline::file_name(&stage, &self.item);
        let chosen = self.file.file_name().unwrap_or_default().to_string_lossy();
        let same = name.is_some_and(|n| n.eq_ignore_ascii_case(&chosen));
        let mut out = Vec::new();
        let group = UndoGroup::new();
        let mut plan = match self.others(&stage, own.as_ref(), same) {
            Ok(plan) => plan,
            Err(why) => return vec![notice(&why)],
        };
        // (Another file is read as one: its size, its length, its rate.)
        if plan.replaced {
            plan.relinks.retain(|r| r.path != self.item);
            let files = std::slice::from_ref(&self.file);
            let read = bae_ui_panels::import::read(files, None, &self.defaults, &self.library);
            for mut inv in read {
                let Some(file) = inv.params["files"].get_mut(0).map(Json::take) else {
                    out.push(inv);
                    continue;
                };
                let params = json!({
                    "item": self.item, "file": file, "keep_name": same,
                    "keep_interpretation": true, (UNDO_GROUP): group,
                });
                out.push(Invocation::with_params("item.replace_file", params));
            }
        }
        for r in &plan.relinks {
            self.library.invalidate(Path::new(&r.file.original));
        }
        self.library.invalidate(&self.file);
        let others = plan.relinks.iter().filter(|r| r.path != self.item).count();
        if !plan.relinks.is_empty() {
            let params = json!({ "assets": plan.relinks, (UNDO_GROUP): group });
            out.push(Invocation::with_params("asset.set_files", params));
        }
        if others > 0 || !plan.still_missing.is_empty() {
            let said = tr("{found} more files were found. Still missing: {missing}.");
            let said = said.replace("{found}", &others.to_string());
            let left = plan.still_missing.len().to_string();
            out.push(notice(&said.replace("{missing}", &left)));
        }
        out
    }

    /// What of the project is linked with this file: its item, unless that has to be read anew,
    /// and the others that are missing.
    fn others(
        &self,
        stage: &Stage,
        own: Option<&AssetFile>,
        same: bool,
    ) -> Result<RelinkPlan, String> {
        let anew = RelinkPlan {
            replaced: true,
            ..RelinkPlan::default()
        };
        // (Taken from its file it says nothing of where that was.)
        let Some(own) = own else { return Ok(anew) };
        let said = |e: bae_package::PackageError| e.to_string();
        let project = self.project.as_deref();
        let mappings = project.and_then(bae_package::read_manifest);
        let mappings = mappings.map(|m| m.path_mappings).unwrap_or_default();
        let locator = AssetLocator::for_location(project, mappings).map_err(said)?;
        if !locator.locate_recorded(own).is_missing() {
            return Ok(anew);
        }
        let (item, file) = (&self.item, &self.file);
        let plan = match same {
            true => plan_relink_nearby(stage, &locator, item, file, true, None, || false),
            false => plan_others(stage, &locator, item, file, None, || false),
        };
        plan.map_err(said)
    }
}

/// So that somebody writes down which files are missing.
pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    if app.resource::<Arc<Found>>().is_none() {
        app.insert_resource(Arc::new(Found::default()));
    }
}

/// One condition of the Find window: what of an item, how, and what.
struct Asks<'a> {
    column: &'a str,
    how: &'a str,
    what: String,
    exact: bool,
}

impl<'a> Asks<'a> {
    /// The first or the second one. `None`: nothing is asked.
    fn of(params: &'a Json, number: usize, exact: bool) -> Option<Self> {
        let word = |key: &str| params[format!("{key}_{number}")].as_str();
        let what = word("what").filter(|w| !w.is_empty())?;
        Some(Asks {
            column: word("column").unwrap_or("name"),
            how: word("operator").unwrap_or("contains"),
            what: if exact {
                what.to_owned()
            } else {
                what.to_lowercase()
            },
            exact,
        })
    }

    fn is(&self, stage: &Stage, item: &PrimPath) -> bool {
        let own = match self.column {
            "label" => {
                let label = bae_edit::query::label_of(stage, item).checked_sub(1);
                label.and_then(|n| Some(tr(crate::still::LABELS.get(n)?).to_owned()))
            }
            "rate" => {
                let of = bae_edit::query::source(stage, item);
                let rate = of.and_then(|s| s.frame_rate);
                rate.map(|r| format!("{}", (r.as_f64() * 1000.0).round() / 1000.0))
            }
            _ => Some(crate::name_of(stage, item)),
        };
        let Some(own) = own else { return false };
        let own = if self.exact { own } else { own.to_lowercase() };
        match self.how {
            "starts" => own.starts_with(&self.what),
            "ends" => own.ends_with(&self.what),
            "exactly" => own == self.what,
            _ => own.contains(&self.what),
        }
    }
}

/// Find, and Find Next where `params` say nothing: the next item of the project after the
/// selected one is selected, and shown.
pub(crate) fn find(session: &mut EditSession, cx: &mut PanelContext<'_>, params: &Json) {
    if params.get("match").is_some() {
        session.asked.clone_from(params);
    }
    let asked = session.asked.clone();
    let exact = asked["case"] == json!(true);
    let all: Vec<Asks<'_>> = (1..=2).filter_map(|n| Asks::of(&asked, n, exact)).collect();
    if all.is_empty() {
        return cx.invoke(FIND_WINDOW);
    }
    let any = asked["match"] == "any";
    let stage = cx.stage;
    let is = |item: &PrimPath| match any {
        true => all.iter().any(|a| a.is(stage, item)),
        false => all.iter().all(|a| a.is(stage, item)),
    };
    let mut items = bae_motion::items::items(stage);
    items.extend(stage.prims_of(&PrimType::SEQUENCE).iter().cloned());
    let last = items.iter().position(|i| session.items.last() == Some(i));
    let from = last.map_or(0, |i| i + 1);
    let mut next = items[from..].iter().chain(&items[..from]);
    let Some(found) = next.find(|i| is(i)).cloned() else {
        return cx.notice("Nothing in the project is like that.");
    };
    session.items = vec![found.clone()];
    session.reveal = Some(found);
    cx.open_panel("edit_project");
}

/// The Media File Properties panel.
pub(crate) const FACTS: &str = "pr.file_properties";

type Known = (u64, Option<PrimPath>, Vec<(&'static str, String)>);

/// What is known of the item that is selected.
pub(crate) struct Facts {
    session: SharedEdit,
    /// Of which version of the project, and of what.
    known: RefCell<Known>,
}

impl Facts {
    pub fn new(session: SharedEdit) -> Self {
        Facts {
            session,
            known: RefCell::default(),
        }
    }

    fn lines(&self, stage: &Stage) -> std::cell::Ref<'_, Known> {
        let item = {
            let session = self.session.lock();
            let own = meant(&session, stage, false).into_iter().next();
            own.or_else(|| session.items.first().cloned())
        };
        let same = {
            let known = self.known.borrow();
            known.0 == stage.revision() && known.1 == item
        };
        if !same {
            let lines = item.as_ref().map(|i| facts(stage, i));
            let new = (stage.revision(), item, lines.unwrap_or_default());
            *self.known.borrow_mut() = new;
        }
        self.known.borrow()
    }
}

/// Its file, how large it is, and what is in it.
fn facts(stage: &Stage, item: &PrimPath) -> Vec<(&'static str, String)> {
    let item = bae_edit::query::whole(stage, item);
    let mut out = vec![("Name", crate::name_of(stage, &item))];
    let Some(view) = stage.prim(&item) else {
        return out;
    };
    if let Some(file) = AssetFile::from_prim(&view) {
        let ext = Path::new(&file.original).extension();
        let kind = ext.map(|e| e.to_string_lossy().to_uppercase());
        out.push(("Path", file.original.clone()));
        out.extend(kind.map(|k| ("Type", k)));
        if file.size > 0 {
            out.push(("File Size", bae_ui_panels::project::format_bytes(file.size)));
        }
    }
    let size = bae_edit::query::size(stage, &item);
    if let Some(([w, h], aspect)) = size {
        out.push(("Image Size", format!("{w} × {h}")));
        out.push(("Pixel Aspect Ratio", format!("{aspect:.4}")));
    }
    if let Some(of) = bae_edit::query::source(stage, &item) {
        if let Some(rate) = of.frame_rate {
            let fps = (rate.as_f64() * 100.0).round() / 100.0;
            out.push(("Frame Rate", format!("{fps:.2} fps")));
            if let Some(long) = of.duration {
                out.push(("Total Duration", crate::timecode::timecode(rate, long)));
            }
        }
        let heard = if of.sound { "Yes" } else { "No" };
        out.push(("Source Audio", tr(heard).to_owned()));
    }
    let word = |attr: &str| view.value(attr).and_then(|v| v.as_str()).map(str::to_owned);
    out.extend(word("alpha_mode").map(|a| ("Alpha", a)));
    out.extend(word("color_space").map(|c| ("Color Space", c)));
    out
}

impl Side for Facts {
    fn is(&self, _: &PanelContext<'_>, _: &Part) -> Is {
        Is::Now(Value::On(false))
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Value, _: Step) {}

    fn press(&mut self, _: &mut PanelContext<'_>, _: &Part) {}

    fn rows(&self, cx: &PanelContext<'_>, _: &Part) -> usize {
        self.lines(cx.stage).2.len()
    }

    fn row(&self, cx: &PanelContext<'_>, _: &Part, i: usize) -> Row {
        let known = self.lines(cx.stage);
        let (what, says) = &known.2[i];
        Row {
            id: (*what).to_owned(),
            cells: vec![tr(what).into(), says.clone().into()],
            ..Row::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_find_asks() {
        let params = json!({
            "column_1": "name", "operator_1": "starts", "what_1": "Take",
            "column_2": "label", "operator_2": "exactly", "what_2": "", "match": "all",
        });
        let first = Asks::of(&params, 1, false).unwrap();
        assert!(Asks::of(&params, 2, false).is_none());
        let mut stage = Stage::new();
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let commands = bae_model::CommandRegistry::with_builtins();
        for (path, name) in [("/a", "take 1"), ("/b", "A take")] {
            for (id, params) in [
                ("prim.create", json!({"path": path, "prim_type": "Asset"})),
                (
                    "attr.set",
                    json!({"path": path, "attr": "name", "value": {"type": "string", "value": name}}),
                ),
            ] {
                commands.execute(&mut stage, &author, id, params).unwrap();
            }
        }
        let [a, b] = ["/a", "/b"].map(|p| PrimPath::new(p).unwrap());
        assert!(first.is(&stage, &a) && !first.is(&stage, &b));
        let exact = Asks::of(&params, 1, true).unwrap();
        assert!(!exact.is(&stage, &a));
        // What is not a file has no line of one.
        let said: Vec<_> = facts(&stage, &a).into_iter().map(|f| f.0).collect();
        assert!(
            said.contains(&"Name") && !said.contains(&"Path"),
            "{said:?}"
        );
    }
}
