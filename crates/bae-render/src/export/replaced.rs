//! Files an export writes over: footage the composition itself uses (never
//! allowed, AE's "cannot be overwritten because it will be used in the
//! render") and files that were there before (the Render Queue asks first).

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use bae_model::{PrimPath, PrimType, Stage, Value};

use super::{ExportFormat, ExportJob, frame_file, has_frame_run};
use crate::error::RenderError;
use crate::eval::{CompEvaluator, layer_paths};

/// A file name as the file system compares it.
fn name_key(name: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        name.to_lowercase()
    } else {
        name.to_owned()
    }
}

/// The real path of `path`, also of one that is not there yet.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
        let dir = std::fs::canonicalize(parent.unwrap_or(Path::new("."))).ok();
        match (dir, path.file_name()) {
            (Some(dir), Some(name)) => dir.join(name),
            _ => path.to_owned(),
        }
    })
}

/// The files `format` writes at `path` for the frames `numbers`.
fn output_files(format: ExportFormat, path: &Path, numbers: &[i64]) -> Vec<PathBuf> {
    if format.is_image() && (numbers.len() > 1 || has_frame_run(path)) {
        numbers.iter().map(|n| frame_file(path, *n)).collect()
    } else {
        vec![path.to_owned()]
    }
}

/// The files that are there already among those `format` writes at `path` for
/// the frames numbered `numbers`. The folder is read once.
pub fn existing_files(format: ExportFormat, path: &Path, numbers: Range<i64>) -> Vec<PathBuf> {
    let mut files = output_files(format, path, &numbers.collect::<Vec<_>>());
    if let [file] = &files[..] {
        return if file.is_file() { files } else { Vec::new() };
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let there: HashSet<String> = std::fs::read_dir(dir.unwrap_or(Path::new(".")))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| name_key(&e.file_name().to_string_lossy()))
        .collect();
    files.retain(|f| {
        f.file_name()
            .is_some_and(|n| there.contains(&name_key(&n.to_string_lossy())))
    });
    files
}

/// The footage items the layers of `comp` show, through nested comps, and
/// the proxies in use for them.
fn footage_used(stage: &Stage, comp: &PrimPath) -> Vec<PrimPath> {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    let mut todo = vec![comp.clone()];
    while let Some(item) = todo.pop() {
        if !seen.insert(item.clone()) {
            continue;
        }
        // Not the rendered comp's own proxy: the render may be making it.
        if item != *comp {
            found.extend(bae_model::asset::proxy_in_use(stage, &item));
        }
        let Some(view) = stage.prim(&item) else {
            continue;
        };
        if view.is_a(&PrimType::ASSET) {
            found.push(item);
            continue;
        }
        for layer in layer_paths(stage, &item) {
            todo.extend(
                stage
                    .prim(&layer)
                    .and_then(|v| v.value("source")?.as_prim_ref().cloned()),
            );
            todo.extend(
                bae_model::essential::replaced_media(stage, &layer)
                    .into_iter()
                    .map(|(_, item)| item),
            );
        }
    }
    found
}

/// The files of a footage item: one, or every one named like the frames of
/// an image sequence.
struct Used {
    file: PathBuf,
    /// Before and after the number.
    sequence: Option<(String, String)>,
}

impl Used {
    fn covers(&self, output: &Path) -> bool {
        let key = |p: &Path| name_key(&p.to_string_lossy());
        if key(output) == key(&self.file) {
            return true;
        }
        let Some((prefix, suffix)) = &self.sequence else {
            return false;
        };
        let name = |p: &Path| name_key(&p.file_name().unwrap_or_default().to_string_lossy());
        output.parent() == self.file.parent()
            && name(output)
                .strip_prefix(prefix.as_str())
                .and_then(|rest| rest.strip_suffix(suffix.as_str()))
                .is_some_and(|number| {
                    !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
                })
    }
}

/// Refuses an export onto a file its composition reads: the footage would be
/// gone with the first frame written.
pub(super) fn check_sources(
    evaluator: &dyn CompEvaluator,
    job: &ExportJob<'_>,
) -> Result<(), RenderError> {
    let used: Vec<Used> = footage_used(job.stage, job.comp)
        .iter()
        .filter_map(|item| {
            let view = job.stage.prim(item)?;
            let file = evaluator.footage_file(&view).or_else(|| {
                bae_model::AssetFile::from_prim(&view).map(|f| PathBuf::from(f.original))
            })?;
            let is_sequence =
                matches!(view.value("kind"), Some(Value::Enum(kind)) if kind == "sequence");
            let sequence = view
                .value("sequence:pattern")
                .and_then(Value::as_str)
                .filter(|_| is_sequence)
                .and_then(|p| {
                    let (start, end) = (p.find(['#', '*'])?, p.rfind(['#', '*'])?);
                    Some((name_key(&p[..start]), name_key(&p[end + 1..])))
                });
            Some(Used {
                file: real(&file),
                sequence,
            })
        })
        .collect();
    if used.is_empty() {
        return Ok(());
    }
    let settings = job.settings;
    let numbers: Vec<i64> = (0..)
        .zip(job.times)
        .map(|(index, (frame, _))| match settings.start_number {
            Some(start) => start + index,
            None => frame.unwrap_or(index),
        })
        .collect();
    let outputs = output_files(settings.format, &settings.path, &numbers);
    // The frames of a sequence are in one folder: it is resolved once.
    let dir = outputs
        .first()
        .and_then(|f| Some(real(f).parent()?.to_owned()));
    for output in &outputs {
        let path = match (&outputs[..], &dir) {
            ([_], _) | (_, None) => real(output),
            (_, Some(dir)) => dir.join(output.file_name().unwrap_or_default()),
        };
        if used.iter().any(|u| u.covers(&path)) {
            return Err(RenderError::OutputIsSource {
                path: output.clone(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_files_of_movies_stills_and_sequences() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        for name in ["a.mov", "f_0002.png", "f_0004.png", "f_0009.png"] {
            std::fs::write(at(name), b"x").unwrap();
        }
        let there = |format, name: &str, frames| {
            existing_files(format, &at(name), frames)
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(there(ExportFormat::ProRes, "a.mov", 0..5), ["a.mov"]);
        assert!(there(ExportFormat::ProRes, "b.mov", 0..5).is_empty());
        assert_eq!(
            there(ExportFormat::Png, "f_[####].png", 0..5),
            ["f_0002.png", "f_0004.png"]
        );
        assert_eq!(
            there(ExportFormat::Png, "f_####.png", 9..10),
            ["f_0009.png"]
        );
        assert!(there(ExportFormat::Png, "no/f_####.png", 0..5).is_empty());
    }

    #[test]
    fn a_sequence_covers_its_numbered_files_only() {
        let used = Used {
            file: PathBuf::from("/shots/f_0001.png"),
            sequence: Some(("f_".into(), ".png".into())),
        };
        assert!(used.covers(Path::new("/shots/f_0001.png")));
        assert!(used.covers(Path::new("/shots/f_0850.png")));
        for other in [
            "/shots/f_a.png",
            "/shots/f_.png",
            "/other/f_0001.png",
            "/shots/f_0001.tif",
        ] {
            assert!(!used.covers(Path::new(other)), "{other}");
        }
    }
}
