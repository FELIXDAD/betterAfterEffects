//! Files a 3D model reads besides its own: the buffers and textures of a
//! `.gltf`, the material libraries of an `.obj` and their textures. They go
//! with the model under the same relative names, in a folder of its own.

use bae_model::ColdSort as _;
use std::path::{Path, PathBuf};

use serde_json::Value as Json;

/// The other files the model at `path` reads, as far as they are there.
pub(crate) fn companions(path: &Path) -> Vec<PathBuf> {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    let names = match extension.as_deref() {
        Some("gltf") => std::fs::read(path)
            .ok()
            .and_then(|b| bae_model::read_json(&b).ok())
            .map(|doc| gltf_names(&doc))
            .unwrap_or_default(),
        Some("obj") => obj_names(path),
        _ => return Vec::new(),
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut out: Vec<PathBuf> = names
        .into_iter()
        // Below the model's folder: elsewhere it has no place of its own next
        // to the copy.
        .filter(|n| crate::container::is_safe_name(n))
        .map(|n| dir.join(n))
        .filter(|p| p.is_file())
        .collect();
    out.cold_sort();
    out.dedup();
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
            companions(p)
                .iter()
                .map(|c| bae_model::asset::to_slash(c.strip_prefix(dir.path()).unwrap()))
                .collect()
        };
        assert_eq!(names(&obj), ["cube.mtl", "tex/wood.png"]);
        assert_eq!(names(&gltf), ["a b.bin", "tex/wood.png"]);
    }
}
