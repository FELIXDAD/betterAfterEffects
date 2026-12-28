//! A binary project keeps its source file and the corresponding BAE model
//! together. Both advance only after a successful replacement.
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use bae_effects::registries::{ae_effect_lookup, param_label_of};
use bae_i18n::tr;
use bae_interop_ae::{EffectLookup, ImportReport, Interchange, aep, export, mogrt};
use bae_model::{Project, Stage};
use bae_package::{AssetLocator, OpenedProject};

use crate::files::{UNREAD_QUESTION, WITHOUT_QUESTION, same_path};
use crate::view::ViewState;

pub struct AepSource {
    path: PathBuf,
    bytes: Vec<u8>,
    model: Interchange,
    /// The After Effects before 26 the file is of ("18.4"), until it is saved.
    older: Option<String>,
    /// Footage that was found beside the file, not where the file says.
    found: aep::FoundFootage,
}

pub type AeRead = (AepSource, ImportReport);

impl AepSource {
    /// The project's file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The older After Effects the file is of ("18.4"). The open project is then one
    /// of After Effects 26 already and, as there, has no file of its own until it is
    /// saved to one: the old one stays as it is.
    pub fn converted(&self) -> Option<&str> {
        self.older.as_deref()
    }

    /// What a converted project is called, as in After Effects: "Film (converted)".
    pub fn converted_name(&self) -> String {
        let stem = self.path.file_stem().unwrap_or_default();
        tr("{name} (converted)").replace("{name}", &stem.to_string_lossy())
    }

    /// Whether `path` is in the folder of the project's file.
    fn is_beside(&self, path: &Path) -> bool {
        let folder = |p: &Path| p.parent().map(Path::to_owned).unwrap_or_default();
        same_path(&folder(&self.path), &folder(path))
    }
}

/// What is saved as an AE project.
#[derive(Clone, Copy)]
pub struct Saving<'a> {
    pub stage: &'a Stage,
    /// Where its files are found from.
    pub base_dir: Option<&'a Path>,
    /// What is open of it. `None`: as in the file it is from.
    pub view: Option<&'a ViewState>,
}

impl<'a> Saving<'a> {
    fn of(project: &'a Project, view: Option<&'a ViewState>) -> Self {
        let (stage, base_dir) = (&project.stage, project.base_dir());
        Self {
            stage,
            base_dir,
            view,
        }
    }
}

/// Writes `project` as the AE project `path`: `source` is the file it was read from or
/// saved to last, and then this one. Nobody is asked about what an AE project cannot
/// have; that is what it returns.
pub fn save_ae(
    project: &Project,
    source: &mut Option<AepSource>,
    path: &Path,
) -> anyhow::Result<Vec<String>> {
    let write = |without| {
        let view = ViewState::saved_in(&project.manifest);
        let what = Saving::of(project, view.as_ref());
        write_aep(what, source.as_ref(), without, path)
    };
    let mut lacks = Vec::new();
    let mut written = write(false);
    let refused = written.as_ref().err();
    let refused = refused.and_then(|e| e.downcast_ref::<AeRefused>());
    if let Some(refused) = refused.filter(|r| r.without.is_some()) {
        lacks.push(refused.left_out(true));
        written = write(true);
    }
    let (saved, notes) = written?;
    *source = Some(saved);
    lacks.extend(notes);
    Ok(lacks)
}

/// Reads the AE project, or the Motion Graphics template, at `path`.
pub fn load_ae(path: &Path, effects: EffectLookup<'_>) -> anyhow::Result<(OpenedProject, AeRead)> {
    let context = || path.display().to_string();
    // A Motion Graphics template: the project in it, unpacked next to it.
    let unpacked = match mogrt::is_template(path) {
        true => Some(mogrt::unpack(path).with_context(context)?),
        false => None,
    };
    let path = unpacked.as_deref().unwrap_or(path);
    let context = || path.display().to_string();
    let bytes = std::fs::read(path).with_context(context)?;
    let input = bae_interop_ae::read_project_bytes(path, &bytes).with_context(context)?;
    let mut project = Project::new();
    let report = bae_interop_ae::open_document_into(&input, path, &mut project.stage, effects)
        .with_context(context)?;
    let mut model = export::export(&project.stage, &Default::default());
    // As it is saved again (`write_aep`): their files are there.
    aep::place_luts(&mut model, path);
    // The comps that were open, as in a project of BAE's own.
    if let Some(view) = ViewState::in_ae(&bytes, &project.stage) {
        view.save_in(&mut project.manifest);
    }
    let source = AepSource {
        path: path.to_owned(),
        older: aep::older(&bytes),
        found: aep::FoundFootage::of(&input, &model),
        bytes,
        model,
    };
    Ok((
        OpenedProject {
            project,
            assets: AssetLocator::default(),
        },
        (source, report),
    ))
}

/// Before an AE project is saved as BAE's own: what BAE did not read of it
/// stays behind in the `.aep`, and the user is told first.
pub fn leave_ae(stage: &Stage) -> anyhow::Result<()> {
    let lines = unread(stage);
    if lines.is_empty() {
        return Ok(());
    }
    let list = grouped_lines(lines.iter().cloned(), REFUSED_LINES, REFUSED_PLACES);
    let head = tr(
        "BAE did not read these from the AE project. They will not be in the saved project, only in the .aep file:",
    );
    Err(AeRefused {
        text: format!("{head}\n{}", list.join("\n")),
        without: Some(lines),
        unread: true,
        older: None,
    }
    .into())
}

/// Writes `what` as the AE project `path`; what to tell the user of it besides. `source` is
/// the file it was read from or saved to last. With `without`, what an AE project cannot have
/// is left out ([`AeRefused`]).
pub fn write_aep(
    what: Saving<'_>,
    source: Option<&AepSource>,
    without: bool,
    path: &Path,
) -> anyhow::Result<(AepSource, Vec<String>)> {
    // Effects BAE has are matched by the registries the effect crates
    // published (as when opening an `.aep`).
    let effects = ae_effect_lookup(&bae_app::Resources::default());
    write_aep_with(what, source, without, path, effects)
}

/// An animation preset (`.ffx`) of `what`, and what of it no AE preset can have,
/// in the UI's language.
pub fn write_preset(
    what: bae_motion::preset_save::ToWrite,
) -> Result<(Vec<u8>, Vec<String>), String> {
    let effects = AppEffects(ae_effect_lookup(&bae_app::Resources::default()));
    let mut model = aep::with_ids(what.doc, None);
    {
        let fonts = bae_text::system_fonts();
        let mut fonts = fonts.lock();
        let fonts = fonts.get_or_insert_with(bae_text::FontSystem::new);
        name_effects_fonts(&mut model.prims, fonts);
        name_fonts_for_ae(&mut model, None, fonts);
    }
    let lines = not_writable(&aep::unwritable(&model, &effects));
    let left_out: Vec<String> = lines.into_iter().map(|(_, what)| what).collect();
    if !left_out.is_empty() {
        model = aep::without_unwritable(&model, &effects);
    }
    let place = (what.comp.as_str(), what.layer.as_str());
    let whole = aep::write_ffx(&model, place, &what.parts, &effects).and_then(|bytes| {
        // Nobody should find out later that something is missing.
        aep::read_ffx(&bytes).map(|_| bytes)
    });
    match whole {
        Ok(bytes) => Ok((bytes, left_out)),
        Err(e) if left_out.is_empty() => Err(e.to_string()),
        Err(_) => Err(left_out.join("\n")),
    }
}

/// Writes a copy of the project for the older After Effects `to`, as `write_aep` does one
/// for 26; what to tell the user of it besides. What `to` has no place for is said before
/// ([`AeRefused`]), and left out with `without`. The open project stays what it is.
pub fn write_older_copy(
    what: Saving<'_>,
    source: Option<&AepSource>,
    without: bool,
    path: &Path,
    to: aep::Older,
) -> anyhow::Result<Vec<String>> {
    let effects = ae_effect_lookup(&bae_app::Resources::default());
    write_older_with(what, source, without, path, to, effects)
}

fn write_older_with(
    what: Saving<'_>,
    source: Option<&AepSource>,
    without: bool,
    path: &Path,
    to: aep::Older,
    effects: impl Fn(&str) -> Option<bae_model::EffectDef> + Sync,
) -> anyhow::Result<Vec<String>> {
    let effects = AppEffects(effects);
    let made = |without| made(what, source, without, path, &effects);
    // What no AE file can have is asked about together with what this one cannot.
    let (mut lines, whole) = match made(without) {
        Ok(whole) => (Vec::new(), whole),
        Err(error) => match error.downcast_ref::<AeRefused>().map(|r| &r.without) {
            Some(Some(lines)) => (lines.clone(), made(true)?),
            _ => return Err(error),
        },
    };
    let (bytes, lost) = aep::for_older(&whole.bytes, to)?;
    let mut notes = whole.notes.clone();
    let kept = |one: &&aep::NotThere| one.what == aep::Newer::MeshKept;
    if lost.iter().any(|one| kept(&one)) {
        let places = lost
            .iter()
            .filter(kept)
            .map(|one| (one.place.clone(), String::new()));
        let places = grouped_lines(places, 1, REFUSED_PLACES).concat();
        notes.push(
            tr("The 3D meshes are in the copy as After Effects 2026 leaves them there; nobody has seen yet whether After Effects {version} opens it: {places}")
                .replace("{version}", to.name())
                .replace("{places}", places.trim_start_matches(": ")),
        );
    }
    let lost = lost.iter().filter(|one| !kept(one));
    lines.extend(lost.map(|one| (one.place.clone(), newer_text(one.what))));
    if !without && !lines.is_empty() {
        let head = tr("After Effects {version} has no place for these:");
        let list = grouped_lines(lines.iter().cloned(), REFUSED_LINES, REFUSED_PLACES);
        return Err(AeRefused {
            text: format!(
                "{}\n{}",
                head.replace("{version}", to.name()),
                list.join("\n")
            ),
            without: Some(lines),
            unread: false,
            older: Some(to),
        }
        .into());
    }
    // Nothing else is missing: read again as any other.
    let back = aep::ReadBack::of(&bytes);
    let missing = back.map_or_else(Some, |back| back.missing(&whole.written, false));
    if let Some(missing) = missing {
        return Err(not_whole(&missing).into());
    }
    whole.write_luts(path)?;
    aep::save_aep(path, &bytes, None).with_context(|| path.display().to_string())?;
    Ok(notes)
}

/// [`write_older_copy`] when nobody is asked: what an AE project of that version cannot
/// have is what it returns.
pub fn save_older_ae(
    project: &Project,
    source: Option<&AepSource>,
    path: &Path,
    to: aep::Older,
) -> anyhow::Result<Vec<String>> {
    let write = |without| {
        let view = ViewState::saved_in(&project.manifest);
        write_older_copy(
            Saving::of(project, view.as_ref()),
            source,
            without,
            path,
            to,
        )
    };
    let mut lacks = Vec::new();
    let mut written = write(false);
    let refused = written.as_ref().err();
    let refused = refused.and_then(|e| e.downcast_ref::<AeRefused>());
    if let Some(refused) = refused.filter(|r| r.without.is_some()) {
        lacks.push(refused.left_out(true));
        written = write(true);
    }
    lacks.extend(written?);
    Ok(lacks)
}

/// What came with a later After Effects than a copy is for, in the UI's language.
fn newer_text(what: aep::Newer) -> String {
    use aep::Newer;
    tr(match what {
        Newer::Displacement => "the displacement of a mesh (After Effects 26 and later)",
        Newer::InvertSlice => "Invert Slice of a mesh (After Effects 26 and later)",
        Newer::Materials => "the materials of a mesh or a 3D model (After Effects 25 and later)",
        Newer::MovieColors => {
            "the colors the movie says it is in, taken for Rec.709 Gamma 2.4 (After Effects 25 and later)"
        }
        Newer::ShadowColor => "the color of its shadows (After Effects 24 and later)",
        Newer::EnvironmentLight => {
            "an environment light, an empty layer in its place (After Effects 24 and later)"
        }
        Newer::Model => "a 3D model, an empty layer in its place (After Effects 24 and later)",
        Newer::Mesh | Newer::MeshKept => {
            "a 3D mesh, an empty layer in its place (After Effects 26 and later)"
        }
        Newer::Advanced3d => {
            "the Advanced 3D renderer, Classic 3D in its place (After Effects 24 and later)"
        }
    })
    .to_owned()
}

/// Refused as something of the project would not be in the file.
fn not_whole(missing: &aep::Missing) -> AeRefused {
    tracing::error!("not all of it is in the AE file: {missing:?}");
    let text = tr("Not all of the project would be in the AE file, so it was not saved ({what}). Save it as a .bae project.")
        .replace("{what}", &missing_text(missing));
    AeRefused {
        text,
        without: None,
        unread: false,
        older: None,
    }
}

fn write_aep_with(
    what: Saving<'_>,
    source: Option<&AepSource>,
    without: bool,
    path: &Path,
    effects: impl Fn(&str) -> Option<bae_model::EffectDef> + Sync,
) -> anyhow::Result<(AepSource, Vec<String>)> {
    let made = made(what, source, without, path, &AppEffects(effects))?;
    made.write_luts(path)?;
    let source = source.filter(|s| aep::is_aep(&s.bytes));
    let expected = source
        .filter(|s| same_path(&s.path, path))
        .map(|s| s.bytes.as_slice());
    let backup =
        aep::save_aep(path, &made.bytes, expected).with_context(|| path.display().to_string())?;
    let mut notes = made.notes;
    if made.anew
        && let Some(old) = backup.as_deref().or(source.map(|s| s.path.as_path()))
    {
        let old = old.file_name().unwrap_or(old.as_os_str());
        notes.push(
            tr("Saved. The AE project was written anew this time: what BAE does not know of the old file is only in “{file}”.")
                .replace("{file}", &old.to_string_lossy()),
        );
    }
    let saved = AepSource {
        path: path.to_owned(),
        bytes: made.bytes,
        model: made.model,
        older: None,
        found: match source {
            Some(source) if source.is_beside(path) => source.found.clone(),
            _ => Default::default(),
        },
    };
    Ok((saved, notes))
}

/// A project as an AE file, not written yet.
struct Made {
    bytes: Vec<u8>,
    model: Interchange,
    /// `model` without what is not in `bytes`.
    written: Interchange,
    notes: Vec<String>,
    luts: Vec<(PathBuf, Vec<u8>)>,
    /// It was not put into the file it is from.
    anew: bool,
}

impl Made {
    /// The files the project at `path` needs beside it.
    fn write_luts(&self, path: &Path) -> anyhow::Result<()> {
        for (at, lut) in &self.luts {
            let folder = at.parent().unwrap_or(path);
            std::fs::create_dir_all(folder)
                .and_then(|()| std::fs::write(at, lut))
                .with_context(|| at.display().to_string())?;
        }
        Ok(())
    }
}

fn made(
    what: Saving<'_>,
    source: Option<&AepSource>,
    without: bool,
    path: &Path,
    effects: &AppEffects<impl Fn(&str) -> Option<bae_model::EffectDef> + Sync>,
) -> anyhow::Result<Made> {
    let Saving {
        stage,
        base_dir,
        view,
    } = what;
    let options = export::ExportOptions {
        project_dir: base_dir.map(Path::to_owned),
        ..Default::default()
    };
    // What is new gets AE's ids here, the same ones at the next save.
    let source = source.filter(|s| aep::is_aep(&s.bytes));
    let mut model = aep::with_ids(
        export::export(stage, &options),
        source.map(|s| (&s.model, &s.bytes[..])),
    );
    let name_fonts = |model: &mut Interchange| {
        let fonts = bae_text::system_fonts();
        let mut fonts = fonts.lock();
        let fonts = fonts.get_or_insert_with(bae_text::FontSystem::new);
        name_effects_fonts(&mut model.prims, fonts);
        name_fonts_for_ae(model, source, fonts)
    };
    let mut unknown_fonts = name_fonts(&mut model);
    if !unknown_fonts.is_empty() && !bae_text::fonts_are_known() {
        // BAE was opened just now. After Effects finds a font by its name in the file, so it
        // has to be right: this one waits, in the window, too.
        bae_text::read_font_names();
        unknown_fonts = name_fonts(&mut model);
    }
    let luts = aep::place_luts(&mut model, path);
    let mut notes = Vec::new();
    if !unknown_fonts.is_empty() {
        notes.push(
            tr("Saved. These fonts are not on this computer; their names are in the AE file as they were: {fonts}. After Effects may show others.")
                .replace("{fonts}", &unknown_fonts.join(", ")),
        );
    }
    let documents = documents(stage);
    let mut anew = false;
    let mut written = None;
    // The file as it is opened again, where it is another one.
    let mut back = None;
    let mut bytes = match source {
        Some(prev)
            if prev.older.is_none()
                && (without || documents.is_empty())
                && prev.model.prims == model.prims
                && prev.model.report.unsupported == model.report.unsupported =>
        {
            prev.bytes.clone()
        }
        _ => {
            ask_plug_ins(stage, effects);
            // The changes, put into the file as AE wrote it (one of an older
            // AE: as AE 26 does). Where that cannot be done, or something of
            // the project is not there when it is read again, the whole
            // project anew: without what BAE does not know of the file, but
            // saved.
            let edited = source.and_then(|prev| {
                let edited = aep::encode_edits(&prev.bytes, &prev.model, &model, effects);
                let whole = edited.map_err(|e| e.to_string()).and_then(|bytes| {
                    let read = aep::ReadBack::of(&bytes);
                    let read = read.and_then(|back| match back.missing(&model, true) {
                        Some(missing) => Err(missing),
                        None => Ok(back),
                    });
                    let read = read.map_err(|missing| format!("{missing:?}"))?;
                    Ok((bytes, read))
                });
                whole
                    .inspect_err(|e| {
                        tracing::warn!("not put into the AE file, written anew: {e}");
                    })
                    .ok()
            });
            // What no AE file can have; a new file more than a changed one.
            if !without {
                let mut lines = not_exported(&model);
                lines.extend(documents);
                if edited.is_none() {
                    lines.extend(not_writable(&aep::unwritable(&model, effects)));
                    lines.extend(not_writable(&aep::unread(&model)));
                }
                if !lines.is_empty() {
                    return Err(refused(lines).into());
                }
            }
            match edited {
                Some((bytes, read)) => {
                    back = Some(read);
                    bytes
                }
                None => {
                    anew = source.is_some();
                    if without {
                        written = Some(aep::without_unwritable(&model, effects));
                    }
                    let model = written.as_ref().unwrap_or(&model);
                    let bytes = aep::encode(model, effects)?;
                    // Nothing is replaced by a file that lacks a comp, a
                    // layer, an effect, a mask or a shape.
                    let read = aep::ReadBack::of(&bytes);
                    let whole = read.and_then(|back| match back.missing(model, false) {
                        Some(missing) => Err(missing),
                        None => Ok(back),
                    });
                    if let Err(missing) = &whole {
                        return Err(not_whole(missing).into());
                    }
                    back = whole.ok();
                    if let Some(missing) = back.as_ref().and_then(|b| b.missing(model, true)) {
                        tracing::error!("not all keyframes are in the AE file: {missing:?}");
                        notes.push(
                            tr("Saved, but some keyframes are not in the AE file ({what}). Save a .bae project too, to keep them.")
                                .replace("{what}", &missing_text(&missing)),
                        );
                    }
                    bytes
                }
            }
        }
    };
    // What BAE wrote before 0.2 opens in AE once saved again.
    if let Some(mended) = aep::mended(&bytes) {
        bytes = mended;
    }
    // The fonts of BAE's texts as AE finds them.
    let found = {
        let fonts = bae_text::system_fonts();
        let mut fonts = fonts.lock();
        let fonts = fonts.get_or_insert_with(bae_text::FontSystem::new);
        aep::with_font_records(&bytes, &mut |name| font_record(fonts, name))
    };
    if let Some(found) = found {
        bytes = found;
    }
    if let Some(back) = back {
        bytes = back.with_path_names(&model, bytes);
    }
    if let Some(open) = view.and_then(|v| aep::with_open_comps(&bytes, &v.for_ae(stage, &model))) {
        bytes = open;
    }
    // In another folder it is not found by being beside the project any more.
    let elsewhere = source.filter(|s| !s.is_beside(path));
    if let Some(placed) = elsewhere.and_then(|s| s.found.placed(&bytes, path)) {
        bytes = placed;
    }
    Ok(Made {
        written: written.unwrap_or_else(|| model.clone()),
        bytes,
        model,
        notes,
        luts,
        anew,
    })
}

/// Every text of `model` as After Effects finds its fonts
/// ([`bae_text::name_fonts`]): by PostScript names, not families' (`Arial`, as
/// text had it up to BAE 0.2.0 when no font was chosen), and each character
/// under a font that has it. A text that is as it was in the AE file
/// (`source`) stays so, whatever fonts are here, unless BAE wrote it there by
/// 0.2.0's names. Returns the names no font here has that are not in the AE
/// file already, for the user to know of.
fn name_fonts_for_ae(
    model: &mut Interchange,
    source: Option<&AepSource>,
    fonts: &mut bae_text::FontSystem,
) -> Vec<String> {
    // Of a text what its fonts' names are for.
    let named = |doc: &bae_model::TextDocument| {
        let text = doc.text.replace('\r', "\n");
        let runs = doc.runs.iter().map(|r| (r.start, r.style.font.clone()));
        let fonts: Vec<_> = std::iter::once((0, doc.style.font.clone()))
            .chain(runs)
            .collect();
        (text, fonts)
    };
    let whole = |doc: &bae_model::TextDocument| serde_json::to_string(doc).unwrap_or_default();
    let mut as_it_was = std::collections::HashSet::new();
    if let Some(source) = source {
        let texts = aep::plainly_named_texts(&source.bytes);
        let ours: std::collections::HashSet<_> = texts.iter().map(named).collect();
        each_text(&mut source.model.prims.clone(), &mut |doc| {
            if !ours.contains(&named(doc)) {
                as_it_was.insert(whole(doc));
            }
        });
    }
    let mut unknown = std::collections::BTreeSet::new();
    each_text(&mut model.prims, &mut |doc| {
        if as_it_was.contains(&whole(doc)) {
            return;
        }
        bae_text::name_fonts(fonts, doc, |font| {
            unknown.insert(font.to_owned());
        });
    });
    let before = source.map(|s| &s.model);
    if let Some(before) = before.filter(|_| !unknown.is_empty()) {
        each_text(&mut before.prims.clone(), &mut |doc| {
            unknown.remove(&doc.style.font);
            doc.runs.iter().for_each(|r| {
                unknown.remove(&r.style.font);
            });
        });
    }
    unknown.into_iter().collect()
}

/// Basic Text and Path Text have one font for all of their text, by its PostScript
/// name: where it lacks a character (Chinese in Arial), the font BAE shows that
/// one with. After Effects 26.2.1 reads the bytes of such a text as the font's
/// language, so Chinese in Arial is other letters there.
fn name_effects_fonts(trees: &mut [bae_model::PrimTree], fonts: &mut bae_text::FontSystem) {
    use bae_model::Value;
    use bae_model::effect::param_attr;
    // Their parameters in BAE, which AE has not.
    let (text, font) = (param_attr(101), param_attr(102));
    for tree in trees {
        name_effects_fonts(&mut tree.children, fonts);
        let string = |attr: &str| tree.spec.attrs.get(attr)?.value.as_ref()?.as_str();
        if !matches!(
            string("match_name"),
            Some("ADBE Basic Text2" | "ADBE Path Text")
        ) {
            continue;
        }
        let (Some(text), Some(named)) = (string(&text), string(&font)) else {
            continue;
        };
        let mut doc = bae_model::TextDocument::new(text, named, 40.);
        bae_text::name_fonts(fonts, &mut doc, |_| {});
        let other = doc.runs.iter().map(|r| &r.style.font);
        let other = other.into_iter().find(|f| **f != doc.style.font);
        let name = other.unwrap_or(&doc.style.font).clone();
        if let Some(attr) = tree.spec.attrs.get_mut(&font) {
            attr.value = Some(Value::String(name));
        }
    }
}

/// What AE's records say of the installed font `name`.
fn font_record(fonts: &mut bae_text::FontSystem, name: &str) -> Option<aep::FontRecord> {
    Some(aep::FontRecord {
        kind: fonts.cool_type(name)?,
        axes: fonts.design_vector(name),
    })
}

/// Every text in `trees`, keyframes and published ones too.
pub fn each_text(
    trees: &mut [bae_model::PrimTree],
    f: &mut impl FnMut(&mut bae_model::TextDocument),
) {
    for tree in trees {
        for attr in tree.spec.attrs.values_mut() {
            let keys = attr.keyframes.values_mut().map(|k| &mut k.value);
            for value in attr.value.iter_mut().chain(keys) {
                if let bae_model::Value::TextDocument(doc) = value {
                    f(doc);
                }
            }
        }
        each_text(&mut tree.children, f);
    }
}

/// BAE's effect definitions (the registries the effect crates published),
/// and the names AE shows for each of its effects that is not renamed (in
/// English and in Chinese).
struct AppEffects<F>(F);

impl<F: Fn(&str) -> Option<bae_model::EffectDef>> aep::EffectDefs for AppEffects<F> {
    fn def(&self, match_name: &str) -> Option<bae_model::EffectDef> {
        (self.0)(match_name)
    }
    fn default_names(&self, match_name: &str) -> Vec<String> {
        bae_catalog::ae_effects()
            .iter()
            .filter(|e| e.match_name == match_name)
            .flat_map(|e| [e.name.to_owned(), e.name_zh.to_owned()])
            .collect()
    }
    fn new_state(&self, match_name: &str) -> Option<Vec<u8>> {
        // (Read by now, wherever the scan is.)
        self.def(match_name)?;
        bae_aex::effect::dialog::new_state(match_name)
    }
    fn as_ae_keeps(
        &self,
        match_name: &str,
        effect: &bae_model::PrimSpec,
    ) -> Vec<(u32, bae_model::Value)> {
        bae_effects::as_ae_keeps(match_name, &|id| {
            let a = effect.attrs.get(&bae_model::effect::param_attr(id))?;
            a.value.clone().filter(|_| a.keyframes.is_empty())
        })
    }
}

/// Asks the plug-ins of the effects that have nothing of their plug-in's own
/// yet what a new one has, a few at once: one after another, the first save with
/// ten of Sapphire's took seconds.
fn ask_plug_ins(stage: &bae_model::Stage, effects: &(impl aep::EffectDefs + Sync)) {
    const AT_ONCE: usize = 4;
    let mut names = std::collections::BTreeSet::new();
    for path in stage.traverse() {
        if let Some(effect) = stage.prim(&path)
            && effect.is_a(&bae_model::PrimType::EFFECT)
            && effect.value(bae_model::effect::STATE_ATTR).is_none()
            && let Some(name) = effect.value("match_name").and_then(|v| v.as_str())
        {
            names.insert(name.to_owned());
        }
    }
    let workers = names.len().min(AT_ONCE);
    let names = std::sync::Mutex::new(names.into_iter());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let name = names.lock().unwrap().next();
                    let Some(name) = name else { break };
                    effects.new_state(&name);
                }
            });
        }
    });
}

/// "Save as AE project" refused, with what and where in the UI's language
/// (the save dialog shows it as it is).
#[derive(Clone, Debug)]
pub struct AeRefused {
    pub text: String,
    /// It can be saved without these (`without` of [`write_aep`]): where and
    /// what.
    pub without: Option<Vec<(String, String)>>,
    /// They were not read from the AE project, which is saved as another now.
    pub unread: bool,
    /// They are for a copy for this older After Effects.
    pub older: Option<aep::Older>,
}

/// What a file lacks, in the UI's language: `Comp › Layer: effects 2 / 3`.
fn missing_text(missing: &aep::Missing) -> String {
    let what = match missing.what {
        "comps" => tr("comps"),
        "layers" => tr("layers"),
        "effects" => tr("effects"),
        "masks" => tr("masks"),
        "shapes" => tr("shapes"),
        "animators" => tr("text animators"),
        "keyframes" => tr("keyframes"),
        _ => return tr("the file cannot be read again").to_owned(),
    };
    let (is, should) = missing.count;
    let place = match missing.place.as_str() {
        "" => String::new(),
        place => format!("{place}: "),
    };
    format!("{place}{what} {is} / {should}")
}

impl AeRefused {
    /// The question with which it is saved all the same.
    pub fn question(&self) -> String {
        let question = match self.unread {
            true => UNREAD_QUESTION,
            false => WITHOUT_QUESTION,
        };
        format!("{}\n\n{}", self.text, tr(question))
    }

    /// After it was saved without: what is not in the file, for the status
    /// bar (`all`: every place, for a script or an agent).
    pub fn left_out(&self, all: bool) -> String {
        let (kinds, places) = if all {
            (usize::MAX, usize::MAX)
        } else {
            (REFUSED_LINES, REFUSED_PLACES)
        };
        let lines = self.without.iter().flatten().cloned();
        let lines = grouped_lines(lines, kinds, places);
        let head = match (self.older, self.unread) {
            (Some(older), _) => tr(
                "Saved. After Effects {version} has no place for these, they are only in the open project:",
            )
            .replace("{version}", older.name()),
            (None, true) => tr(
                "Saved. BAE did not read these from the AE project, they are only in the .aep file:",
            )
            .to_owned(),
            (None, false) => tr(
                "Saved. An AE project has no place for these, they are only in the open project:",
            )
            .to_owned(),
        };
        format!("{head}\n{}", lines.join("\n"))
    }
}

impl std::fmt::Display for AeRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for AeRefused {}

const DOCUMENT: &str =
    "a document, which After Effects does not have (layers that show it are missing footage there)";

/// What the export found no place for in an AE file (its report), with
/// where it is; the report's own words go to the log.
fn not_exported(model: &Interchange) -> Vec<(String, String)> {
    let items = &model.report.unsupported;
    for i in items {
        tracing::warn!(
            code = %i.code,
            path = i.path.as_deref().unwrap_or(""),
            attr = i.attr.as_deref().unwrap_or(""),
            match_name = i.match_name.as_deref().unwrap_or(""),
            "not saved as AE: {}",
            i.message.as_deref().unwrap_or("")
        );
    }
    let line = |i: &bae_interop_ae::ReportItem| {
        let what = i
            .attr
            .as_deref()
            .or(i.match_name.as_deref())
            .unwrap_or(&i.code);
        (
            place(model, i.path.as_deref().unwrap_or("")),
            tr("“{what}”, which an AE project has no place for").replace("{what}", what),
        )
    };
    items.iter().map(line).collect()
}

/// The photo documents and drawings of the project, by name: they are in no AE file, and layers
/// that show them have no source there.
fn documents(stage: &Stage) -> Vec<(String, String)> {
    let kinds = [bae_model::PrimType::PHOTO, bae_model::PrimType::DRAWING];
    let all = kinds.iter().flat_map(|kind| stage.prims_of(kind).to_vec());
    let line = |path: bae_model::PrimPath| {
        let name = bae_motion::query::display_name_of(stage, &path);
        (name, tr(DOCUMENT).to_owned())
    };
    all.map(line).collect()
}

/// Refused for `lines`: where and what.
fn refused(lines: Vec<(String, String)>) -> AeRefused {
    let text = format!(
        "{}\n{}",
        tr("This project cannot be saved as an AE project yet. Not supported:"),
        grouped_lines(lines.iter().cloned(), REFUSED_LINES, REFUSED_PLACES).join("\n")
    );
    AeRefused {
        text,
        without: Some(lines),
        unread: false,
        older: None,
    }
}

/// What BAE did not read of the AE project `stage` was opened from: where and
/// what.
fn unread(stage: &bae_model::Stage) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    let mut add = |prim: &bae_model::PrimPath, place: String| {
        let prim = stage.prim(prim);
        let noted = prim.as_ref().and_then(|p| p.value(aep::UNREAD)?.as_str());
        let noted = noted.unwrap_or_default().lines();
        lines.extend(noted.map(|what| (place.clone(), format!("“{what}”"))));
    };
    for comp in bae_motion::query::comps(stage) {
        let name = bae_motion::query::display_name_of(stage, &comp);
        add(&comp, name.clone());
        for layer in bae_motion::query::comp_layers(stage, &comp) {
            let layer_name = bae_motion::query::display_name_of(stage, &layer);
            add(&layer, format!("{name} › {layer_name}"));
        }
    }
    lines
}

/// Where a prim of `model` is, by name: "Comp › Layer › Effect" (a comp or
/// footage item alone by its name).
fn place(model: &Interchange, path: &str) -> String {
    let mut names = Vec::new();
    let mut level: &[bae_model::PrimTree] = &model.prims;
    let mut segments = path.trim_start_matches('/').split('/');
    while let Some(group) = segments.next() {
        let Some(folder) = level.iter().find(|t| t.name == group) else {
            break;
        };
        let Some(prim) = segments
            .next()
            .and_then(|n| folder.children.iter().find(|t| t.name == n))
        else {
            break;
        };
        names.push(
            match prim.spec.attrs.get("name").and_then(|a| a.value.as_ref()) {
                Some(bae_model::Value::String(n)) => n.clone(),
                _ => prim.name.clone(),
            },
        );
        level = &prim.children;
    }
    if names.is_empty() {
        path.to_owned()
    } else {
        names.join(" › ")
    }
}

/// What a new `.aep` cannot carry yet, in the UI's language: where and what.
fn not_writable(items: &[aep::NotWritable]) -> Vec<(String, String)> {
    let line = |i: &aep::NotWritable| (i.place.clone(), unwritable_text(&i.what));
    items.iter().map(line).collect()
}

/// The lines listed at most.
const REFUSED_LINES: usize = 10;
/// The places named on a line at most.
const REFUSED_PLACES: usize = 3;

/// One line per kind of content (in the order first found) with the places
/// it is in (`named` of them); past `kinds` lines, how many places are left.
fn grouped_lines(
    items: impl IntoIterator<Item = (String, String)>,
    kinds: usize,
    named: usize,
) -> Vec<String> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (place, what) in items {
        match groups.iter_mut().find(|g| g.0 == what) {
            Some(g) => g.1.push(place),
            None => groups.push((what, vec![place])),
        }
    }
    let mut lines = Vec::new();
    let mut left = 0;
    for (n, (what, places)) in groups.iter().enumerate() {
        if n >= kinds {
            left += places.len();
            continue;
        }
        let more = places.len().saturating_sub(named);
        let mut places = places[..places.len() - more].join(", ");
        if more > 0 {
            places = tr("{places} and {n} more")
                .replace("{places}", &places)
                .replace("{n}", &more.to_string());
        }
        lines.push(format!("{what}: {places}"));
    }
    if left > 0 {
        lines.push(tr("{n} more places").replace("{n}", &left.to_string()));
    }
    lines
}

fn unwritable_text(what: &aep::Unwritable) -> String {
    use aep::Unwritable;
    match what {
        Unwritable::LayerKind(k) => tr("a layer of kind {kind}").replace("{kind}", k),
        Unwritable::EffectParameter {
            effect,
            match_name,
            id,
            name,
        } => {
            let shown = param_label_of(match_name, *id);
            let shown = shown.filter(|n| !n.trim().is_empty());
            tr("“{parameter}” of the effect “{effect}”")
                .replace("{effect}", effect)
                .replace("{parameter}", shown.as_deref().unwrap_or(name))
        }
        Unwritable::UnknownEffect(e) => {
            tr("the effect “{effect}”, which BAE does not know yet").replace("{effect}", e)
        }
        Unwritable::UnknownLayout(e) => {
            tr("the effect “{effect}” (After Effects keeps it in a form BAE cannot write yet)")
                .replace("{effect}", e)
        }
        Unwritable::NoPlugIn(e) => {
            tr("the effect “{effect}” (its plug-in is not on this computer, so its parameters cannot be saved)")
                .replace("{effect}", e)
        }
        Unwritable::WorkingGamma => tr("a working gamma other than 2.2 and 2.4").to_owned(),
        Unwritable::WorkingSpace(s) => tr("the working space {name}").replace("{name}", s),
        Unwritable::EssentialGraphics => tr("Essential Graphics").to_owned(),
        Unwritable::LayerStyles => {
            tr("layer styles read from an AE project (BAE does not take them over yet)").to_owned()
        }
        Unwritable::BlendIf => {
            tr("the Blend If ranges of the layer styles (from a PSD file)").to_owned()
        }
        Unwritable::StyleParameter(s) => {
            tr("a parameter of the layer style “{style}”").replace("{style}", &style_name(s))
        }
        Unwritable::LayerContent(g) => tr("content of kind {kind}").replace("{kind}", g),
        Unwritable::NotRead(p) => {
            tr("“{what}”, which BAE did not read from the AE project it is from")
                .replace("{what}", p)
        }
    }
}

/// A layer style's name (`Unwritable` names it in English) in the UI's
/// language.
fn style_name(english: &str) -> String {
    let zh = bae_i18n::lang() == bae_i18n::Lang::Zh;
    bae_model::layer_styles::GROUPS
        .iter()
        .find(|g| g.name == english)
        .map_or(english, |g| if zh { g.zh } else { g.name })
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each of AE's own effects BAE has can be written as AE's: BAE's
    /// definition has each parameter AE has, of a kind that carries AE's
    /// (`aep::missing_ae_params`).
    #[test]
    fn bae_defines_every_parameter_of_aes_own_effects() {
        let mut missing: Vec<(String, Vec<u32>)> = bae_effects::builtins()
            .iter()
            .map(|b| b.registered_def())
            .map(|d| {
                (
                    d.match_name.clone(),
                    aep::missing_ae_params(&d.match_name, &d),
                )
            })
            .filter(|(_, m)| !m.is_empty())
            .collect();
        missing.sort();
        assert_eq!(missing, [], "{missing:?}");
    }

    /// The data of Lumetri's custom parameters in `file` (an `.aep`), effect by
    /// effect: what follows each parameter's name on a layer.
    fn lumetri_data(file: &[u8]) -> Vec<std::collections::BTreeMap<u32, Vec<u8>>> {
        let find = |from: usize, what: &[u8]| {
            let at = file[from..].windows(what.len()).position(|w| w == what);
            at.map(|i| from + i)
        };
        let mut out: Vec<std::collections::BTreeMap<u32, Vec<u8>>> = Vec::new();
        let mut at = 0;
        while let Some(name) = find(at, b"tdmn\0\0\0\x28ADBE Lumetri-") {
            at = name + 48;
            let id = std::str::from_utf8(&file[name + 21..name + 25]).unwrap();
            let id = id.parse().unwrap();
            // In an effect's definition a `pard` follows.
            if !file[at..].starts_with(b"LIST") {
                continue;
            }
            if id == 0 {
                out.push(Default::default());
            }
            let next = find(at, b"tdmn").unwrap_or(file.len());
            if let Some(data) = find(at, b"aRbsaRbp").filter(|d| *d < next) {
                let size = u32::from_be_bytes(file[data + 8..data + 12].try_into().unwrap());
                let data = &file[data + 12..][..size as usize];
                out.last_mut().unwrap().insert(id, data.to_vec());
            }
        }
        out
    }

    /// Lumetri's curves, wheels, HSL key, LUT menus and colour space
    /// (`lumetri.aep`, made by After Effects 26.2.1 and `build_lumetri.py`) are
    /// BAE's values when read, and the same data again in a new AE project.
    #[test]
    fn lumetris_own_data_is_read_and_written_as_ae_has_it() {
        use bae_model::Value;
        use bae_motion::query;
        let packed = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-ae/tests/aep/lumetri.aep.gz"
        );
        let mut theirs = Vec::new();
        let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(packed).unwrap());
        std::io::Read::read_to_end(&mut packed, &mut theirs).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("lumetri.aep");
        std::fs::write(&file, &theirs).unwrap();
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        let (opened, _) = load_ae(&file, &defs).unwrap();
        let stage = &opened.project.stage;
        let comp = &query::comps(stage)[0];
        let param = |layer: &str, id: u32| {
            let named = |l: &bae_model::PrimPath| {
                stage
                    .prim(l)
                    .unwrap()
                    .value("name")
                    .and_then(|n| n.as_str())
                    == Some(layer)
            };
            let layer = query::comp_layers(stage, comp).into_iter().find(named);
            let effects = bae_model::PrimPath::new(&format!("{}/effects", layer.unwrap())).unwrap();
            let effect = stage.children(&effects)[0].clone();
            let value = stage.prim(&effect).unwrap();
            value.value(&bae_model::effect::param_attr(id)).cloned()
        };
        let list = |v: &[f64]| Some(Value::FloatList(v.to_vec()));
        let red_and_master = [
            [0., 0., 0.05],
            [0., 0.4, 0.6],
            [0., 1., 0.95],
            [1., 0., 0.],
            [1., 0.5, 0.72],
            [1., 1., 1.],
        ];
        assert_eq!(
            param("red and master curve", 39),
            list(red_and_master.as_flattened())
        );
        let hue_sat = [0., 0.1, 0.5, 0., 0.333, 0.75, 0., 0.667, 0.5];
        assert_eq!(param("hue curves", 42), list(&hue_sat));
        assert_eq!(param("hue curves", 39), None);
        assert_eq!(param("hue curves", 108), list(&[0., 0.1, 0.4]));
        let near = |layer: &str, id: u32, wanted: &[f64]| {
            let got = match param(layer, id) {
                Some(Value::Color(c)) => c[..3].to_vec(),
                Some(v) => vec![v.as_f64().unwrap()],
                None => panic!("{layer}: no {id}"),
            };
            let same = got.len() == wanted.len()
                && got.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-4);
            assert!(same, "{layer} {id}: {got:?}, not {wanted:?}");
        };
        near("wheels", 1003, &[0.75, 1., 0.75]);
        near("wheels", 1013, &[40.]);
        near("wheels", 1004, &[1., 0.5, 0.5]);
        assert_eq!(param("wheels", 1014), None);
        near("wheels", 1015, &[-20.]);
        near("split toning", 1002, &[1., 0.5 + 0.5 * 40. / 60., 0.5]);
        near("correction", 1016, &[0.6, 0.6, 1.]);
        near("key", 70, &[0.8, 0.45, 0.2]);
        near("key", 1006, &[18.]);
        near("key", 1009, &[5.]);
        let choice = |layer: &str, id: u32| param(layer, id)?.as_f64();
        assert_eq!(choice("input LUT", 5), Some(5.));
        assert_eq!(choice("look", 25), Some(9.));
        assert_eq!(choice("own LUT", 5), Some(2.));
        assert_eq!(choice("space", 130), Some(4.));
        assert_eq!(choice("neutral", 130), Some(27.));
        for id in [32, 39, 47, 73, 85, 129, 1003, 1006, 1016] {
            assert_eq!(param("neutral", id), None, "{id}");
        }
        // AE always has a colour there; nobody picked it.
        assert_eq!(param("neutral", 1017), Some(Value::Bool(false)));
        // A new project of it.
        let effects = AppEffects(defs);
        let model = export::export(stage, &Default::default());
        let left_out = aep::unwritable(&model, &effects);
        let left_out: Vec<String> = left_out.iter().map(|i| i.to_string()).collect();
        assert_eq!(left_out, [""; 0]);
        let ours = aep::encode(&model, &effects).unwrap();
        // For After Effects to draw, and compare with its own.
        if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
            std::fs::write(Path::new(&out).join("lumetri_bae.aep"), &ours).unwrap();
        }
        let ours = lumetri_data(&ours);
        // (AE has a new one in the project besides.)
        let theirs = lumetri_data(&theirs).split_off(1);
        assert_eq!((ours.len(), theirs.len()), (15, 15));
        let theirs_new = &theirs[0];
        // But for the rounding of a colour (the key's, of one of 8 bits).
        let alike = |id: u32, a: &[u8], b: &[u8]| {
            let doubles = |d: &[u8]| {
                let d = d.as_chunks().0.iter().map(|b| f64::from_le_bytes(*b));
                d.collect::<Vec<_>>()
            };
            let floats = |d: &[u8]| {
                let records = d[1..]
                    .chunks(13)
                    .flat_map(|r| r[..12].as_chunks().0.to_vec());
                records
                    .map(|b| f64::from(f32::from_le_bytes(b)))
                    .collect::<Vec<_>>()
            };
            let (x, y, by) = match id {
                73 => (floats(a), floats(b), 0.5 / 255.),
                32 | 47 | 85 => (doubles(a), doubles(b), 1e-9),
                // A curve as far as it has points; what is after them is left over.
                39 | 42 | 106 | 108 | 110 | 112 => {
                    let used = |d: &[u8]| {
                        let curves = d
                            .chunks(520)
                            .map(|c| c[..8 + 16 * usize::from(c[4])].to_vec());
                        curves.collect::<Vec<_>>()
                    };
                    return used(a) == used(b);
                }
                _ => return a == b,
            };
            a.len() == b.len() && x.iter().zip(&y).all(|(x, y)| (x - y).abs() < by)
        };
        // (Blob: the grade as AE last rendered it; it makes its own.)
        for (i, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
            for (id, data) in theirs.iter().filter(|(id, _)| **id != 1) {
                // Without any, AE has a new effect's.
                let own = ours.get(id).unwrap_or(&theirs_new[id]);
                assert!(
                    alike(*id, own, data),
                    "layer {i}, {id}: {own:02x?}\nnot {data:02x?}"
                );
            }
        }
    }

    /// The font a Basic Text goes to After Effects with has its characters: Chinese
    /// in Arial goes with the font BAE shows it in, by its PostScript name.
    #[test]
    fn a_text_effect_has_a_font_for_its_text() {
        use bae_model::{AttrSpec, PrimSpec, PrimTree, Value};
        let mut fonts = bae_text::FontSystem::new();
        let Some(arial) = fonts.postscript_name("Arial") else {
            return;
        };
        let mut named = |text: &str, font: &str| {
            let mut spec = PrimSpec::default();
            for (attr, v) in [
                ("match_name", "ADBE Basic Text2"),
                ("param:0101", text),
                ("param:0102", font),
            ] {
                let v = AttrSpec::with_value(Value::String(v.into()));
                spec.attrs.insert(attr.into(), v);
            }
            let effect = PrimTree {
                name: "text".into(),
                spec,
                children: Vec::new(),
            };
            let mut trees = [effect];
            name_effects_fonts(&mut trees, &mut fonts);
            let font = trees[0].spec.attrs["param:0102"].value.clone();
            font.unwrap().as_str().unwrap().to_owned()
        };
        assert_eq!(named("Ag 1", "Arial"), arial);
        // One that needs no other for it. (No font here has it: Arial stays.)
        let chinese = named("Ag中文", "Arial");
        assert_eq!(named("Ag中文", &chinese), chinese);
        if cfg!(target_os = "macos") {
            assert_ne!(chinese, arial);
        }
    }

    /// The same content in many places is one line naming three of them; at
    /// most ten lines, then how many places are left.
    #[test]
    fn what_cannot_be_saved_as_ae_is_grouped_and_capped() {
        use aep::{NotWritable, Unwritable};
        let at = |place: String, what| NotWritable { place, what };
        let mut items: Vec<NotWritable> = (1..=5)
            .map(|i| {
                at(
                    format!("Main › L{i}"),
                    Unwritable::UnknownEffect("Dropdown".into()),
                )
            })
            .collect();
        items.extend((1..=12).map(|i| at(format!("C{i}"), Unwritable::LayerKind(format!("k{i}")))));
        items.push(at("C1".into(), Unwritable::LayerKind("k1".into())));
        let lines = grouped_lines(
            items
                .iter()
                .map(|i| (i.place.clone(), unwritable_text(&i.what))),
            REFUSED_LINES,
            REFUSED_PLACES,
        );
        assert_eq!(lines.len(), REFUSED_LINES + 1, "{lines:#?}");
        assert!(
            lines[0].contains("Main › L1, Main › L2, Main › L3"),
            "{}",
            lines[0]
        );
        assert!(
            !lines[0].contains("L4") && lines[0].contains('2'),
            "{}",
            lines[0]
        );
        assert!(lines[1].ends_with(": C1, C1"), "{}", lines[1]);
        // k10, k11 and k12 are left.
        assert!(
            lines[10].contains('3') && !lines[10].contains("C1"),
            "{}",
            lines[10]
        );
    }

    /// What After Effects wrote stays as it is on any computer, with none of
    /// its fonts too: a project nothing was changed in is the same file, and
    /// a text that was not changed keeps its fonts when something else is.
    #[test]
    fn texts_of_ae_keep_their_fonts_on_a_computer_without_them() {
        let mut none = bae_text::FontSystem::without_system_fonts();
        let mut fonts = bae_text::FontSystem::new();
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/bae-interop-ae/tests/aep");
        let (mut texts, mut projects) = (0, 0);
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            let Some(name) = name.strip_suffix(".aep.gz") else {
                continue;
            };
            let mut bytes = Vec::new();
            let file = std::fs::File::open(&path).unwrap();
            std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut bytes)
                .unwrap();
            assert!(aep::plainly_named_texts(&bytes).is_empty(), "{name}");
            assert!(aep::mended(&bytes).is_none(), "{name}");
            let file = Path::new("/nonexistent").join(name).with_extension("aep");
            let input = bae_interop_ae::read_project_bytes(&file, &bytes).unwrap();
            let mut project = Project::new();
            bae_interop_ae::open_document_into(&input, &file, &mut project.stage, &|_| None)
                .unwrap();
            let source = AepSource {
                older: None,
                found: Default::default(),
                path: file,
                model: export::export(&project.stage, &Default::default()),
                bytes,
            };
            for fonts in [&mut none, &mut fonts] {
                let mut model = source.model.clone();
                assert!(name_fonts_for_ae(&mut model, Some(&source), fonts).is_empty());
                assert!(model.prims == source.model.prims, "{name}");
                assert!(
                    aep::with_font_records(&source.bytes, &mut |f| font_record(fonts, f)).is_none()
                );
            }
            each_text(&mut source.model.prims.clone(), &mut |_| texts += 1);
            projects += 1;
        }
        assert!(texts > 100 && projects > 60, "{texts} texts in {projects}");

        // A text of BAE 0.2.0 is named, where its font is here.
        let mut text = bae_model::TextDocument::new("Ab", "Arial", 40.0);
        if let Some(arial) = fonts.postscript_name("Arial") {
            let changed = |fonts: &mut bae_text::FontSystem, text: &mut _| {
                bae_text::name_fonts(fonts, text, |_| {});
            };
            changed(&mut none, &mut text);
            assert_eq!(text.style.font, "Arial");
            changed(&mut fonts, &mut text);
            assert_eq!(text.style.font, arial);
        }
    }

    /// Each effect BAE has can be saved in an AE project as it is when it is
    /// added: every parameter at its default, as the exporter hands them over.
    /// Not the four whose data nobody has seen AE write (AE 26.2.1 ends at BAE's
    /// parameters in its place): they are named, and left out whole.
    #[test]
    fn every_effect_can_be_saved_as_ae_at_its_defaults() {
        use bae_model::{AttrSpec, PrimSpec, PrimTree, PrimType, Value};
        let node = |ty: Option<PrimType>, attrs: Vec<(String, Value)>, name: &str, children| {
            let mut spec = ty.map_or_else(PrimSpec::default, PrimSpec::def);
            for (k, v) in attrs {
                spec.attrs.insert(k.into(), AttrSpec::with_value(v));
            }
            PrimTree {
                name: name.into(),
                spec,
                children,
            }
        };
        let text = |s: &str| Value::String(s.into());
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        let mut left_out = Vec::new();
        for def in bae_effects::builtins().iter().map(|b| b.registered_def()) {
            let mut attrs = vec![
                ("match_name".to_owned(), text(&def.match_name)),
                ("name".to_owned(), text(&def.name)),
            ];
            for p in &def.params {
                // A checkbox and a menu travel as AE's numbers.
                let v = match p.default.clone() {
                    Some(Value::Bool(on)) => Value::Float(f64::from(u8::from(on))),
                    Some(Value::Int(i)) => Value::Float(i as f64),
                    Some(v) => v,
                    None => continue,
                };
                attrs.push((bae_model::effect::param_attr(p.id), v));
            }
            let effect = node(Some(PrimType::EFFECT), attrs, "effect", vec![]);
            let effects = node(None, vec![], "effects", vec![effect]);
            let kind = vec![("kind".to_owned(), Value::Enum("shape".into()))];
            let layer = node(Some(PrimType::LAYER), kind, "layer", vec![effects]);
            let layers = node(None, vec![], "layers", vec![layer]);
            let comp = node(Some(PrimType::COMP), vec![], "comp", vec![layers]);
            let mut doc = Interchange::new(bae_interop_ae::format::Generator {
                name: "test".into(),
                version: "1".into(),
            });
            doc.prims = vec![node(None, vec![], "comps", vec![comp])];
            let items = aep::unwritable(&doc, &defs);
            if items.is_empty() {
                // (AE 26.2.1 ends at an empty one: Colorama's Output Cycle.)
                let bytes = aep::encode(&doc, &defs).unwrap();
                let empty = bytes.windows(8).any(|w| w == b"aRbp\0\0\0\0");
                assert!(!empty, "{}: data without any", def.match_name);
            }
            left_out.extend(items.iter().map(|i| i.to_string()));
        }
        left_out.sort();
        assert_eq!(
            left_out,
            [
                "Apply Color LUT",
                "Apply Color LUT",
                "Numbers",
                "Object Matte",
            ]
            .map(|e| format!("comp › layer: the effect {e}, which AE keeps its own way"))
        );
    }

    /// Each number, menu, checkbox, angle, colour and point of each effect,
    /// set to another value than the default, is in the AE project: read again
    /// it is what was set. (Levels' and Hue/Saturation's sliders were not, up
    /// to 0.2.2: AE keeps them in the effect's data.)
    #[test]
    fn every_value_of_every_effect_comes_back_from_an_ae_project() {
        use bae_model::effect::param_attr;
        use bae_model::{AttrSpec, ParamKind, PrimSpec, PrimTree, PrimType, Value};
        type Attrs = Vec<(String, Value)>;
        let node = |ty: Option<PrimType>, attrs: Attrs, name: &str, children| {
            let mut spec = ty.map_or_else(PrimSpec::default, PrimSpec::def);
            for (k, v) in attrs {
                spec.attrs.insert(k.into(), AttrSpec::with_value(v));
            }
            PrimTree {
                name: name.into(),
                spec,
                children,
            }
        };
        fn effect(t: &[PrimTree]) -> Option<&PrimTree> {
            let is = |t: &PrimTree| t.spec.prim_type.as_ref() == Some(&PrimType::EFFECT);
            (t.iter()).find_map(|t| if is(t) { Some(t) } else { effect(&t.children) })
        }
        // A checkbox and a menu travel as AE's numbers.
        let number = |v: &Value| v.as_f64().or(v.as_bool().map(|b| f64::from(u8::from(b))));
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        let (mut lost, mut refused, mut values, mut on_layers) = (Vec::new(), Vec::new(), 0, 0);
        for def in bae_effects::builtins().iter().map(|b| b.registered_def()) {
            let mut set: Attrs = Vec::new();
            for p in &def.params {
                // BAE's own menus of a layer parameter (Source, Masks …) and
                // switches have no place in AE; Puppet's Expansion and Density
                // are each mesh's.
                if p.id >= 1000 || def.match_name == "ADBE FreePin3" && matches!(p.id, 4 | 5) {
                    continue;
                }
                let default = p.default.as_ref().and_then(number).unwrap_or(0.0);
                let other = match &p.kind {
                    ParamKind::Slider {
                        slider_min: lo,
                        slider_max: hi,
                        integer,
                        ..
                    } => {
                        let end = if hi - default > 1e-9 { hi } else { lo };
                        let v = default + 0.375 * (end - default);
                        // Whole ones keep no fractions, nor does this one's data.
                        let whole = *integer || def.match_name == "ADBE HUE SATURATION";
                        Value::Float(if whole { v.round() } else { v })
                    }
                    ParamKind::Angle => Value::Float(40.0),
                    ParamKind::Checkbox => Value::Float(1.0 - default),
                    ParamKind::Popup { options } if options.len() > 1 && default != 2.0 => {
                        Value::Float(2.0)
                    }
                    ParamKind::Popup { .. } => Value::Float(1.0),
                    ParamKind::Color => Value::Color([0.2, 0.4, 0.8, 1.0]),
                    ParamKind::Point => Value::Vec2([32.0, 24.0]),
                    _ => continue,
                };
                set.push((param_attr(p.id), other));
            }
            let text = |s: &str| Value::String(s.into());
            let mut attrs = vec![
                ("match_name".to_owned(), text(&def.match_name)),
                ("name".to_owned(), text(&def.name)),
            ];
            attrs.extend(set.iter().cloned());
            let fx = node(Some(PrimType::EFFECT), attrs, "effect", vec![]);
            let kind = vec![("kind".to_owned(), Value::Enum("shape".into()))];
            let effects = vec![node(None, vec![], "effects", vec![fx])];
            let layer = node(Some(PrimType::LAYER), kind, "layer", effects);
            let layers = vec![node(None, vec![], "layers", vec![layer])];
            let size = [("width", 320), ("height", 180)];
            let size = size.map(|(k, v)| (k.to_owned(), Value::Int(v))).to_vec();
            let comp = node(Some(PrimType::COMP), size, "comp", layers);
            let mut doc = Interchange::new(bae_interop_ae::format::Generator {
                name: "test".into(),
                version: "1".into(),
            });
            doc.prims = vec![node(None, vec![], "comps", vec![comp])];
            // What the user is told of, and AE does not get.
            for item in aep::unwritable(&doc, &defs) {
                match item.what {
                    aep::Unwritable::EffectParameter { match_name, id, .. } => {
                        set.retain(|(k, _)| *k != param_attr(id));
                        refused.push(format!("{match_name} {id}"));
                    }
                    _ => refused.push(def.match_name.clone()),
                }
            }
            let rest = aep::without_unwritable(&doc, &defs);
            let bytes = aep::encode(&rest, &defs).unwrap();
            let back = aep::read_aep(&bytes, "test.aep").unwrap();
            let Some(read) = effect(&back.prims) else {
                assert_eq!(refused.last(), Some(&def.match_name));
                continue;
            };
            // A layer parameter nobody touched is said too: without it AE has none, and
            // Displacement Map moves nothing.
            let said = |name: &str| {
                let find = |from: &[u8], id: &[u8]| from.windows(id.len()).position(|w| w == id);
                let name = [name.as_bytes(), b"\0"].concat();
                let mut rest = &bytes[..];
                while let Some(at) = find(rest, &name) {
                    // (Its name in 40 bytes, then its stream; in a definition a `pard`.)
                    let stream = &rest[at + 40..];
                    if stream.starts_with(b"LIST") {
                        let id = find(stream, b"tdpi").map(|i| &stream[i + 8..i + 12]);
                        return id.map(<[u8]>::to_vec);
                    }
                    rest = stream;
                }
                None
            };
            let ae = bae_model::effect::ae_name(&def.match_name);
            let own = said(&format!("{ae}-0000"));
            for p in def.params.iter().filter(|p| p.id < 1000) {
                if p.kind == ParamKind::Layer {
                    let starts_on = match p.flags.default_ref {
                        bae_model::effect::OWN_LAYER => own.clone(),
                        _ => Some(vec![0; 4]),
                    };
                    let name = (p.match_name.clone()).unwrap_or(format!("{ae}-{:04}", p.id));
                    on_layers += 1;
                    if said(&name) != starts_on || starts_on.is_none() {
                        lost.push(format!("{name}: {:?}, not {starts_on:?}", said(&name)));
                    }
                }
            }
            values += set.len();
            for (k, v) in &set {
                let got = read.spec.attrs.get(k).and_then(|a| a.value.as_ref());
                let near = |a: f64, b: f64, by: f64| (a - b).abs() <= by;
                let same = match (v, got) {
                    (Value::Color(a), Some(Value::Color(b))) => {
                        (0..3).all(|i| near(a[i], b[i], 1.0 / 255.0))
                    }
                    (Value::Vec2(a), Some(Value::Vec2(b))) => {
                        (0..2).all(|i| near(a[i], b[i], 0.01))
                    }
                    (Value::Float(a), Some(b)) => {
                        number(b).is_some_and(|b| near(*a, b, 1e-4 * a.abs().max(1.0)))
                    }
                    _ => false,
                };
                if !same {
                    lost.push(format!("{} {k}: {v:?}, read {got:?}", def.match_name));
                }
            }
        }
        assert!(lost.is_empty(), "{lost:#?}");
        assert!(values > 2000 && on_layers > 60, "{values} {on_layers}");
        refused.sort();
        assert_eq!(
            refused,
            [
                // Four AE does not open as BAE has them.
                "ADBE Apply Color LUT",
                "ADBE Apply Color LUT2",
                // The rest: menus of what is on this computer (Lumetri's second item is a LUT of
                // one's own).
                "ADBE Lumetri 25",
                "ADBE Lumetri 5",
                "ADBE Numbers2",
                "ADBE OCIO Color Space Transform 1",
                "ADBE OCIO Color Space Transform 2",
                "ADBE OCIO Display Transform 1",
                "ADBE OCIO Display Transform 2",
                "ADBE OCIO Look Transform 1",
                "ADBE OCIO Look Transform 3",
                "ADBE ProfileToProfile 1",
                "ADBE ProfileToProfile 3",
                "ADBE Samurai",
            ]
        );
    }

    /// A LUT of one's own is in BAE's project itself; After Effects goes by its
    /// path. Saved as an AE project it gets a file next to it, and is read from
    /// there again, wherever the two were moved.
    #[test]
    fn a_lut_of_ones_own_goes_next_to_the_ae_project() {
        use bae_model::Value;
        let packed = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-ae/tests/aep/lumetri.aep.gz"
        );
        let mut theirs = Vec::new();
        let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(packed).unwrap());
        std::io::Read::read_to_end(&mut packed, &mut theirs).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("a");
        std::fs::create_dir(&home).unwrap();
        let file = home.join("Grade.aep");
        std::fs::write(&file, &theirs).unwrap();
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        let open = |file: &Path| {
            let (opened, (source, _)) = load_ae(file, &defs).unwrap();
            (opened.project, Some(source))
        };
        let write = |project: &Project, source: Option<&AepSource>, file: &Path| {
            write_aep_with(Saving::of(project, None), source, false, file, defs).unwrap()
        };
        let effect_of = |stage: &Stage, layer: &str| {
            let comp = &bae_motion::query::comps(stage)[0];
            let named = |l: &bae_model::PrimPath| {
                let name = stage.prim(l).unwrap().value("name");
                name.and_then(|n| n.as_str()) == Some(layer)
            };
            let layers = bae_motion::query::comp_layers(stage, comp);
            let layer = layers.into_iter().find(named).unwrap();
            let effects = bae_model::PrimPath::new(&format!("{layer}/effects")).unwrap();
            stage.children(&effects)[0].clone()
        };
        let cube = |last: f64| {
            let rest = "0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1";
            format!("LUT_3D_SIZE 2\n{rest}\n{last} 1 1\n")
        };
        let lut = |name: &str, last: f64| {
            Value::Bytes(format!("{name}\0{}", cube(last)).into_bytes().into())
        };
        let kept = |last: f64| lut("mine.cube", last);
        let (mut project, mut source) = open(&file);
        let commands = bae_model::CommandRegistry::with_builtins();
        let user = bae_model::AuthorId::new("user:test").unwrap();
        for (layer, menu, lut, value) in [
            ("neutral", 25, 126, kept(0.5)),
            ("wheels", 5, 125, kept(0.5)),
            ("key", 5, 125, kept(0.25)),
        ] {
            let path = effect_of(&project.stage, layer);
            for (id, value) in [(menu, Value::Int(2)), (lut, value)] {
                let attr = bae_model::effect::param_attr(id);
                let set = serde_json::json!({"path": path, "attr": attr, "value": value});
                commands
                    .execute(&mut project.stage, &user, "attr.set", set)
                    .unwrap();
            }
        }
        source = Some(write(&project, source.as_ref(), &file).0);
        let folder = home.join("Grade LUT");
        let files = || {
            let mut names: Vec<_> = (std::fs::read_dir(&folder).unwrap())
                .map(|f| f.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(files(), ["mine 2.cube", "mine.cube"]);
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!(read("mine.cube"), cube(0.5));
        assert_eq!(read("mine 2.cube"), cube(0.25));
        // AE's path of it.
        let bytes = std::fs::read(&file).unwrap();
        let data = lumetri_data(&bytes).split_off(1);
        let at = folder.join("mine.cube");
        let at: Vec<u8> = (at.to_str().unwrap().encode_utf16().chain([0]))
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!((&data[0][&24], &data[4][&4]), (&at, &at));
        // For After Effects to draw.
        if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
            let file = Path::new(&out).join("自选 LUT.aep");
            std::fs::remove_file(&file).ok();
            write(&project, source.as_ref(), &file);
        }
        // Again: the same files, the same project.
        write(&project, source.as_ref(), &file);
        assert_eq!(files().len(), 2);
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        // Moved with its folder, to a computer without the old path.
        let there = dir.path().join("b");
        std::fs::rename(&home, &there).unwrap();
        let (project, _) = open(&there.join("Grade.aep"));
        let value = |layer: &str, id: u32| {
            let effect = project
                .stage
                .prim(&effect_of(&project.stage, layer))
                .unwrap();
            effect.value(&bae_model::effect::param_attr(id)).cloned()
        };
        assert_eq!(value("neutral", 126), Some(kept(0.5)));
        assert_eq!(value("wheels", 125), Some(kept(0.5)));
        assert_eq!(value("key", 125), Some(lut("mine 2.cube", 0.25)));
        assert_eq!(value("key", 5).and_then(|v| v.as_f64()), Some(2.));
    }

    /// A project of an older AE, saved as it is and with a comp more (#2499): a file
    /// of AE 26 throughout, in another place or, when the user takes the old one's,
    /// with a copy of that. One from before AE 15 is written anew, and that is said.
    #[test]
    fn a_project_of_an_older_ae_is_saved_as_one_of_26() {
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-ae/tests/aep/ae18.aep.gz"
        );
        let mut bytes = Vec::new();
        let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap());
        std::io::Read::read_to_end(&mut packed, &mut bytes).unwrap();
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        let user = bae_model::AuthorId::new("user:test").unwrap();
        let mut commands = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut commands);
        // Of AE 14.0.
        let mut too_old = bytes.clone();
        let head = too_old.windows(4).position(|w| w == b"head").unwrap() + 8;
        too_old[head..head + 8].copy_from_slice(&[0, 0x58, 0, 1, 0x07, 0x30, 0x06, 0x01]);
        for (file, anew) in [(&bytes, false), (&too_old, true)] {
            let dir = tempfile::tempdir().unwrap();
            let old = dir.path().join("Old.aep");
            std::fs::write(&old, file).unwrap();
            let (opened, (source, _)) = load_ae(&old, &defs).unwrap();
            assert!(source.converted().is_some());
            let (mut project, mut source) = (opened.project, Some(source));
            let count = |path: &Path| {
                let saved = std::fs::read(path).unwrap();
                assert_eq!(aep::older(&saved), None);
                let (opened, (source, _)) = load_ae(path, &defs).unwrap();
                assert_eq!(source.converted(), None);
                bae_motion::query::comps(&opened.project.stage).len()
            };
            let as_it_is = dir.path().join("As it is.aep");
            let comps = bae_motion::query::comps(&project.stage).len();
            let notes = save_ae(&project, &mut source, &as_it_is).unwrap();
            assert_eq!(
                notes.iter().any(|n| n.contains("Old.aep")),
                anew,
                "{notes:?}"
            );
            assert!(source.as_ref().unwrap().converted().is_none());
            assert_eq!(count(&as_it_is), comps);
            assert_eq!(&std::fs::read(&old).unwrap(), file);

            let (_, (again, _)) = load_ae(&old, &defs).unwrap();
            source = Some(again);
            let comp =
                serde_json::json!({"name": "BAE_Check", "width": 320, "height": 180, "fps": 25});
            commands
                .execute(&mut project.stage, &user, "comp.create", comp)
                .unwrap();
            save_ae(&project, &mut source, &old).unwrap();
            assert_eq!(count(&old), comps + 1);
            let copies = std::fs::read_dir(dir.path()).unwrap().flatten();
            let copy = copies.map(|f| f.path()).find(|p| {
                let name = p.file_name().unwrap().to_string_lossy();
                name.starts_with("Old BAE")
            });
            assert_eq!(&std::fs::read(copy.expect("a copy")).unwrap(), file);
        }
    }

    /// A photo document that a layer shows: the user is asked first, by its name. Then the layer is
    /// in the file with all it has, and what it shows is missing footage.
    #[test]
    fn a_document_is_named_before_it_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let aep = dir.path().join("Poster.aep");
        let mut project = Project::new();
        let mut commands = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut commands);
        let user = bae_model::AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, id: &str, params: serde_json::Value| {
            commands.execute(stage, &user, id, params).unwrap().output
        };
        let main = serde_json::json!({"name": "Main", "width": 320, "height": 180, "fps": 25});
        run(&mut project.stage, "comp.create", main);
        let solid = serde_json::json!({"comp": "/comps/Main", "kind": "solid", "name": "Shown",
            "size": [80, 60], "color": [1.0, 0.25, 0.0, 1.0]});
        run(&mut project.stage, "layer.create", solid);
        let layer = bae_motion::query::comp_layers(
            &project.stage,
            &bae_model::PrimPath::new("/comps/Main").unwrap(),
        )[0]
        .clone();
        let photo = bae_model::PrimPath::new("/photos/p").unwrap();
        let mut ops: Vec<bae_model::Op> = Vec::new();
        for (path, prim_type) in [
            (photo.parent().unwrap(), bae_model::PrimType::FOLDER),
            (photo.clone(), bae_model::PrimType::PHOTO),
        ] {
            ops.push(bae_model::Op::CreatePrim {
                path,
                specifier: Default::default(),
                prim_type: Some(prim_type),
                index: None,
            });
        }
        for (path, attr, value) in [
            (&photo, "name", bae_model::Value::String("Poster".into())),
            (&layer, "kind", bae_model::Value::Enum("footage".into())),
            (&layer, "source", bae_model::Value::PrimRef(photo.clone())),
            (
                &layer,
                "photo:take",
                bae_model::Value::Enum("content".into()),
            ),
            (&layer, "photo:corner", bae_model::Value::Vec2([5.0, 5.0])),
            (&layer, "photo:size", bae_model::Value::Vec2([40.0, 30.0])),
        ] {
            ops.push(bae_model::Op::SetValue {
                path: path.clone(),
                attr: attr.into(),
                value: Some(value),
            });
        }
        let edit = |tx: &mut bae_model::Transaction<'_>| {
            ops.into_iter().try_for_each(|op| tx.apply(op).map(|_| ()))
        };
        let done = project
            .stage
            .transact::<_, bae_model::ModelError>(&user, "edit", edit);
        done.unwrap();
        let refused = write_aep(&project.stage, None, None, false, &aep)
            .err()
            .unwrap();
        let refused = refused.downcast_ref::<AeRefused>().unwrap();
        let what = refused.without.as_ref().unwrap();
        assert_eq!(what, &[("Poster".to_owned(), tr(DOCUMENT).to_owned())]);
        assert!(!aep.exists());
        write_aep(&project.stage, None, None, true, &aep).unwrap();
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        let (opened, _) = load_ae(&aep, &defs).unwrap();
        let stage = opened.project.stage;
        let comp = bae_motion::query::comps(&stage)[0].clone();
        let layers = bae_motion::query::comp_layers(&stage, &comp);
        assert_eq!(layers.len(), 1);
        let view = stage.prim(&layers[0]).unwrap();
        let source = view.value("source").and_then(|v| v.as_prim_ref()).unwrap();
        let kind = stage.prim(source).unwrap().value("kind").cloned();
        assert_eq!(kind, Some(bae_model::Value::Enum("placeholder".into())));
    }

    /// Footage that is not where the project says is found beside it. Saved in the same
    /// folder it is found again; saved in another one, the file says where it is (it was
    /// missing there). A copy for an older After Effects too.
    #[test]
    fn footage_found_beside_the_project_is_known_in_another_folder() {
        let dir = tempfile::tempdir().unwrap();
        let here = std::fs::canonicalize(dir.path()).unwrap().join("Here");
        let there = here.with_file_name("There");
        std::fs::create_dir_all(&there).unwrap();
        std::fs::create_dir_all(&here).unwrap();
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-ae/tests/aep/ae18.aep.gz"
        );
        let mut bytes = Vec::new();
        let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap());
        std::io::Read::read_to_end(&mut packed, &mut bytes).unwrap();
        let film = here.join("Film.aep");
        std::fs::write(&film, &bytes).unwrap();
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        // The files' own paths in the project, by their items' names.
        let files = |project: &Project| -> std::collections::BTreeMap<String, String> {
            let stage = &project.stage;
            let assets = stage.prims_of(&bae_model::PrimType::ASSET);
            let assets = assets.iter();
            assets
                .filter_map(|path| {
                    let prim = stage.prim(path)?;
                    let file = prim.value("file:original")?.as_str()?.to_owned();
                    Some((path.name().to_owned(), file))
                })
                .collect()
        };
        let (opened, _) = load_ae(&film, &defs).unwrap();
        let recorded = files(&opened.project);
        let (item, old) = recorded.iter().next().expect("footage");
        // Its folder and it, beside the project.
        let mut parts = old.rsplit(['/', '\\']);
        let (name, folder) = (parts.next().unwrap(), parts.next().unwrap());
        let moved = here.join(folder).join(name);
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::write(&moved, b"a file").unwrap();
        // (Windows' full path begins with `\\?\`.)
        let shown = |p: &Path| {
            let path = p.to_string_lossy().replace('\\', "/");
            path.trim_start_matches("//?/").to_owned()
        };

        let (opened, (source, _)) = load_ae(&film, &defs).unwrap();
        assert_eq!(files(&opened.project)[item], shown(&moved));
        let project = opened.project;
        let at = |path: &Path| {
            let (opened, _) = load_ae(path, &defs).unwrap();
            files(&opened.project)[item].clone()
        };
        let older = there.join("Older.aep");
        save_older_ae(&project, Some(&source), &older, aep::Older::V24).unwrap();
        assert_eq!(at(&older), shown(&moved));
        let mut source = Some(source);
        let beside = here.join("Beside.aep");
        save_ae(&project, &mut source, &beside).unwrap();
        assert_eq!(at(&beside), shown(&moved));
        // From there on into another folder: it is still known.
        let far = there.join("Far.aep");
        save_ae(&project, &mut source, &far).unwrap();
        assert_eq!(at(&far), shown(&moved));
        // The other files are where they were said to be.
        let (opened, _) = load_ae(&far, &defs).unwrap();
        for (name, file) in files(&opened.project).iter().filter(|(n, _)| *n != item) {
            assert_eq!(&recorded[name], file);
        }
    }

    /// What an older After Effects has no place for is named with its layer before a copy
    /// is saved for it, and the copy has the rest.
    #[test]
    fn a_copy_for_an_older_ae_says_what_is_not_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Meshes.aep");
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-ae/tests/aep/meshes.aep.gz"
        );
        let mut bytes = Vec::new();
        let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap());
        std::io::Read::read_to_end(&mut packed, &mut bytes).unwrap();
        std::fs::write(&file, &bytes).unwrap();
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        let (opened, (source, _)) = load_ae(&file, &defs).unwrap();
        let said = [
            (aep::Older::V25, "Invert Slice", "the materials"),
            (aep::Older::V24, "the materials", "a 3D mesh"),
            (aep::Older::V23, "a 3D mesh", "The 3D meshes are"),
        ];
        for (to, is_said, is_not) in said {
            let copy = dir.path().join(format!("Copy {}.aep", to.name()));
            let what = Saving::of(&opened.project, None);
            let asked = write_older_copy(what, Some(&source), false, &copy, to);
            let asked = asked.expect_err("it is asked");
            let asked = asked
                .downcast_ref::<AeRefused>()
                .expect("what is not in it");
            assert!(asked.text.contains(&format!("After Effects {}", to.name())));
            assert!(asked.text.contains(is_said), "{}", asked.text);
            assert!(asked.text.contains("Cylinder"), "{}", asked.text);
            assert!(!copy.exists());
            let lacks = save_older_ae(&opened.project, Some(&source), &copy, to).unwrap();
            let lacks = lacks.join("\n");
            assert!(
                lacks.contains(is_said) && !lacks.contains(is_not),
                "{lacks}"
            );
            let (again, _) = load_ae(&copy, &defs).unwrap();
            let layers = |stage: &Stage| {
                let comps = bae_motion::query::comps(stage).into_iter();
                comps
                    .map(|c| bae_motion::query::comp_layers(stage, &c).len())
                    .sum::<usize>()
            };
            let opened = &opened.project.stage;
            assert_eq!(layers(&again.project.stage), layers(opened));
        }
    }

    /// Changes that cannot be put into the AE file: the project is written
    /// anew, and the user is told which file has what BAE does not know of
    /// the old one.
    #[test]
    fn a_file_written_anew_says_where_the_old_one_is() {
        let dir = tempfile::tempdir().unwrap();
        let aep = dir.path().join("Old.aep");
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-ae/tests/aep/t2.aep.gz"
        );
        let mut bytes = Vec::new();
        let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap());
        std::io::Read::read_to_end(&mut packed, &mut bytes).unwrap();
        std::fs::write(&aep, &bytes).unwrap();
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        let (opened, (source, _)) = load_ae(&aep, &defs).unwrap();
        let (mut project, mut source) = (opened.project, Some(source));
        let commands = bae_model::CommandRegistry::with_builtins();
        let user = bae_model::AuthorId::new("user:test").unwrap();
        // Cut short since: nothing can be put into it.
        bytes.truncate(bytes.len() / 2);
        std::fs::write(&aep, &bytes).unwrap();
        source.as_mut().unwrap().bytes = bytes;
        let comp = bae_motion::query::comps(&project.stage)[0].clone();
        let rename = serde_json::json!({"path": comp, "attr": "name", "value": {"type": "string", "value": "Revised"}});
        commands
            .execute(&mut project.stage, &user, "attr.set", rename)
            .unwrap();
        let notes = save_ae(&project, &mut source, &aep).unwrap();
        let [note] = &notes[..] else {
            panic!("one note: {notes:?}")
        };
        let backup = std::fs::read_dir(dir.path()).unwrap().flatten();
        let mut backup = backup.map(|f| f.file_name().into_string().unwrap());
        let backup = backup.find(|n| n != "Old.aep").expect("a backup");
        assert!(note.contains(&backup), "{note}");
        // Put into it the next time: nothing to say.
        let again = serde_json::json!({"path": comp, "attr": "name", "value": {"type": "string", "value": "Again"}});
        commands
            .execute(&mut project.stage, &user, "attr.set", again)
            .unwrap();
        assert!(save_ae(&project, &mut source, &aep).unwrap().is_empty());
        let (opened, _) = load_ae(&aep, &defs).unwrap();
        let project = opened.project;
        let comps = bae_motion::query::comps(&project.stage);
        let names = comps
            .iter()
            .map(|c| bae_motion::query::display_name_of(&project.stage, c));
        let names: Vec<_> = names.collect();
        assert!(names.iter().any(|n| n == "Again"), "{names:?}");
    }
}
