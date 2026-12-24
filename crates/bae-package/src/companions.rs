//! Files a 3D model reads besides its own: the buffers and textures of a
//! `.gltf`, the material libraries of an `.obj` and their textures, the
//! textures of an `.fbx`. They go with the model under the same relative names,
//! in a folder of its own.

use bae_model::ColdSort as _;
use std::path::{Path, PathBuf};

use serde_json::Value as Json;

/// The other files the model at `path` reads, as far as they are there.
/// `pictures`: a folder its pictures are looked for in as well.
pub(crate) fn companions(path: &Path, pictures: Option<&Path>) -> Vec<PathBuf> {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    let own = path.file_stem().unwrap_or_default().to_string_lossy();
    let names = match extension.as_deref() {
        Some("gltf") => std::fs::read(path)
            .ok()
            .and_then(|b| bae_model::read_json(&b).ok())
            .map(|doc| gltf_names(&doc))
            .unwrap_or_default(),
        Some("obj") => obj_names(path),
        Some("fbx") => std::fs::read(path).map_or_else(|_| Vec::new(), |b| fbx_names(&b)),
        _ => return Vec::new(),
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    // Where bae-render looks for a picture that is not where the file says.
    let around = [
        String::new(),
        format!("{own}.fbm/"),
        "textures/".into(),
        "Textures/".into(),
        "tex/".into(),
        "maps/".into(),
        "images/".into(),
    ];
    let mut out: Vec<PathBuf> = names
        .into_iter()
        .filter_map(|n| {
            let last = n.rsplit('/').next().unwrap_or(&n).to_owned();
            let beside = around.iter().map(|d| format!("{d}{last}"));
            // Below the model's folder: elsewhere it has no place of its own next
            // to the copy.
            std::iter::once(n.clone())
                .chain(beside)
                .filter(|n| crate::container::is_safe_name(n))
                .map(|n| dir.join(n))
                .chain(pictures.map(|p| p.join(&last)))
                .find(|p| p.is_file())
        })
        .collect();
    out.cold_sort();
    out.dedup();
    out
}

/// The pictures an FBX names (binary or text): its paths end like one and
/// begin after a quote or a byte no path has.
fn fbx_names(bytes: &[u8]) -> Vec<String> {
    const ENDS: [&str; 9] = [
        "png", "jpg", "jpeg", "tga", "tif", "tiff", "bmp", "psd", "exr",
    ];
    let inside = |b: &u8| *b >= b' ' && !b"\"<>|*?".contains(b);
    let mut out: Vec<String> = Vec::new();
    for dot in bytes.iter().enumerate().filter(|(_, b)| **b == b'.') {
        let after = &bytes[dot.0 + 1..];
        let end = after
            .iter()
            .take(5)
            .take_while(|b| b.is_ascii_alphanumeric());
        let end = &after[..end.count()];
        if !ENDS.iter().any(|e| end.eq_ignore_ascii_case(e.as_bytes())) {
            continue;
        }
        let from = dot.0.saturating_sub(1024);
        let head = &bytes[from..dot.0];
        let begin = head.iter().rposition(|b| !inside(b)).map_or(0, |i| i + 1);
        let name = &bytes[from + begin..dot.0 + 1 + end.len()];
        if let Ok(name) = std::str::from_utf8(name) {
            let name = name.replace('\\', "/");
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

fn gltf_names(doc: &Json) -> Vec<String> {
    ["buffers", "images"]
        .iter()
        .filter_map(|key| doc.get(key)?.as_array())
        .flatten()
        .filter_map(|item| item.get("uri")?.as_str())
        .filter(|uri| !uri.starts_with("data:"))
        .map(|uri| uri.replace("%20", " "))
        .collect()
}

fn obj_names(path: &Path) -> Vec<String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let read = |p: &Path| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned());
    let words = |line: &str, key: &str| -> Option<Vec<String>> {
        let rest = line.trim().strip_prefix(key)?;
        rest.starts_with(char::is_whitespace)
            .then(|| rest.split_whitespace().map(str::to_owned).collect())
    };
    let mut names = Vec::new();
    for line in read(path).unwrap_or_default().lines() {
        for library in words(line, "mtllib").unwrap_or_default() {
            for line in read(&dir.join(&library)).unwrap_or_default().lines() {
                names.extend(words(line, "map_Kd").and_then(|w| w.last().cloned()));
            }
            names.push(library);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_names_its_textures() {
        let dir = tempfile::tempdir().unwrap();
        let put = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        };
        let obj = put("cube.obj", "mtllib cube.mtl\nv 0 0 0\n");
        put("cube.mtl", "newmtl a\nmap_Kd tex/wood.png\n");
        put("tex/wood.png", "w");
        let gltf = put(
            "a.gltf",
            r#"{"buffers":[{"uri":"a%20b.bin"},{"uri":"data:x;base64,AA"}],
                "images":[{"uri":"tex/wood.png"},{"uri":"../out.png"},{"uri":"gone.png"}]}"#,
        );
        put("a b.bin", "b");
        let names = |p: &Path| -> Vec<String> {
            companions(p, None)
                .iter()
                .map(|c| bae_model::asset::to_slash(c.strip_prefix(dir.path()).unwrap()))
                .collect()
        };
        assert_eq!(names(&obj), ["cube.mtl", "tex/wood.png"]);
        assert_eq!(names(&gltf), ["a b.bin", "tex/wood.png"]);
        // In an FBX they are where its writer had them; what is here counts,
        // and the folder the user gave.
        let fbx = put(
            "b.fbx",
            "Kaydara\0S\u{19}\0\0\0C:\\work\\maps\\stone.JPG\0 \"..\\tex\\wood.png\" \"gone.tga\"",
        );
        put("maps/stone.JPG", "s");
        let given = tempfile::tempdir().unwrap();
        std::fs::write(given.path().join("gone.tga"), "g").unwrap();
        assert_eq!(names(&fbx), ["maps/stone.JPG", "tex/wood.png"]);
        let all = companions(&fbx, Some(given.path()));
        assert!(all.contains(&given.path().join("gone.tga")), "{all:?}");
    }
}
