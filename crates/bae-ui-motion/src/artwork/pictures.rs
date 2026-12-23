//! The pictures of pasted artwork: images without a file of their own get one.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};

use bae_interop_ai::AiImage;
use bae_model::Value;
use bae_motion::ImportFile;

use super::Job;
/// Beside the project, where whoever works on it too has them, and where Illustrator's transfer
/// panel puts them for After Effects; those of a project not saved yet are in BAE's data.
pub(super) fn folder(project: Option<&Path>) -> PathBuf {
    let place = project.and_then(|p| p.parent().zip(p.file_stem()));
    match place {
        Some((dir, name)) => dir
            .join(format!("{} 素材", name.to_string_lossy()))
            .join("Vector Bridge")
            .join("图片素材"),
        None => bae_platform::AppDirs::resolve()
            .map_or_else(|_| std::env::temp_dir(), |dirs| dirs.data)
            .join("Pictures")
            .join("Illustrator"),
    }
}

/// The files of `images`; those without one are written to `folder`.
pub(super) fn files(
    job: &Job,
    images: &[(String, AiImage)],
    folder: &Path,
) -> Result<Vec<ImportFile>, String> {
    if images.is_empty() {
        return Ok(Vec::new());
    }
    let write = |image: &AiImage| -> Result<ImportFile, String> {
        let file = match (&image.file, &image.pixels) {
            (Some(file), _) => file.clone(),
            (None, Some(pixels)) => {
                let file = save(image, pixels, folder).map_err(|e| e.to_string())?;
                job.written.lock().push(file.clone());
                file
            }
            (None, None) => return Err("an image without pixels".into()),
        };
        let [width, height] = image.size.map(|v| Value::Int(v.into()));
        Ok(ImportFile {
            name: file.file_name().map(|n| n.to_string_lossy().into_owned()),
            path: file.to_string_lossy().into_owned(),
            attrs: BTreeMap::from([
                ("kind".into(), Value::Enum("footage".into())),
                ("width".into(), width),
                ("height".into(), height),
                ("has_video".into(), Value::Bool(true)),
            ]),
            folder: Some("Illustrator".into()),
            markers: Vec::new(),
        })
    };
    if images.iter().any(|(_, i)| i.file.is_none()) {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    // Each on a core of its own: packing one takes a while.
    let files = std::thread::scope(|scope| {
        let threads: Vec<_> = (images.iter())
            .map(|(_, image)| scope.spawn(|| write(image)))
            .collect();
        let done = threads.into_iter().map(|t| t.join());
        done.map(|r| r.unwrap_or_else(|_| Err("a picture was not written".into())))
            .collect()
    });
    job.step("pictures");
    files
}

/// Writes `pixels` to a new PNG named after the image.
fn save(image: &AiImage, pixels: &[u8], folder: &Path) -> io::Result<PathBuf> {
    let (path, file) = new_file(image.name.as_deref(), folder)?;
    let [width, height] = image.size;
    let mut png = png::Encoder::new(BufWriter::new(file), width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.set_compression(png::Compression::Fast);
    let mut png = png.write_header()?;
    png.write_image_data(pixels)?;
    png.finish()?;
    Ok(path)
}

/// A new PNG in `folder` named `name`.
fn new_file(name: Option<&str>, folder: &Path) -> io::Result<(PathBuf, File)> {
    let name: String = (name.unwrap_or("Image").chars())
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .take(80)
        .collect();
    let name = match name.trim().trim_end_matches('.') {
        "" => "Image",
        name => name,
    };
    let mut number = 1;
    loop {
        let path = match number {
            1 => folder.join(format!("{name}.png")),
            n => folder.join(format!("{name} {n}.png")),
        };
        match File::create_new(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_beside_the_project() {
        let project = Path::new("work").join("Ad.v2.bae");
        let folder = folder(Some(&project));
        let expected = Path::new("work").join("Ad.v2 素材").join("Vector Bridge");
        assert_eq!(folder, expected.join("图片素材"));
    }

    #[test]
    fn files_do_not_replace_each_other() {
        let dir = std::env::temp_dir().join(format!("bae-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = |n: Option<&str>| {
            let (path, _) = new_file(n, &dir).unwrap();
            path.file_name().unwrap().to_string_lossy().into_owned()
        };
        assert_eq!(name(Some("a/b: c?")), "a-b- c-.png");
        assert_eq!(name(Some("a/b: c?")), "a-b- c- 2.png");
        assert_eq!(name(Some(" .. ")), "Image.png");
        assert_eq!(name(None), "Image 2.png");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
