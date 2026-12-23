//! Finding footage files for evaluated layers: on disk (relative path, original
//! path, path mappings, search) or inside the `.baez` the project was opened
//! from, through 21's `bae_package::AssetLocator`. Packaged entries are
//! extracted once into a cache directory (decoders open files by path); an
//! image sequence's whole folder is extracted with its first frame. What was
//! taken out of packages not opened for a while is deleted.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bae_model::{AssetFile, PathMapping, PrimPath, PrimView, Project};
use bae_package::{AssetLocation, AssetLocator};
use rustc_hash::FxHasher;

use crate::error::RenderError;

/// Files taken out of packages not opened for this long are deleted.
const UNPACKED_KEPT: Duration = Duration::from_secs(14 * 24 * 3600);
/// Written in a package's folder each time something is taken out of it.
const OPENED: &str = ".opened";

/// Resolves `Asset` prims to files the decoders can open.
#[derive(Clone, Debug)]
pub struct AssetFiles {
    locator: AssetLocator,
    cache_dir: PathBuf,
    preview: Option<Arc<HashMap<PrimPath, PathBuf>>>,
}

impl AssetFiles {
    /// Files relative to `base_dir` (no package).
    pub fn new(base_dir: Option<PathBuf>) -> Self {
        Self::from_locator(AssetLocator::new(base_dir, Vec::new()), None)
    }

    /// The files of an open project: its base directory, path mappings and, when
    /// it was opened from a `.baez`, the embedded assets.
    pub fn for_project(project: &Project) -> Result<Self, RenderError> {
        let locator =
            AssetLocator::for_project(project).map_err(|e| RenderError::Other(e.to_string()))?;
        Ok(Self::from_locator(locator, project.location()))
    }

    /// The files of a project at `location` (`.bae` or `.baez`).
    pub fn for_location(location: &Path, mappings: Vec<PathMapping>) -> Result<Self, RenderError> {
        let locator = AssetLocator::for_location(Some(location), mappings)
            .map_err(|e| RenderError::Other(e.to_string()))?;
        Ok(Self::from_locator(locator, Some(location)))
    }

    /// The files of the project open in the app at `location` (`None`: not
    /// saved yet), for a worker that draws it. Reads the project's file: not
    /// on the UI thread.
    pub fn open(location: Option<&Path>) -> Self {
        let Some(location) = location else {
            return Self::new(None);
        };
        let mappings = bae_package::read_manifest(location)
            .map(|m| m.path_mappings)
            .unwrap_or_default();
        Self::for_location(location, mappings).unwrap_or_else(|error| {
            tracing::warn!("{}: {error}", location.display());
            Self::beside(location)
        })
    }

    /// The files next to a project whose own file cannot be read: what is in
    /// it is missing, but not the footage around it.
    pub fn beside(location: &Path) -> Self {
        Self::new(bae_model::project::base_dir(location).map(Path::to_owned))
    }

    fn from_locator(locator: AssetLocator, location: Option<&Path>) -> Self {
        let mut h = FxHasher::default();
        location.hash(&mut h);
        let cache_dir = unpacked_dir().join(format!("{:016x}", h.finish()));
        Self {
            locator,
            cache_dir,
            preview: None,
        }
    }

    /// The locator (for reports and relinking).
    pub fn locator(&self) -> &AssetLocator {
        &self.locator
    }

    /// The file for an `Asset` prim: `Ok(None)` when it is missing, `Err` when a
    /// packaged entry could not be extracted.
    pub fn file(&self, asset: &PrimView<'_>) -> Result<Option<PathBuf>, String> {
        if let Some(files) = &self.preview {
            return Ok(files.get(asset.path()).cloned());
        }
        let Some(reference) = AssetFile::from_prim(asset) else {
            return Ok(None);
        };
        self.resolve_file(&reference)
    }

    /// Install the complete set of paths resolved for a preview scene. A
    /// missing key means offline, including for proxies and effect inputs.
    pub(crate) fn set_preview_files(&mut self, files: Arc<HashMap<PrimPath, PathBuf>>) {
        self.preview = Some(files);
    }

    /// Resolve and, if packaged, extract a reference on a file worker.
    pub fn resolve_file(&self, reference: &AssetFile) -> Result<Option<PathBuf>, String> {
        match self.locator.locate(reference) {
            AssetLocation::File { path, .. } => Ok(Some(path)),
            AssetLocation::Missing => Ok(None),
            AssetLocation::Packaged { entry } => self.materialize(&entry).map(Some),
        }
    }

    /// [`AssetFiles::resolve_file`] of a file that is where the project says:
    /// one that is not is not searched for.
    pub fn resolve_recorded(&self, reference: &AssetFile) -> Result<Option<PathBuf>, String> {
        match self.locator.locate_recorded(reference) {
            AssetLocation::File { path, .. } => Ok(Some(path)),
            AssetLocation::Missing => Ok(None),
            AssetLocation::Packaged { entry } => self.materialize(&entry).map(Some),
        }
    }

    fn materialize(&self, entry: &str) -> Result<PathBuf, String> {
        let package = self
            .locator
            .package()
            .ok_or_else(|| format!("{entry}: no package is open"))?;
        let err = |e: bae_package::PackageError| format!("{entry}: {e}");
        // Sequences are packed in a folder of their own (`assets/<name>/frame`):
        // extract every frame next to the first one.
        let folder = entry
            .rsplit_once('/')
            .map(|(folder, _)| folder)
            .filter(|f| *f != bae_package::container::ASSETS_DIR.trim_end_matches('/'))
            .map(|f| format!("{f}/"));
        // Into a folder named after the content: a package saved again with
        // another file under the same name does not show the old one.
        let mut content = FxHasher::default();
        let mut wanted = Vec::new();
        for e in package.entries() {
            if e.name == entry || folder.as_ref().is_some_and(|f| e.name.starts_with(f)) {
                (&e.name, e.size, e.crc32).hash(&mut content);
                wanted.push(e.name.as_str());
            }
        }
        let dir = self.cache_dir.join(format!("{:016x}", content.finish()));
        if !self.cache_dir.is_dir() {
            forget_old(&unpacked_dir());
        }
        for name in wanted {
            package.materialize(name, &dir).map_err(err)?;
        }
        let path = package.materialize(entry, &dir).map_err(err)?;
        let _ = std::fs::write(self.cache_dir.join(OPENED), b"");
        Ok(path)
    }
}

/// The folder packaged footage is extracted into.
fn unpacked_dir() -> PathBuf {
    std::env::temp_dir().join("bae-render-assets")
}

/// Deletes what was taken out of packages nobody opened lately.
fn forget_old(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let used = std::fs::metadata(path.join(OPENED))
            .or_else(|_| std::fs::metadata(&path))
            .and_then(|m| m.modified());
        let old = used.is_ok_and(|at| {
            SystemTime::now()
                .duration_since(at)
                .is_ok_and(|age| age > UNPACKED_KEPT)
        });
        if old && path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{BaezAsset, Stage};

    /// Another file saved under the same name and of the same size is not
    /// mistaken for the one taken out before.
    #[test]
    fn a_replaced_entry_is_taken_out_again() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.png");
        let package = dir.path().join("Film.baez");
        let file = AssetFile {
            relative: Some("assets/a.png".into()),
            original: "/gone/a.png".into(),
            size: 3,
            mtime_ms: None,
            hash: None,
            trim_start: None,
        };
        for bytes in [b"one", b"two"] {
            std::fs::write(&source, bytes).unwrap();
            let asset = BaezAsset {
                name: "assets/a.png".into(),
                source: source.clone(),
            };
            Project::from_stage(Stage::new())
                .write_baez(&package, &[asset])
                .unwrap();
            let files = AssetFiles::open(Some(&package));
            let path = files.resolve_file(&file).unwrap().expect("in the package");
            assert_eq!(std::fs::read(path).unwrap(), bytes);
        }
    }

    /// The sound of footage that is only inside the project is heard, on a
    /// computer that never had the file; also in a pre-comp.
    #[cfg(feature = "media")]
    #[test]
    fn sound_in_a_package_is_heard() {
        use crate::eval::CompEvaluator as _;
        use bae_model::{AuthorId, Op, PrimType, Specifier, Time, Value};
        let dir = tempfile::tempdir().unwrap();
        let tone = dir.path().join("tone.wav");
        // A second of 48 kHz mono: a square wave.
        let samples: Vec<u8> = (0..48_000_i32)
            .flat_map(|i| (if i / 50 % 2 == 0 { 8000_i16 } else { -8000 }).to_le_bytes())
            .collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(48_000_u32.to_le_bytes());
        wav.extend(96_000_u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        std::fs::write(&tone, wav).unwrap();

        let path = |p: &str| PrimPath::new(p).unwrap();
        let mut stage = Stage::new();
        stage
            .transact(&AuthorId::system(), "sound", |tx| {
                for (at, prim_type) in [
                    ("/assets", PrimType::FOLDER),
                    ("/assets/tone", PrimType::ASSET),
                    ("/comp", PrimType::COMP),
                    ("/comp/layers", PrimType::FOLDER),
                    ("/comp/layers/tone", PrimType::LAYER),
                    ("/outer", PrimType::COMP),
                    ("/outer/layers", PrimType::FOLDER),
                    ("/outer/layers/comp", PrimType::LAYER),
                ] {
                    tx.apply(Op::CreatePrim {
                        path: path(at),
                        prim_type: Some(prim_type),
                        specifier: Specifier::Def,
                        index: None,
                    })?;
                }
                let second = Time::from_seconds(1.0);
                for (at, attr, value) in [
                    ("/assets/tone", "has_audio", Value::Bool(true)),
                    (
                        "/assets/tone",
                        "file:original",
                        Value::String("/gone/tone.wav".into()),
                    ),
                    (
                        "/assets/tone",
                        "file:relative",
                        Value::String("assets/tone.wav".into()),
                    ),
                    ("/comp", "duration", Value::Time(second)),
                    (
                        "/comp/layers/tone",
                        "source",
                        Value::PrimRef(path("/assets/tone")),
                    ),
                    ("/comp/layers/tone", "out_point", Value::Time(second)),
                    ("/outer", "duration", Value::Time(second)),
                    ("/outer/layers/comp", "kind", Value::Enum("pre_comp".into())),
                    (
                        "/outer/layers/comp",
                        "source",
                        Value::PrimRef(path("/comp")),
                    ),
                    ("/outer/layers/comp", "out_point", Value::Time(second)),
                ] {
                    tx.apply(Op::SetValue {
                        path: path(at),
                        attr: attr.into(),
                        value: Some(value),
                    })?;
                }
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
        let package = dir.path().join("Film.baez");
        let mut project = Project::from_stage(stage);
        let asset = BaezAsset {
            name: "assets/tone.wav".into(),
            source: tone.clone(),
        };
        project.write_baez(&package, &[asset]).unwrap();
        std::fs::remove_file(&tone).unwrap();

        let evaluator =
            crate::AnimEvaluator::new(None).with_assets(AssetFiles::open(Some(&package)));
        for comp in ["/comp", "/outer"] {
            let place = |asset: &PrimView<'_>| evaluator.footage_file(asset);
            let mut mix = bae_media::mix::AudioMix::with_files(&project.stage, &path(comp), &place);
            let mut out = vec![[0.0; 2]; 480];
            mix.render(4800, 48_000, &mut out).unwrap();
            assert!(out.iter().any(|s| s[0].abs() > 0.1), "{comp} is silent");
        }
        // Effects that listen to the layer hear it too, silence around it.
        let mut evaluator = evaluator;
        let frames = crate::eval::EvaluatorFrames {
            stage: &project.stage,
            evaluator: &mut evaluator,
        };
        let layer = path("/comp/layers/tone");
        let facts = crate::graph::CompFrames::layer_facts(&frames, &layer).unwrap();
        let sound = facts.source.unwrap().sound.unwrap();
        let heard = |from: f64| sound.read(from, 4, 48_000).unwrap();
        let loud = 8000.0 / 32768.0;
        assert_eq!(heard(0.0), [loud; 8]);
        assert_eq!(heard(-1.0), [0.0; 8]);
        assert_eq!(heard(5.0), [0.0; 8]);
        // A comp sounds as its layers do, and is read again after an edit that is heard.
        let shows = path("/outer/layers/comp");
        let comp = crate::graph::CompFrames::comp_sound(&frames, &shows, None).unwrap();
        assert_eq!(comp.read(0.0, 4, 48_000).unwrap(), [loud; 8]);
        assert_eq!(comp.read(2.0, 4, 48_000).unwrap(), [0.0; 8]);
        let again = crate::graph::CompFrames::comp_sound(&frames, &shows, Some(&comp));
        assert!(Arc::ptr_eq(&comp, &again.unwrap()));
        let mut stage = project.stage;
        let mute = Op::SetValue {
            path: path("/comp/layers/tone"),
            attr: "audio_enabled".into(),
            value: Some(Value::Bool(false)),
        };
        stage
            .transact(&AuthorId::system(), "mute", |tx| tx.apply(mute))
            .unwrap();
        let frames = crate::eval::EvaluatorFrames {
            stage: &stage,
            evaluator: &mut evaluator,
        };
        let muted = crate::graph::CompFrames::comp_sound(&frames, &shows, Some(&comp)).unwrap();
        assert_eq!(muted.read(0.0, 4, 48_000).unwrap(), [0.0; 8]);
    }
}
