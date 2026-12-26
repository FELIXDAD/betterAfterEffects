//! Artwork for Illustrator: what Edit ▸ Copy puts on the system clipboard beside BAE's own, and
//! File ▸ Export ▸ Frame as PDF and SVG.
//!
//! The frame is worked out from a copy of the project on a thread of its own; the window gives
//! that only the project's version.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bae_interop_ai::{
    AiDocument, Became, Exported, Note, Picture, Shot, copied_artwork, copied_contents,
    frame_artwork, outlined_in_svg, write_native, write_pdf, write_plain_pdf, write_svg,
};
use bae_model::{PrimPath, PrimType, Stage, Time};
use bae_motion::query;
use bae_ui::action::ids::NOTICE;
use bae_ui::files::{ProjectFile, SaveRequest, SharedFilePicker};
use bae_ui::{Actions, Invocation, PanelContext, tr};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use super::STACK;
use crate::common;
use crate::preview_snapshot::PreviewSnapshot;
use crate::script_services::Desktop;
use crate::session::SharedSession;

/// What was copied, of the comp it is in.
enum What {
    Layers(Vec<PrimPath>),
    /// Masks and shapes of layers.
    Contents(Vec<PrimPath>),
}

/// How many pixels the pictures of one copy may have, and those of a file: a pre-comp can be full
/// of footage, and each takes four bytes several times over.
const COPIED_PIXELS: usize = 60_000_000;
const EXPORTED_PIXELS: usize = 200_000_000;

/// A comp at one time, in a copy of the project that is still to be made.
struct Frame {
    project: PreviewSnapshot,
    comp: PrimPath,
    name: String,
    time: Time,
    desktop: Option<Desktop>,
}

impl Frame {
    fn of(cx: &PanelContext<'_>, session: &SharedSession, comp: PrimPath) -> Option<Self> {
        Some(Frame {
            project: PreviewSnapshot::take(cx.stage),
            name: query::comp_info(cx.stage, &comp)?.name,
            time: session.lock().time(&comp),
            comp,
            desktop: cx.resources.get::<Desktop>().cloned(),
        })
    }

    /// What `make` makes of it, with somebody who draws the layers that are pictures: up to
    /// `most` pixels, and no more once `over` says that nobody wants them.
    fn make(
        &self,
        most: usize,
        over: &dyn Fn() -> bool,
        make: impl FnOnce(
            &bae_anim::EvaluatedComp,
            &mut dyn FnMut(&Shot<'_>) -> Option<Picture>,
        ) -> Exported,
    ) -> Result<Exported, String> {
        let stage = self.project.restore()?;
        let comp = bae_anim::evaluate_comp(&stage, &self.comp, self.time);
        let comp = comp.map_err(|e| e.to_string())?;
        let left = Cell::new(most);
        let mut draw = |shot: &Shot<'_>| {
            if left.get() == 0 || over() {
                return None;
            }
            let picture = self.picture(&stage, shot)?;
            let pixels = picture.pixels.len() / 4;
            // (Whatever comes after one that is too large is not drawn, either.)
            left.set(left.get().saturating_sub(pixels));
            (pixels <= most).then_some(picture)
        };
        Ok(make(&comp, &mut draw))
    }

    fn picture(&self, stage: &Stage, shot: &Shot<'_>) -> Option<Picture> {
        let drawn = self.desktop.as_ref()?.layer(stage, shot);
        let drawn = match drawn {
            Ok(drawn) => drawn,
            Err(why) => {
                tracing::warn!("{} was not drawn for Illustrator: {why}", shot.layer);
                return None;
            }
        };
        let (at, drawn) = super::pictures::trimmed(drawn, false)?;
        Some(Picture {
            at: at.map(|v| v as i32),
            size: drawn.size,
            pixels: drawn.pixels,
        })
    }
}

/// Edit ▸ Copy, after BAE has its own copy: the same for Illustrator, on the system clipboard as
/// soon as it is made. (What has no outlines at all, footage, stays BAE's alone.)
pub(crate) fn copied(cx: &PanelContext<'_>, session: &SharedSession) {
    let asked = Instant::now();
    let (source, ahead, what) = {
        let s = session.lock();
        let Some(source) = s.artwork.source.clone() else {
            return;
        };
        let what = if !s.content_clipboard.is_empty() {
            let of = s.content_clipboard.iter().map(|c| &c.path);
            let outlines = of.filter(|p| has_outlines(cx.stage, p)).cloned();
            What::Contents(outlines.collect())
        } else {
            What::Layers(s.layer_clipboard.iter().map(|l| l.path.clone()).collect())
        };
        (source, s.artwork.ahead.clone(), what)
    };
    let first = match &what {
        What::Layers(l) => l.iter().find(|l| draws_outlines(cx.stage, l)),
        What::Contents(c) => c.first(),
    };
    let comp = first.and_then(|p| query::owning_comp(cx.stage, p));
    let Some(frame) = comp.and_then(|c| Frame::of(cx, session, c)) else {
        return;
    };
    let turn = ahead.turn_to_offer();
    // (All that the window's thread does for it.)
    let window = asked.elapsed();
    let work = move || {
        let began = Instant::now();
        let over = || ahead.turn_to_offer() != turn;
        let made = frame.make(COPIED_PIXELS, &over, |comp, draw| match &what {
            What::Layers(layers) => copied_artwork(comp, &frame.name, layers, draw),
            What::Contents(all) => copied_contents(comp, &frame.name, all),
        });
        let made = match made {
            Ok(made) => made,
            Err(why) => {
                tracing::warn!("nothing for Illustrator on the clipboard: {why}");
                return;
            }
        };
        let objects: usize = layers_of(&made.doc).map(|l| l.items.len()).sum();
        if objects == 0 || over() {
            return;
        }
        let data = [write_native(&made.doc), write_plain_pdf(&made.doc)];
        let ms = began.elapsed().as_millis();
        let put = ahead.offer(turn, &*source, data);
        let all = began.elapsed().as_millis();
        tracing::info!(
            "copied for Illustrator: {objects} objects, {window:.1?} of the window's time, made in \
             {ms} ms, on the clipboard after {all} ms: {put}; {:?}",
            made.notes
        );
    };
    let thread = std::thread::Builder::new().name("copy artwork".into());
    // (Without the thread BAE still has its own copy.)
    let _ = thread.stack_size(STACK).spawn(work);
}

fn layers_of(doc: &AiDocument) -> impl Iterator<Item = &bae_interop_ai::AiLayer> {
    doc.artboards.iter().flat_map(|a| &a.layers)
}

/// Whether the layer is more than a picture.
fn draws_outlines(stage: &Stage, layer: &PrimPath) -> bool {
    let kind = query::layer_kind(stage, layer);
    matches!(
        kind.as_deref(),
        Some("shape" | "text" | "solid" | "pre_comp")
    )
}

/// Whether what is at `path` in a layer is an outline, or has some.
fn has_outlines(stage: &Stage, path: &PrimPath) -> bool {
    let outlines = [
        PrimType::MASK,
        PrimType::SHAPE_GROUP,
        PrimType::PATH,
        PrimType::RECT,
        PrimType::ELLIPSE,
        PrimType::STAR,
    ];
    let prim = stage.prim(path);
    prim.is_some_and(|p| outlines.iter().any(|kind| p.is_a(kind)))
}

/// A file for Illustrator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Format {
    Pdf,
    Svg,
}

impl Format {
    pub fn title(self) -> &'static str {
        match self {
            Format::Pdf => "Export Frame as PDF",
            Format::Svg => "Export Frame as SVG",
        }
    }

    /// The kinds of file, with their extensions. A `.ai` is the same PDF: it opens in
    /// Illustrator when it is double-clicked.
    fn kinds(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Format::Pdf => &[("PDF", "pdf"), ("Adobe Illustrator", "ai")],
            Format::Svg => &[("SVG", "svg")],
        }
    }
}

/// What the user is told where the export is done, by [`exported`].
#[derive(Default, Serialize, Deserialize)]
struct Report {
    title: String,
    message: String,
}

/// File ▸ Export ▸ Frame as PDF / SVG, after its dialog: the open comp at the current time.
/// `params`: `path`, else the user is asked; `outlines`: texts are shapes.
pub(crate) fn export(
    cx: &PanelContext<'_>,
    session: &SharedSession,
    format: Format,
    params: &Json,
) {
    let title = tr(format.title()).to_owned();
    let Some(info) = common::active_comp(cx.stage, session) else {
        crate::dialogs::alert(cx, &title, tr("Open a composition first.").to_owned());
        return;
    };
    let Some(path) = target(cx, params, format, &info.name) else {
        return;
    };
    let Some(frame) = Frame::of(cx, session, info.path) else {
        return;
    };
    let outlines = params["outlines"].as_bool() == Some(true);
    let work = move || {
        let made = frame.make(EXPORTED_PIXELS, &|| false, |comp, draw| {
            frame_artwork(comp, &frame.name, outlines, draw)
        });
        let written = made.and_then(|mut made| {
            let data = match format {
                Format::Pdf => write_pdf(&made.doc),
                Format::Svg => {
                    made.notes.extend(outlined_in_svg(&made.doc));
                    write_svg(&made.doc).into_bytes()
                }
            };
            std::fs::write(&path, data).map_err(|e| e.to_string())?;
            Ok(made.notes)
        });
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let message = match written {
            Ok(notes) if notes.is_empty() => {
                return Err(tr("Exported {file}").replace("{file}", &file));
            }
            Ok(notes) => report(&notes, &file),
            Err(why) => tr("Could not write {path}: {error}")
                .replace("{path}", &path.display().to_string())
                .replace("{error}", &why),
        };
        Ok(Report { title, message })
    };
    // (Without a window there is nobody to wait for it.)
    let Some(actions) = cx.resources.get::<Actions>().cloned() else {
        if let Ok(said) = work() {
            crate::dialogs::alert(cx, &said.title, said.message);
        }
        return;
    };
    let say = move || {
        let said = match work() {
            Ok(said) => Invocation::with_params(crate::actions::ids::FRAME_EXPORTED, json!(said)),
            Err(plain) => Invocation::with_params(NOTICE, json!({ "text": plain })),
        };
        actions.send(said);
    };
    let thread = std::thread::Builder::new().name("export frame".into());
    if let Err(e) = thread.stack_size(STACK).spawn(say) {
        crate::dialogs::alert(cx, tr(format.title()), e.to_string());
    }
}

/// An export is done, and there is something to say about it.
pub(crate) fn exported(cx: &PanelContext<'_>, params: &Json) {
    let said: Report = serde_json::from_value(params.clone()).unwrap_or_default();
    crate::dialogs::alert(cx, &said.title, said.message);
}

/// Where the user wants the file: at first beside the project, named after the comp.
fn target(cx: &PanelContext<'_>, params: &Json, format: Format, name: &str) -> Option<PathBuf> {
    if let Some(path) = params["path"].as_str() {
        return Some(PathBuf::from(path));
    }
    let project = cx.resources.get::<ProjectFile>().and_then(|p| p.get());
    let kinds = format.kinds();
    // (What no system has in names of files.)
    let name = name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-");
    let request = SaveRequest {
        title: tr(format.title()).to_owned(),
        filters: (kinds.iter())
            .map(|(kind, ext)| (tr(kind).to_owned(), vec![(*ext).to_owned()]))
            .collect(),
        directory: project
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned),
        file_name: format!("{name}.{}", kinds[0].1),
    };
    SharedFilePicker::save(cx.resources, &request)
}

/// The layers of `notes` by what became of them.
fn report(notes: &[Note], file: &str) -> String {
    /// Nobody reads more names than this.
    const LISTED: usize = 12;
    let mut out =
        tr("Exported {file}. These layers are not in it as they are here:").replace("{file}", file);
    for what in Became::ALL {
        let mut of: Vec<&str> = Vec::new();
        for note in notes.iter().filter(|n| n.what == *what) {
            if !of.contains(&note.layer.as_str()) {
                of.push(&note.layer);
            }
        }
        if of.is_empty() {
            continue;
        }
        let more = if of.len() > LISTED { ", …" } else { "" };
        of.truncate(LISTED);
        out += &format!("\n\n{}{more}: {}", of.join(", "), tr(what.text()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_are_listed_by_what_became_of_them() {
        let note = |layer: &str, what| Note {
            layer: layer.into(),
            what,
        };
        let notes = [
            note("Glow", Became::PictureOfEffects),
            note("Photo", Became::PictureOfFootage),
            note("Shine", Became::PictureOfEffects),
            note("Glow", Became::PictureOfEffects),
        ];
        let said = report(&notes, "a.pdf");
        assert!(said.contains("\nGlow, Shine: "), "{said}");
        assert!(said.contains("\nPhoto: "), "{said}");
    }
}
