//! File ▸ Save as Illustrator File: a drawing as an .ai file. It is written on another thread from
//! a copy of the project. What cannot be written as it is said first, and then it is only saved
//! when the user still wants that.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_app::Resources;
use bae_blocks::OpenBlocks;
use bae_interop_ai::{Lost, LostKind};
use bae_model::{PrimPath, Stage};
use bae_ui::dialog::{Alert, AlertButton, AlertKind, DialogHost, alert};
use bae_ui::files::{ProjectFile, SaveRequest, SharedFilePicker};
use bae_ui::{Actions, Invocation, PanelContext};
use egui::Id;
use parking_lot::Mutex;
use serde_json::json;

use crate::canvas::sources::CanvasSources;
use crate::i18n::tr;

pub const SAVE: &str = "draw.save_ai";

/// More names than this are not said of one kind.
const NAMES: usize = 3;

/// What is being saved, and what the user is asked about it.
#[derive(Clone, Default)]
pub struct Saving(Arc<Mutex<Option<Doing>>>);

enum Doing {
    /// To this file.
    Writing(PathBuf),
    Asks(Asks),
}

struct Asks {
    file: PathBuf,
    data: Vec<u8>,
    text: String,
}

/// Asks where to, and saves `drawing` there.
pub fn ask(saving: &Saving, cx: &PanelContext<'_>, drawing: &PrimPath) {
    let resources = cx.resources;
    let Some(actions) = resources.get::<Actions>().cloned() else {
        return;
    };
    // (One at a time.)
    match &*saving.0.lock() {
        Some(Doing::Writing(file)) => {
            let text = tr("{file} is still being saved.").replace("{file}", &name(file));
            return say(&actions, &text);
        }
        Some(Doing::Asks(_)) => return,
        None => {}
    }
    let own = bae_draw::query::drawing_info(cx.stage, drawing).map(|d| d.name);
    let project = resources.get::<ProjectFile>().cloned().unwrap_or_default();
    let request = SaveRequest {
        title: tr("Save as Illustrator File").to_owned(),
        filters: vec![("Illustrator".into(), vec!["ai".into()])],
        directory: project.get().and_then(|p| Some(p.parent()?.to_owned())),
        file_name: format!("{}.ai", own.unwrap_or_default()),
    };
    let Some(file) = SharedFilePicker::save(resources, &request) else {
        return;
    };
    let job = Job {
        stage: cx.stage.reading_copy(),
        drawing: drawing.clone(),
        sources: CanvasSources::new(project),
        original: original(cx.stage, drawing, resources),
        file: file.clone(),
    };
    *saving.0.lock() = Some(Doing::Writing(file));
    let done = saving.clone();
    let spawned = std::thread::Builder::new()
        .name("bae-draw-save".into())
        .spawn(move || {
            let next = job.run(&actions);
            *done.0.lock() = next.map(Doing::Asks);
            bae_gpu::warm_up::request_redraw();
        });
    if let Err(e) = spawned {
        tracing::warn!("save: {e}");
        *saving.0.lock() = None;
    }
}

/// The file it was opened from: `Ok(None)`: from none.
pub fn original(
    stage: &Stage,
    drawing: &PrimPath,
    resources: &Resources,
) -> Result<Option<Vec<u8>>, String> {
    let view = stage.prim(drawing);
    let of = view.as_ref().and_then(|v| v.value("ai:of")?.as_str());
    let Some(of) = of else { return Ok(None) };
    let blocks = resources.get::<OpenBlocks>().and_then(OpenBlocks::get);
    let Some(blocks) = blocks else {
        return Err(tr("the original file is not in the project").to_owned());
    };
    let bytes = blocks.originals().read_all(&format!("{of}.ai"));
    bytes.map(Some).map_err(|e| e.to_string())
}

struct Job {
    stage: Stage,
    drawing: PrimPath,
    sources: CanvasSources,
    original: Result<Option<Vec<u8>>, String>,
    file: PathBuf,
}

impl Job {
    /// Writes it, or gives what is to be asked first.
    fn run(self, actions: &Actions) -> Option<Asks> {
        let (stage, drawing) = (&self.stage, &self.drawing);
        let (original, gone) = match self.original {
            Ok(original) => (original, None),
            Err(why) => (None, Some(why)),
        };
        let saved =
            bae_interop_ai::save_drawing_file(stage, drawing, &self.sources, original.as_deref());
        let saved = match saved {
            Ok(saved) => saved,
            Err(e) => {
                failed(actions, &self.file, &e.to_string());
                return None;
            }
        };
        let text = lost(&self.file, &saved.lost, gone.as_deref());
        match text {
            Some(text) => Some(Asks {
                file: self.file,
                data: saved.data,
                text,
            }),
            None => {
                write(actions, &self.file, &saved.data);
                None
            }
        }
    }
}

/// All of it is there, or what was there before.
fn write(actions: &Actions, file: &Path, data: &[u8]) {
    match bae_platform::settings::write_atomic(file, data) {
        Ok(()) => {
            let text = tr("{file} was saved.").replace("{file}", &name(file));
            say(actions, &text);
        }
        Err(e) => failed(actions, file, &e.to_string()),
    }
}

pub fn failed(actions: &Actions, file: &Path, why: &str) {
    tracing::warn!("{}: {why}", name(file));
    let text = tr("{file} could not be saved: {error}");
    let text = text.replace("{file}", &name(file)).replace("{error}", why);
    say(actions, &text);
}

pub fn say(actions: &Actions, text: &str) {
    let notice = bae_ui::action::ids::NOTICE;
    actions.send(Invocation::with_params(notice, json!({ "text": text })));
}

pub fn name(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// What is said before it is saved; `None`: all of it is there. `gone`: why the file it was opened
/// from is not to be had.
pub fn lost(file: &Path, lost: &[Lost], gone: Option<&str>) -> Option<String> {
    let mut kinds: BTreeMap<LostKind, Vec<&str>> = BTreeMap::new();
    for one in lost {
        kinds
            .entry(one.what)
            .or_default()
            .push(one.object.as_deref().unwrap_or_default());
    }
    if kinds.is_empty() && gone.is_none() {
        return None;
    }
    let mut text = tr("Not all of it can be saved in {file}:").replace("{file}", &name(file));
    if let Some(why) = gone {
        let line = tr("What only Illustrator can make is saved as it looks: {why}");
        text += "\n• ";
        text += &line.replace("{why}", why);
    }
    for (kind, objects) in kinds {
        let mut names: Vec<&str> = objects.iter().copied().filter(|n| !n.is_empty()).collect();
        let more = objects.len().saturating_sub(names.len().min(NAMES));
        names.truncate(NAMES);
        text += "\n• ";
        text += &tr(title(kind)).replace("{n}", &objects.len().to_string());
        if !names.is_empty() {
            let mut all = names.join(tr(", "));
            if more > 0 {
                all += tr(" …");
            }
            text += &format!(" ({all})");
        }
    }
    Some(text)
}

fn title(kind: LostKind) -> &'static str {
    match kind {
        LostKind::Text => "{n} texts say what they said",
        LostKind::Placed => "{n} pictures, symbols or effects are as they were",
        LostKind::Paint => "{n} fills or strokes are grey",
        LostKind::Stroke => "{n} strokes have no arrowheads, uneven width or brush",
        LostKind::Look => "The fills and strokes of {n} groups themselves are missing",
        LostKind::Mask => "{n} masks are missing",
        LostKind::Effect => "{n} objects are saved without their effects",
        LostKind::Made => {
            "{n} blends, repeats, envelopes and live paint groups are saved as groups of all that is seen of them"
        }
        LostKind::Document => "Artboards, units, bleed or resolution are as they were",
    }
}

impl DialogHost for Saving {
    fn is_open(&self, _: &Resources) -> bool {
        matches!(*self.0.lock(), Some(Doing::Asks(_)))
    }

    fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        let mut doing = self.0.lock();
        let Some(Doing::Asks(asks)) = &*doing else {
            return;
        };
        // (Enter does nothing that cannot be undone.)
        let buttons = vec![
            AlertButton::new(tr("Cancel")).default().cancel(),
            AlertButton::new(tr("Save Anyway")),
        ];
        let mut asked = Alert::new(AlertKind::Warning, &asks.text, buttons);
        asked.title = "BAI".into();
        let Some(chosen) = alert(ctx, Id::new("save as ai"), &asked) else {
            return;
        };
        let taken = doing.take();
        if let (1, Some(Doing::Asks(asks))) = (chosen, taken)
            && let Some(actions) = cx.resources.get::<Actions>().cloned()
        {
            let write = move || write(&actions, &asks.file, &asks.data);
            let spawned = std::thread::Builder::new().name("bae-draw-save".into());
            if let Err(e) = spawned.spawn(write) {
                tracing::warn!("save: {e}");
            }
        }
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Save as Illustrator File", "存储为 Illustrator 文件"),
    ("{file} was saved.", "{file} 存好了。"),
    ("{file} is still being saved.", "{file} 还在存。"),
    (
        "{file} could not be saved: {error}",
        "{file} 没有存成：{error}",
    ),
    (
        "the original file is not in the project",
        "工程里没有原来的那个文件",
    ),
    (
        "Not all of it can be saved in {file}:",
        "有几样存不进 {file}：",
    ),
    (
        "What only Illustrator can make is saved as it looks: {why}",
        "只有 Illustrator 能做的东西，会存成展开以后的样子：{why}",
    ),
    ("{n} texts say what they said", "{n} 处文字还是原来的内容"),
    (
        "{n} pictures, symbols or effects are as they were",
        "{n} 个图片、符号或带效果的对象还是原来的样子",
    ),
    (
        "{n} strokes have no arrowheads, uneven width or brush",
        "{n} 处描边少了箭头、宽窄变化或画笔",
    ),
    (
        "The fills and strokes of {n} groups themselves are missing",
        "少了 {n} 个编组自己的填色和描边",
    ),
    ("{n} fills or strokes are grey", "{n} 处填色或描边变成灰色"),
    ("{n} masks are missing", "少 {n} 个蒙版"),
    (
        "{n} objects are saved without their effects",
        "{n} 个对象的效果存不进去",
    ),
    (
        "{n} blends, repeats, envelopes and live paint groups are saved as groups of all that is seen of them",
        "{n} 个混合、重复、封套和实时上色组存成了展开后的编组",
    ),
    (
        "Artboards, units, bleed or resolution are as they were",
        "画板、单位、出血或分辨率还是原来的",
    ),
    ("Save Anyway", "仍然存储"),
    (" …", "……"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_lost_is_said_with_names() {
        bae_ui::i18n::set_lang(bae_ui::i18n::Lang::En);
        let file = Path::new("/tmp/a.ai");
        assert_eq!(lost(file, &[], None), None);
        let one = |what, name: &str| Lost {
            what,
            object: (!name.is_empty()).then(|| name.to_owned()),
        };
        let all = [
            one(LostKind::Text, "Title"),
            one(LostKind::Text, ""),
            one(LostKind::Mask, "a"),
            one(LostKind::Mask, "b"),
            one(LostKind::Mask, "c"),
            one(LostKind::Mask, "d"),
        ];
        let said = lost(file, &all, None).unwrap();
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(
            lines,
            [
                "Not all of it can be saved in a.ai:",
                "• 2 texts say what they said (Title …)",
                "• 4 masks are missing (a, b, c …)",
            ]
        );
        assert!(lost(file, &[], Some("gone")).unwrap().contains("gone"));
    }
}
