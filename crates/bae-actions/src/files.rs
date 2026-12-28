//! Native file choosers for modules (File > Import, Replace Footage, render
//! output …). The shell provides the platform's open panel as the app resource
//! [`SharedFilePicker`]; tests and hosts without native dialogs provide
//! another one (or none: choosing is then cancelled).
//!
//! Choosing blocks until the panel closes, like AE's modal file dialogs, so
//! call it from an action handler (after the frame), never while drawing.

use std::path::PathBuf;
use std::sync::Arc;

/// What to choose.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenRequest {
    /// Panel title (translated).
    pub title: String,
    /// File type filters: label and extensions without dots. Empty = all files.
    pub filters: Vec<(String, Vec<String>)>,
    /// Several files may be chosen.
    pub multiple: bool,
    /// Folders may be chosen too (macOS; Windows panels pick files only).
    pub folders: bool,
}

/// What a save panel asks for.
#[derive(Clone, Debug, Default)]
pub struct SaveRequest {
    /// Panel title (translated).
    pub title: String,
    /// File type filters: label and extensions without dots.
    pub filters: Vec<(String, Vec<String>)>,
    /// Folder the panel starts in.
    pub directory: Option<PathBuf>,
    /// Suggested file name.
    pub file_name: String,
}

/// Files and footage options confirmed together in the import panel.
pub struct ImportSelection {
    pub paths: Vec<PathBuf>,
    pub sequences: bool,
    pub alphabetical: bool,
    pub create_comp: bool,
    pub photoshop_kind: bae_model::psd::ImportKind,
}

/// A native open panel.
pub trait FilePicker: Send + Sync {
    /// A directory explicitly chosen by the user for a scoped operation.
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        None
    }
    /// The chosen files (and folders, when allowed); empty when cancelled.
    fn open(&self, request: &OpenRequest) -> Vec<PathBuf>;

    /// Footage files, with how they are read. Not `multiple`: one file for
    /// an item that is there already (Replace Footage), so only the options
    /// for a picture's sequence are offered.
    fn import(&self, request: &OpenRequest) -> ImportSelection {
        ImportSelection {
            paths: self.open(request),
            sequences: true,
            alphabetical: false,
            create_comp: false,
            photoshop_kind: Default::default(),
        }
    }

    /// A native save panel: the chosen path, `None` when cancelled (or when
    /// the picker has none).
    fn save(&self, _request: &SaveRequest) -> Option<PathBuf> {
        None
    }
}

/// Where the open project is saved (`None`: not saved yet), as an app
/// resource the shell keeps up to date (Reveal Project in Finder).
#[derive(Clone, Debug, Default)]
pub struct ProjectFile(
    Arc<std::sync::Mutex<Option<PathBuf>>>,
    Arc<std::sync::atomic::AtomicBool>,
    Arc<std::sync::Mutex<Option<PathBuf>>>,
);

impl ProjectFile {
    /// Whether it has unsaved changes, as the window's title says.
    pub fn dirty(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_dirty(&self, dirty: bool) {
        self.1.store(dirty, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn get(&self) -> Option<PathBuf> {
        self.0.lock().unwrap().clone()
    }

    pub fn set(&self, path: Option<PathBuf>) {
        *self.0.lock().unwrap() = path;
        *self.2.lock().unwrap() = None;
    }

    /// What the project is called: its file, or the name alone of one that has
    /// none and yet a name (one of an older After Effects, "Film (converted).aep").
    pub fn named(&self) -> Option<PathBuf> {
        self.get().or_else(|| self.2.lock().unwrap().clone())
    }

    /// The name of a project without a file ([`Self::named`]), after [`Self::set`].
    pub fn set_name(&self, name: Option<PathBuf>) {
        *self.2.lock().unwrap() = name;
    }
}

/// The file picker as an app resource.
#[derive(Clone)]
pub struct SharedFilePicker(pub Arc<dyn FilePicker>);

impl SharedFilePicker {
    pub fn new(picker: impl FilePicker + 'static) -> Self {
        SharedFilePicker(Arc::new(picker))
    }

    /// Choose with the app's picker; cancelled (empty) when there is none.
    pub fn open(resources: &bae_app::Resources, request: &OpenRequest) -> Vec<PathBuf> {
        resources
            .get::<SharedFilePicker>()
            .map(|p| p.0.open(request))
            .unwrap_or_default()
    }

    /// Choose where to save with the app's picker; `None` when cancelled or
    /// there is none.
    pub fn save(resources: &bae_app::Resources, request: &SaveRequest) -> Option<PathBuf> {
        resources.get::<SharedFilePicker>()?.0.save(request)
    }
}

impl std::fmt::Debug for SharedFilePicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedFilePicker")
    }
}
