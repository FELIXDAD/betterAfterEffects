//! Photoshop files.

use bae_interop_psd::import::Document;

/// The layered file at `path`, read here and now.
pub fn read(path: &std::path::Path) -> Result<Document, String> {
    let file = bae_media::psd::prepare(path, false).map_err(|e| e.to_string())?;
    let document = bae_interop_psd::import::describe(&file).map_err(|e| e.to_string())?;
    bae_media::psd::keep_for_open(file);
    Ok(document)
}

/// The file at `path` as one picture, its layers merged.
pub fn merged_footage(path: &std::path::Path) -> Result<bae_motion::ImportFile, String> {
    use bae_model::Value;
    let document = read(path)?;
    if !document.merged {
        return Err(format!("{} has no saved composite", path.display()));
    }
    let [width, height] = document.size;
    Ok(bae_motion::ImportFile {
        path: path.to_string_lossy().into_owned(),
        name: None,
        attrs: std::collections::BTreeMap::from([
            ("width".into(), Value::Int(width.into())),
            ("height".into(), Value::Int(height.into())),
            ("has_video".into(), Value::Bool(true)),
            ("has_audio".into(), Value::Bool(false)),
            ("alpha_mode".into(), Value::Enum("straight".into())),
        ]),
        folder: None,
        markers: Vec::new(),
    })
}

/// A script's import of the layered file at `path` as a composition: what
/// `item.import_photoshop` takes, its layer styles editable.
pub fn script_photoshop(
    path: &std::path::Path,
    kind: bae_motion::photoshop::ImportKind,
) -> Result<serde_json::Value, String> {
    let document = read(path)?;
    let defaults = crate::ImportDefaults::default();
    Ok(serde_json::json!({
        "file": path, "document": document, "kind": kind, "editable": true, "ignore_styles": false,
        "fps": defaults.sequence_fps, "duration": defaults.still_duration, "parent": "/",
    }))
}
