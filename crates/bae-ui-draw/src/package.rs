//! File ▸ Package: the document as an .ai file in a folder of its own, with copies of the pictures
//! that are placed in it, of the fonts of its texts, and a report. The project stays as it is.
// Covers in part: `ai:menu/Package Menu Item`: pictures placed here are in the .ai file itself, so none is linked again; not compared with Illustrator in a window yet

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use bae_draw::query;
use bae_model::{AssetFile, AssetResolver, PrimPath, Stage, Value};
use bae_ui::PanelContext;
use bae_ui::files::ProjectFile;
use bae_ui_panels::table::{Value as Shown, Values, Window};
use serde_json::Value as Json;

use crate::canvas::sources::CanvasSources;
use crate::i18n::tr;
use crate::open::aside;
use crate::save::{lost, original, say};
use crate::screens::clean;
use crate::{info, links, state};

const DIALOG: &str = "ai.package";
/// What OK runs.
pub const RUN: &str = "file.package";

pub fn is_missing(window: &str, control: &str) -> bool {
    window == DIALOG && control == "relink"
}

/// The folder of the project, and in it one called as the document.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != DIALOG {
        return;
    }
    let project = cx.resources.get::<ProjectFile>().and_then(ProjectFile::get);
    let folder = project.and_then(|p| Some(p.parent()?.to_string_lossy().into_owned()));
    // (The one that was chosen before stays.)
    let chosen = values.get("folder").and_then(Shown::text);
    let chosen = chosen.is_some_and(|folder| !folder.is_empty());
    if let Some(folder) = folder.filter(|_| !chosen) {
        values.insert("folder", Shown::Text(folder));
    }
    let drawing = state::of(cx.resources).lock().drawing(cx.stage);
    let info = drawing.and_then(|d| query::drawing_info(cx.stage, &d));
    let name = clean(&info.map(|i| i.name).unwrap_or_default());
    let name = tr("{name} Folder").replace("{name}", &name);
    values.insert("name", Shown::Text(name));
}

/// What is copied, and where to.
struct Job {
    stage: Stage,
    drawing: PrimPath,
    project: ProjectFile,
    original: Result<Option<Vec<u8>>, String>,
    /// The new folder.
    into: PathBuf,
    /// The document's name, as a file can be called.
    name: String,
    links: bool,
    links_folder: bool,
    fonts: bool,
    report: bool,
}

/// [`RUN`].
pub fn start(cx: &mut PanelContext<'_>, params: &Json) {
    let text = |id: &str| params.get(id).and_then(Json::as_str).unwrap_or_default();
    let on = |id: &str| params.get(id).and_then(Json::as_bool) == Some(true);
    let Some(drawing) = state::of(cx.resources).lock().drawing(cx.stage) else {
        return;
    };
    let folder = text("folder").trim();
    if folder.is_empty() {
        return cx.notice(tr("Choose a folder first"));
    }
    let into = Path::new(folder).join(clean(text("name")));
    // (Nothing that is there is written over.)
    if into.exists() {
        let says = tr("{folder} is there already: give it another name.");
        return cx.notice(says.replace("{folder}", &into.to_string_lossy()));
    }
    let info = query::drawing_info(cx.stage, &drawing);
    let job = Job {
        stage: cx.stage.reading_copy(),
        original: original(cx.stage, &drawing, cx.resources),
        project: cx
            .resources
            .get::<ProjectFile>()
            .cloned()
            .unwrap_or_default(),
        into,
        name: clean(&info.map(|i| i.name).unwrap_or_default()),
        links: on("links"),
        links_folder: on("links_folder"),
        fonts: on("fonts"),
        report: on("report"),
        drawing,
    };
    aside(cx.resources, "bae-draw-package", move |actions| {
        let wrong = |e: String| tr("It could not be packaged: {why}").replace("{why}", &e);
        let into = job.into.clone();
        let missing = job.run().map_err(wrong)?;
        let mut says = tr("It is all in {folder}.").replace("{folder}", &into.to_string_lossy());
        if missing > 0 {
            says += " ";
            says += &tr("{n} files were not found; the report says which.")
                .replace("{n}", &missing.to_string());
        }
        say(actions, &says);
        Ok(())
    });
}

/// The PostScript names of the fonts in the texts of `drawing`.
fn fonts(stage: &Stage, drawing: &PrimPath) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut open = query::layers(stage, drawing);
    open.extend(query::symbols(stage, drawing));
    while let Some(art) = open.pop() {
        open.extend(query::artwork(stage, &art));
        let view = stage.prim(&art);
        if let Some(Value::TextDocument(text)) = view.as_ref().and_then(|v| v.value("text:source"))
        {
            out.insert(text.style.font.clone());
            out.extend(text.runs.iter().map(|run| run.style.font.clone()));
        }
    }
    out
}

impl Job {
    /// How many files were not found.
    fn run(self) -> Result<usize, String> {
        let said = |e: std::io::Error| e.to_string();
        let sources = CanvasSources::new(self.project.clone());
        let (original, gone) = match &self.original {
            Ok(original) => (original.as_deref(), None),
            Err(why) => (None, Some(why.as_str())),
        };
        let file = self.into.join(format!("{}.ai", self.name));
        let saved =
            bae_interop_ai::save_drawing_file(&self.stage, &self.drawing, &sources, original);
        let saved = saved.map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&self.into).map_err(said)?;
        std::fs::write(&file, &saved.data).map_err(said)?;
        let mut missing = 0;
        let mut report: Vec<String> = Vec::new();
        report.extend(lost(&file, &saved.lost, gone));

        let base = self.project.get();
        let base = base.and_then(|p| Some(p.parent()?.to_owned()));
        let resolver = AssetResolver::new(base, Vec::new());
        let files: Vec<AssetFile> = links::files(&self.stage, &self.drawing);
        let places: Vec<Option<PathBuf>> = files
            .iter()
            .map(|file| {
                let found = resolver.resolve_recorded(file);
                found.path().map(Path::to_path_buf).filter(|p| p.is_file())
            })
            .collect();
        let mut lines = Vec::new();
        if self.links && !files.is_empty() {
            let to = match self.links_folder {
                true => self.into.join("Links"),
                false => self.into.clone(),
            };
            std::fs::create_dir_all(&to).map_err(said)?;
            // (Two of one name are both there.)
            let names = places.iter().flatten().map(|p| end_of(p));
            let mut taken = vec![end_of(&file)];
            taken.extend(names);
            let mut names = named_once(taken).into_iter().skip(1);
            for place in places.iter().flatten() {
                let name = names.next().unwrap_or_default();
                std::fs::copy(place, to.join(&name)).map_err(said)?;
            }
        }
        for (file, place) in files.iter().zip(&places) {
            let name = file.original.rsplit('/').next().unwrap_or_default();
            lines.push(match place {
                Some(_) => name.to_owned(),
                None => {
                    missing += 1;
                    format!("{name}  — {}", tr("not found"))
                }
            });
        }
        let linked = lines;

        let mut lines = Vec::new();
        let names = fonts(&self.stage, &self.drawing);
        let mut copied = BTreeSet::new();
        for font in &names {
            let place = bae_text::ask_fonts(|fonts| fonts.font_file(font)).map(|(path, _)| path);
            lines.push(match &place {
                Some(place) => format!("{font}  — {}", end_of(place)),
                None => {
                    missing += 1;
                    format!("{font}  — {}", tr("not found"))
                }
            });
            if let Some(place) = place.filter(|p| self.fonts && copied.insert(p.clone())) {
                let to = self.into.join("Fonts");
                std::fs::create_dir_all(&to).map_err(said)?;
                std::fs::copy(&place, to.join(end_of(&place))).map_err(said)?;
            }
        }
        if self.report {
            let mut put = |title: &str, lines: Vec<String>| {
                if !lines.is_empty() {
                    report.push(format!("\n{}", tr(title)));
                    report.extend(lines.into_iter().map(|l| format!("  {l}")));
                }
            };
            let layers = query::layers(&self.stage, &self.drawing);
            let told = |kind: &str| info::told(&self.stage, &self.drawing, layers.clone(), kind);
            put("About the document", told("document"));
            put("Fonts in it", lines);
            put("Placed pictures", linked);
            put("What is in it", told("objects"));
            put("Spot colors in it", told("spot_colors"));
            put("Patterns in it", told("patterns"));
            let name = tr("{name} Report").replace("{name}", &self.name);
            let text = report.join("\n").trim_start().to_owned() + "\n";
            let file = self.into.join(format!("{name}.txt"));
            std::fs::write(file, text).map_err(said)?;
        }
        Ok(missing)
    }
}

fn end_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// File names, each only once; what they end with stays.
fn named_once(names: Vec<String>) -> Vec<String> {
    let split = |name: &String| match name.rsplit_once('.') {
        Some((name, end)) if !name.is_empty() => (name.to_owned(), format!(".{end}")),
        _ => (name.clone(), String::new()),
    };
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    for name in &names {
        let (stem, end) = split(name);
        let is_taken = |new: &str| out.iter().any(|o| o.to_lowercase() == new.to_lowercase());
        let mut new = name.clone();
        let mut n = 2;
        while is_taken(&new) {
            new = format!("{stem}-{n}{end}");
            n += 1;
        }
        out.push(new);
    }
    out
}

pub const ZH: &[(&str, &str)] = &[
    ("{name} Folder", "{name} 文件夹"),
    ("{name} Report", "{name} 报告"),
    ("Choose a folder first", "先选一个文件夹"),
    (
        "{folder} is there already: give it another name.",
        "已经有 {folder} 了：换一个名称。",
    ),
    ("It could not be packaged: {why}", "没有打包成：{why}"),
    ("It is all in {folder}.", "都放进 {folder} 了。"),
    (
        "{n} files were not found; the report says which.",
        "有 {n} 个文件没找到，报告里写着是哪几个。",
    ),
    ("not found", "没找到"),
    ("About the document", "文档"),
    ("Fonts in it", "字体"),
    ("Placed pictures", "置入的图片"),
    ("What is in it", "对象"),
    ("Spot colors in it", "专色"),
    ("Patterns in it", "图案"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use serde_json::json;

    #[test]
    fn a_document_and_its_pictures_go_into_a_folder() {
        let here = std::env::temp_dir().join(format!("bai-package-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&here);
        std::fs::create_dir_all(here.join("other")).unwrap();
        let mut desk = Desk::new(vec![rectangle([0.0, 0.0, 10.0, 10.0], &[])]);
        // Two pictures of one name, and one that is gone.
        let png = crate::export::png(&[255; 16], [2, 2], 72.0).unwrap();
        let files = [
            here.join("a.png"),
            here.join("other/a.png"),
            here.join("b.png"),
        ];
        files.iter().for_each(|f| std::fs::write(f, &png).unwrap());
        let layer = desk.objects[0].parent().unwrap();
        let pictures = files.iter().map(
            |file| json!({"file": file, "at": [0.0, 0.0], "size": [2.0, 2.0], "pixels": [2, 2]}),
        );
        let params = json!({"within": layer, "pictures": pictures.collect::<Vec<_>>()});
        desk.go(|cx| cx.invoke_with("art.place", params));
        std::fs::remove_file(&files[2]).unwrap();
        let job = Job {
            stage: desk.stage.reading_copy(),
            drawing: desk.drawing.clone(),
            project: ProjectFile::default(),
            original: Ok(None),
            into: here.join("out"),
            name: "Card".into(),
            links: true,
            links_folder: true,
            fonts: true,
            report: true,
        };
        assert_eq!(job.run(), Ok(1));
        let out = here.join("out");
        let is = |name: &str| out.join(name).is_file();
        assert!(is("Card.ai") && is("Links/a.png") && is("Links/a-2.png") && !is("Links/b.png"));
        let name = tr("{name} Report").replace("{name}", "Card");
        let report = std::fs::read_to_string(out.join(format!("{name}.txt"))).unwrap();
        assert!(
            report.contains("b.png  — ") && !report.contains("a.png  — "),
            "{report}"
        );
        // The files it took are where they were.
        assert!(files[0].is_file() && files[1].is_file());
        std::fs::remove_dir_all(&here).unwrap();
    }

    #[test]
    fn names_are_there_once() {
        let all = ["a.png", "A.png", "b", "b", ".x", ".x"].map(str::to_owned);
        let once = named_once(all.to_vec());
        assert_eq!(once, ["a.png", "A-2.png", "b", "b-2", ".x", ".x-2"]);
    }
}
