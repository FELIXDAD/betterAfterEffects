//! File > Import > File on Windows: an IFileOpenDialog with AE's options added
//! through IFileDialogCustomize (AE 26, `docs/reference/ae/ui/dialogs.md` §15):
//!
//! * Import As: Footage / Composition / Composition - Retain Layer Sizes,
//!   enabled only while a layered Photoshop file is selected.
//! * Sequence Options: "<Format> Sequence" for the selected still (ticked when
//!   its name is numbered; "Sequence not available" otherwise) and Force
//!   alphabetical order, enabled only while the sequence box is ticked.
//! * Import Options: Create Composition.
//! * Import Folder, beside Import / Cancel: imports the selected folder, else
//!   the folder being shown.
//!
//! One file for an item that is there already (Replace Footage, Set Proxy) is
//! chosen here too, with the sequence options only.
//!
//! What the options offer for a file is decided in [`super::import_options`].

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use bae_media::MediaFormats;
use bae_ui::files::{ImportSelection, OpenRequest};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    CDCONTROLSTATEF, CDCS_ENABLEDVISIBLE, CDCS_VISIBLE, FDE_OVERWRITE_RESPONSE,
    FDE_SHAREVIOLATION_RESPONSE, FDEOR_DEFAULT, FDESVR_DEFAULT, FOS_ALLOWMULTISELECT,
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FileOpenDialog, IFileDialog,
    IFileDialogControlEvents, IFileDialogControlEvents_Impl, IFileDialogCustomize,
    IFileDialogEvents, IFileDialogEvents_Impl, IFileOpenDialog, IShellItem, IShellItemArray,
};
use windows::core::{BOOL, HRESULT, HSTRING, Interface, PCWSTR, Ref, implement};

use super::import_options::{acceptable_extensions, is_layered, sequence_check};
use super::win_save::{Com, item_path};
use crate::i18n::tr;

const KIND_GROUP: u32 = 1;
const KIND: u32 = 2;
const SEQUENCE_GROUP: u32 = 3;
const SEQUENCE: u32 = 4;
const ALPHABETICAL: u32 = 5;
const OPTIONS_GROUP: u32 = 6;
const CREATE_COMP: u32 = 7;
const IMPORT_FOLDER: u32 = 8;

/// Show the dialog; empty `paths` when cancelled (or it could not be shown).
pub fn pick(request: &OpenRequest, parent: Option<HWND>) -> ImportSelection {
    let _com = Com::init();
    show(request, parent).unwrap_or_else(|error| {
        tracing::warn!("import dialog: {error}");
        ImportSelection {
            paths: Vec::new(),
            sequences: true,
            alphabetical: false,
            create_comp: false,
            photoshop_kind: Default::default(),
        }
    })
}

/// The dialog's events: the options follow the selection; Import Folder
/// closes the dialog with the folder in `folder`.
#[implement(IFileDialogEvents, IFileDialogControlEvents)]
struct Events {
    formats: MediaFormats,
    multiple: bool,
    folder: Rc<RefCell<Option<PathBuf>>>,
}

fn show(request: &OpenRequest, parent: Option<HWND>) -> windows::core::Result<ImportSelection> {
    // SAFETY: COM is initialized on this thread (`pick`); the class and interface
    // are the documented FileOpenDialog / IFileOpenDialog pair.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)? };
    let formats = MediaFormats::builtin();
    configure(&dialog, request, &formats)?;
    let customize: IFileDialogCustomize = dialog.cast()?;
    let folder = Rc::new(RefCell::new(None));
    let events: IFileDialogEvents = Events {
        formats,
        multiple: request.multiple,
        folder: folder.clone(),
    }
    .into();
    // SAFETY: `dialog`, `customize` and `events` are live COM objects on this
    // thread; Show is modal and returns before they are released, and the events
    // are unadvised before `folder` is read. The controls keep their state after
    // Show returns.
    unsafe {
        let cookie = dialog.Advise(&events)?;
        let shown = dialog.Show(parent);
        let _ = dialog.Unadvise(cookie);
        let checked = |id| customize.GetCheckButtonState(id).is_ok_and(|b| b.as_bool());
        let enabled = |id| {
            customize
                .GetControlState(id)
                .is_ok_and(|s| s == CDCS_ENABLEDVISIBLE)
        };
        let photoshop_kind = match customize.GetSelectedControlItem(KIND) {
            Ok(1) => bae_model::psd::ImportKind::Composition,
            Ok(2) => bae_model::psd::ImportKind::RetainSize,
            _ => bae_model::psd::ImportKind::Footage,
        };
        let create_comp = checked(CREATE_COMP);
        // Import Folder: the folder's sequences are found as when it is dropped.
        if let Some(folder) = folder.borrow_mut().take() {
            return Ok(ImportSelection {
                paths: vec![folder],
                sequences: true,
                alphabetical: false,
                create_comp,
                photoshop_kind,
            });
        }
        let paths = match shown {
            Ok(()) => dialog.GetResults().map(|items| paths(&items))?,
            Err(_) => Vec::new(), // cancelled
        };
        let sequences = enabled(SEQUENCE) && checked(SEQUENCE);
        Ok(ImportSelection {
            paths,
            sequences,
            alphabetical: sequences && checked(ALPHABETICAL),
            create_comp,
            photoshop_kind,
        })
    }
}

fn configure(
    dialog: &IFileOpenDialog,
    request: &OpenRequest,
    formats: &MediaFormats,
) -> windows::core::Result<()> {
    let spec = acceptable_extensions(formats)
        .iter()
        .map(|e| format!("*.{e}"))
        .collect::<Vec<_>>()
        .join(";");
    let names = [
        HSTRING::from(tr("All Acceptable Files")),
        HSTRING::from(tr("All Files (*.*)")),
    ];
    let specs = [HSTRING::from(spec), HSTRING::from("*.*")];
    let types: Vec<COMDLG_FILTERSPEC> = names
        .iter()
        .zip(&specs)
        .map(|(name, spec)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        })
        .collect();
    let customize: IFileDialogCustomize = dialog.cast()?;
    let label = |text: &str| HSTRING::from(text);
    // SAFETY: every string passed (including the ones `types` points into) is an
    // HSTRING that outlives these calls; the dialog copies what it keeps.
    unsafe {
        dialog.SetTitle(&label(&request.title))?;
        dialog.SetFileTypes(&types)?;
        dialog.SetFileTypeIndex(1)?;
        let options =
            dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST;
        dialog.SetOptions(options)?;
        if !request.multiple {
            add_sequence_options(&customize)?;
            return follow_still(&customize, formats, &[]);
        }
        dialog.SetOptions(options | FOS_ALLOWMULTISELECT)?;
        dialog.SetOkButtonLabel(&label(tr("Import")))?;

        customize.StartVisualGroup(KIND_GROUP, &label(tr("Import As:")))?;
        customize.AddComboBox(KIND)?;
        for (i, kind) in ["Footage", "Composition", "Composition - Retain Layer Sizes"]
            .into_iter()
            .enumerate()
        {
            customize.AddControlItem(KIND, i as u32, &label(tr(kind)))?;
        }
        customize.SetSelectedControlItem(KIND, 0)?;
        customize.EndVisualGroup()?;

        add_sequence_options(&customize)?;

        customize.StartVisualGroup(OPTIONS_GROUP, &label(tr("Import Options:")))?;
        customize.AddCheckButton(CREATE_COMP, &label(tr("Create Composition")), false)?;
        customize.EndVisualGroup()?;

        customize.AddPushButton(IMPORT_FOLDER, &label(tr("Import Folder")))?;
        customize.MakeProminent(IMPORT_FOLDER)?;
    }
    follow_selection(&customize, formats, &[])
}

fn add_sequence_options(customize: &IFileDialogCustomize) -> windows::core::Result<()> {
    let label = |text: &str| HSTRING::from(text);
    // SAFETY: `customize` is the live dialog's customization interface; the
    // label strings outlive the calls.
    unsafe {
        customize.StartVisualGroup(SEQUENCE_GROUP, &label(tr("Sequence Options:")))?;
        customize.AddCheckButton(SEQUENCE, &label(tr("Sequence not available")), false)?;
        customize.AddCheckButton(ALPHABETICAL, &label(tr("Force alphabetical order")), false)?;
        customize.EndVisualGroup()
    }
}

/// Sets the options for the selected files.
fn follow_selection(
    customize: &IFileDialogCustomize,
    formats: &MediaFormats,
    selected: &[PathBuf],
) -> windows::core::Result<()> {
    let layered = selected.iter().any(|p| is_layered(p));
    // SAFETY: `customize` is the live dialog's customization interface.
    unsafe {
        customize.SetControlState(KIND, state(layered))?;
        if !layered {
            customize.SetSelectedControlItem(KIND, 0)?;
        }
    }
    follow_still(customize, formats, selected)
}

/// The sequence box for the selected files: the first one decides (AE).
fn follow_still(
    customize: &IFileDialogCustomize,
    formats: &MediaFormats,
    selected: &[PathBuf],
) -> windows::core::Result<()> {
    let check = sequence_check(formats, selected.first().map(PathBuf::as_path));
    // SAFETY: `customize` is the live dialog's customization interface; the
    // label string outlives the call.
    unsafe {
        customize.SetControlLabel(SEQUENCE, &HSTRING::from(&check.label))?;
        customize.SetCheckButtonState(SEQUENCE, check.checked)?;
        customize.SetControlState(SEQUENCE, state(check.enabled))?;
    }
    follow_sequence(customize)
}

/// Force alphabetical order only applies to a ticked sequence box.
fn follow_sequence(customize: &IFileDialogCustomize) -> windows::core::Result<()> {
    // SAFETY: `customize` is the live dialog's customization interface.
    unsafe {
        let on = customize.GetControlState(SEQUENCE)? == CDCS_ENABLEDVISIBLE
            && customize.GetCheckButtonState(SEQUENCE)?.as_bool();
        customize.SetControlState(ALPHABETICAL, state(on))
    }
}

fn state(enabled: bool) -> CDCONTROLSTATEF {
    if enabled {
        CDCS_ENABLEDVISIBLE
    } else {
        CDCS_VISIBLE
    }
}

/// The file-system paths of `items`.
fn paths(items: &IShellItemArray) -> Vec<PathBuf> {
    // SAFETY: `items` is a live shell item array; indices stay below its count.
    unsafe {
        let count = items.GetCount().unwrap_or(0);
        (0..count)
            .filter_map(|i| items.GetItemAt(i).ok())
            .filter_map(|item| item_path(&item))
            .collect()
    }
}

/// What is selected in the dialog's file list right now.
fn selection(dialog: &IFileDialog) -> Vec<PathBuf> {
    // SAFETY: `dialog` is the live dialog calling back; GetSelectedItems is
    // documented for use while it is shown.
    unsafe {
        if let Ok(open) = dialog.cast::<IFileOpenDialog>()
            && let Ok(items) = open.GetSelectedItems()
        {
            return paths(&items);
        }
        dialog
            .GetCurrentSelection()
            .ok()
            .and_then(|item| item_path(&item))
            .into_iter()
            .collect()
    }
}

impl IFileDialogEvents_Impl for Events_Impl {
    fn OnFileOk(&self, _pfd: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnFolderChanging(
        &self,
        _pfd: Ref<'_, IFileDialog>,
        _psifolder: Ref<'_, IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnFolderChange(&self, _pfd: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnSelectionChange(&self, pfd: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
        let Some(dialog) = pfd.as_ref() else {
            return Ok(());
        };
        let customize: IFileDialogCustomize = dialog.cast()?;
        let follow = if self.multiple {
            follow_selection
        } else {
            follow_still
        };
        follow(&customize, &self.formats, &selection(dialog))
    }

    fn OnShareViolation(
        &self,
        _pfd: Ref<'_, IFileDialog>,
        _psi: Ref<'_, IShellItem>,
    ) -> windows::core::Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDESVR_DEFAULT)
    }

    fn OnTypeChange(&self, _pfd: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnOverwrite(
        &self,
        _pfd: Ref<'_, IFileDialog>,
        _psi: Ref<'_, IShellItem>,
    ) -> windows::core::Result<FDE_OVERWRITE_RESPONSE> {
        Ok(FDEOR_DEFAULT)
    }
}

impl IFileDialogControlEvents_Impl for Events_Impl {
    fn OnItemSelected(
        &self,
        _pfdc: Ref<'_, IFileDialogCustomize>,
        _dwidctl: u32,
        _dwiditem: u32,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnButtonClicked(
        &self,
        pfdc: Ref<'_, IFileDialogCustomize>,
        dwidctl: u32,
    ) -> windows::core::Result<()> {
        let Some(customize) = pfdc.as_ref() else {
            return Ok(());
        };
        if dwidctl != IMPORT_FOLDER {
            return Ok(());
        }
        let dialog: IFileDialog = customize.cast()?;
        // The selected folder, else the one being shown.
        let folder = selection(&dialog)
            .into_iter()
            .find(|p| p.is_dir())
            // SAFETY: `dialog` is the live dialog calling back.
            .or_else(|| unsafe { dialog.GetFolder() }.ok().and_then(|i| item_path(&i)));
        if let Some(folder) = folder {
            *self.folder.borrow_mut() = Some(folder);
            // SAFETY: Close is documented to be called from the dialog's callbacks;
            // Show returns this code and `show` takes the folder.
            let _ = unsafe { dialog.Close(HRESULT::from_win32(ERROR_CANCELLED.0)) };
        }
        Ok(())
    }

    fn OnCheckButtonToggled(
        &self,
        pfdc: Ref<'_, IFileDialogCustomize>,
        dwidctl: u32,
        _bchecked: BOOL,
    ) -> windows::core::Result<()> {
        match pfdc.as_ref() {
            Some(customize) if dwidctl == SEQUENCE => follow_sequence(customize),
            _ => Ok(()),
        }
    }

    fn OnControlActivating(
        &self,
        _pfdc: Ref<'_, IFileDialogCustomize>,
        _dwidctl: u32,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! The dialog configured and driven through its COM interfaces, without
    //! showing it (CI has no desktop to click on).

    use std::fs;

    use super::*;

    fn setup(multiple: bool) -> (Com, IFileOpenDialog, IFileDialogCustomize, MediaFormats) {
        let com = Com::init();
        // SAFETY: COM was just initialized on this thread.
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let formats = MediaFormats::builtin();
        let request = OpenRequest {
            title: "Import File".to_owned(),
            multiple,
            ..Default::default()
        };
        configure(&dialog, &request, &formats).unwrap();
        let customize = dialog.cast().unwrap();
        (com, dialog, customize, formats)
    }

    fn check(customize: &IFileDialogCustomize, id: u32) -> (bool, bool) {
        // SAFETY: live COM object on this thread.
        unsafe {
            (
                customize.GetControlState(id).unwrap() == CDCS_ENABLEDVISIBLE,
                customize.GetCheckButtonState(id).unwrap().as_bool(),
            )
        }
    }

    #[test]
    fn options_follow_the_selected_file() {
        let (_com, dialog, customize, formats) = setup(true);
        // SAFETY: live COM object on this thread.
        let options = unsafe { dialog.GetOptions() }.unwrap();
        assert!(options.contains(FOS_ALLOWMULTISELECT));
        // Nothing selected: no sequence, no Import As.
        assert_eq!(check(&customize, SEQUENCE), (false, false));
        assert!(!check(&customize, ALPHABETICAL).0);
        // A numbered still: its sequence, ticked; alphabetical order offered.
        follow_selection(&customize, &formats, &[PathBuf::from("C:/a/shot_0001.png")]).unwrap();
        assert_eq!(check(&customize, SEQUENCE), (true, true));
        assert!(check(&customize, ALPHABETICAL).0);
        // Unticked by the user: alphabetical order is off again.
        // SAFETY: live COM objects on this thread; the event is called the way
        // the dialog would call it.
        unsafe {
            customize.SetCheckButtonState(SEQUENCE, false).unwrap();
        }
        follow_sequence(&customize).unwrap();
        assert!(!check(&customize, ALPHABETICAL).0);
        // A single still: one frame by default, the sequence can be ticked.
        follow_selection(&customize, &formats, &[PathBuf::from("C:/a/logo.png")]).unwrap();
        assert_eq!(check(&customize, SEQUENCE), (true, false));
        // A movie: no sequence. A Photoshop file: Import As.
        follow_selection(&customize, &formats, &[PathBuf::from("C:/a/clip.mov")]).unwrap();
        assert_eq!(check(&customize, SEQUENCE), (false, false));
        // SAFETY: live COM object on this thread.
        let kind = |c: &IFileDialogCustomize| unsafe { c.GetControlState(KIND) }.unwrap();
        assert_eq!(kind(&customize), CDCS_VISIBLE);
        follow_selection(&customize, &formats, &[PathBuf::from("C:/a/layers.psd")]).unwrap();
        assert_eq!(kind(&customize), CDCS_ENABLEDVISIBLE);
    }

    /// Replace Footage: one file, and only whether it is read as a sequence.
    #[test]
    fn a_replacement_offers_its_sequence_only() {
        let (_com, dialog, customize, formats) = setup(false);
        // SAFETY: live COM object on this thread.
        let options = unsafe { dialog.GetOptions() }.unwrap();
        assert!(!options.contains(FOS_ALLOWMULTISELECT));
        for id in [KIND, CREATE_COMP, IMPORT_FOLDER] {
            // SAFETY: live COM object on this thread.
            let there = unsafe { customize.GetControlState(id) };
            assert!(there.is_err(), "{id}: {there:?}");
        }
        assert_eq!(check(&customize, SEQUENCE), (false, false));
        let file = |name: &str| [PathBuf::from("C:/a").join(name)];
        follow_still(&customize, &formats, &file("shot_0001.png")).unwrap();
        assert_eq!(check(&customize, SEQUENCE), (true, true));
        assert!(check(&customize, ALPHABETICAL).0);
        follow_still(&customize, &formats, &file("clip.mov")).unwrap();
        assert_eq!(check(&customize, SEQUENCE), (false, false));
    }

    #[test]
    fn import_folder_picks_the_folder_and_closes() {
        let dir = tempfile::tempdir().unwrap();
        let plates = dir.path().join("plates");
        fs::create_dir(&plates).unwrap();
        let (_com, dialog, customize, formats) = setup(true);
        let folder = Rc::new(RefCell::new(None));
        let events: IFileDialogControlEvents = Events {
            formats,
            multiple: true,
            folder: folder.clone(),
        }
        .into();
        // SAFETY: live COM objects on this thread; the folder item is created
        // from an existing path.
        unsafe {
            let item: IShellItem = windows::Win32::UI::Shell::SHCreateItemFromParsingName(
                &HSTRING::from(&*plates),
                None,
            )
            .unwrap();
            dialog.SetFolder(&item).unwrap();
            events.OnButtonClicked(&customize, IMPORT_FOLDER).unwrap();
        }
        let picked = folder.borrow_mut().take().expect("a folder");
        assert!(crate::document::same_path(&picked, &plates), "{picked:?}");
    }
}
