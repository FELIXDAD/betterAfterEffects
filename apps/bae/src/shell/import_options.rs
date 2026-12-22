//! What the Import File dialog's options offer for the files picked so far, as
//! in AE: a "<Format> Sequence" check box for a still image (checked when its
//! name is numbered, "Sequence not available" otherwise); Import As only for
//! layered Photoshop files. The formats come from `bae-media`, so the dialogs
//! follow what BAE can import. The Windows dialog asks here for every
//! selection; the macOS panel gets the format names once.

#[cfg(any(windows, test))]
use std::path::Path;

use bae_media::MediaFormats;

#[cfg(any(windows, test))]
use crate::i18n::tr;

/// The "<Format> Sequence" check box for the first selected file.
#[cfg(any(windows, test))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequenceCheck {
    /// "PNG Sequence", or "Sequence not available".
    pub label: String,
    pub enabled: bool,
    /// AE ticks it when a numbered still is selected.
    pub checked: bool,
}

/// The check box for `first` (none selected: not available).
#[cfg(any(windows, test))]
pub fn sequence_check(formats: &MediaFormats, first: Option<&Path>) -> SequenceCheck {
    match first.and_then(|p| Some((p, still_format(formats, p)?))) {
        Some((path, name)) => SequenceCheck {
            label: tr("{} Sequence").replace("{}", &name),
            enabled: true,
            checked: numbered(path),
        },
        None => SequenceCheck {
            label: tr("Sequence not available").to_owned(),
            enabled: false,
            checked: false,
        },
    }
}

/// A layered Photoshop document (Import As applies to it).
#[cfg(any(windows, test))]
pub fn is_layered(path: &Path) -> bool {
    extension(path).is_some_and(|e| e == "psd" || e == "psb")
}

/// Every extension BAE imports, for the "All Acceptable Files" filter.
#[cfg(any(windows, test))]
pub fn acceptable_extensions(formats: &MediaFormats) -> Vec<String> {
    let mut all: Vec<String> = formats
        .iter()
        .flat_map(|f| f.extensions().iter().map(|e| e.to_ascii_lowercase()))
        .collect();
    all.extend(
        bae_media::audio::AUDIO_EXTENSIONS
            .iter()
            .map(|s| s.to_string()),
    );
    all.sort();
    all.dedup();
    all
}

/// The still formats that import as sequences: each extension (lowercase) and
/// AE's name for its format (the importer's name: "PNG", "OpenEXR").
pub fn sequence_formats(formats: &MediaFormats) -> Vec<(String, String)> {
    formats
        .iter()
        .filter(|f| f.is_image())
        .flat_map(|f| {
            f.extensions().iter().map(|e| {
                let name = match f.id() {
                    "png" => "PNG".to_owned(),
                    "jpeg" => "JPEG".to_owned(),
                    "tiff" => "TIFF".to_owned(),
                    "exr" => "OpenEXR".to_owned(),
                    "webp" => "WebP".to_owned(),
                    _ => e.to_ascii_uppercase(),
                };
                (e.to_ascii_lowercase(), name)
            })
        })
        .collect()
}

/// AE's name for the still format of `path`, when it can be read as an image
/// sequence.
#[cfg(any(windows, test))]
fn still_format(formats: &MediaFormats, path: &Path) -> Option<String> {
    let ext = extension(path)?;
    sequence_formats(formats)
        .into_iter()
        .find_map(|(e, name)| (e == ext).then_some(name))
}

#[cfg(any(windows, test))]
fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

/// A file name with a number in it (`shot_0001.png`), like the macOS panel.
#[cfg(any(windows, test))]
fn numbered(path: &Path) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.chars().any(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn stills_offer_a_named_sequence_checked_when_numbered() {
        let formats = MediaFormats::builtin();
        let check = |name: &str| sequence_check(&formats, Some(&PathBuf::from(name)));
        let png = check("shot_0001.png");
        assert!(png.enabled && png.checked);
        assert_eq!(png.label, tr("{} Sequence").replace("{}", "PNG"));
        let still = check("logo.JPG");
        assert!(still.enabled && !still.checked, "a lone still is one frame");
        assert_eq!(still.label, tr("{} Sequence").replace("{}", "JPEG"));
        assert_eq!(
            check("plate.0001.exr").label,
            tr("{} Sequence").replace("{}", "OpenEXR")
        );
        for none in ["clip_01.mov", "layers.psd", "notes.txt"] {
            let c = check(none);
            assert!(!c.enabled && !c.checked, "{none}");
            assert_eq!(c.label, tr("Sequence not available"));
        }
        assert!(!sequence_check(&formats, None).enabled);
    }

    #[test]
    fn photoshop_files_are_layered_and_every_format_is_acceptable() {
        assert!(is_layered(Path::new("a.PSD")) && is_layered(Path::new("b.psb")));
        assert!(!is_layered(Path::new("c.png")));
        let all = acceptable_extensions(&MediaFormats::builtin());
        for ext in [
            "png", "jpg", "tif", "exr", "webp", "psd", "mpg", "vob", "flv", "dv", "ac3", "ape",
            "w64", "caf", "ogv", "amr", "dts",
        ] {
            assert!(all.iter().any(|e| e == ext), "{ext} in {all:?}");
        }
    }
}
