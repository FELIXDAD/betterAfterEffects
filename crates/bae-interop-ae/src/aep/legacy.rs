//! What AE 26 makes of a project an older AE saved, done the same way when
//! BAE reads one. Each rule goes by the part of the file AE added together
//! with the change, so it holds exactly for the files saved before it. The
//! rules, and the AE behaviour and public documents they rest on, are in
//! `docs/interop/ae-legacy-projects.md`.

use super::{Chunk, LayerInfo};

/// Before AE 23.0 a layer's track matte was the layer directly above it, and
/// the layer header (`ldta`) ends before the matte layer AE 23 added: the
/// layer above is the matte, as AE 26 sets it when it opens such a project.
/// `infos` are a comp's layers, topmost first.
pub(super) fn track_mattes(infos: &mut [LayerInfo]) {
    for i in 1..infos.len() {
        if infos[i].matte != 0 && infos[i].matte_layer.is_none() && infos[i].matte_above {
            infos[i].matte_layer = Some(infos[i - 1].id);
        }
    }
}

/// The project's expression engine as BAE names it: as saved (`ExEn`,
/// AE 16.0 on); a project saved before AE 16.0 has none and runs on Legacy
/// ExtendScript.
pub(super) fn expression_engine(root: &[Chunk<'_>]) -> &'static str {
    let saved = root
        .iter()
        .find(|c| c.is_list(b"ExEn"))
        .and_then(|l| l.child(b"Utf8"))
        .map(|u| u.data);
    match saved {
        Some(engine) if engine.starts_with(b"javascript") => "javascript",
        _ => "extendscript",
    }
}
