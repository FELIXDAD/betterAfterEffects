//! The pictures of pasted artwork: images without a file of their own get one, and artwork
//! that is wanted as pictures is drawn here, not by the program it is from.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_interop_ai::{AiImage, Board, Copied, Fit, Pictures, Placing};
use bae_model::{AuthorId, Command, CommandError, FrameRate, PrimPath, Stage, Time, Value};
use bae_motion::ImportFile;
use bae_ui::Invocation;
use serde_json::Value as Json;

use super::placement::{Placement, Target};
use super::{CANCELLED, Job};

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
        let file = match &image.file {
            Some(file) => file.clone(),
            None => {
                let file = save(job, image, folder).map_err(|e| e.to_string())?;
                job.written.lock().push(file.clone());
                file
            }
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

/// The PNGs of images, by where the pixels are in memory.
pub(super) type Packed = HashMap<usize, Arc<[u8]>>;

fn place(image: &AiImage) -> Option<usize> {
    image.pixels.as_ref().map(|p| Arc::as_ptr(p).addr())
}

/// Makes the PNGs of the images in `copied`, which is still to be pasted.
pub(super) fn packed(copied: &Copied) -> Packed {
    let images = copied.images();
    std::thread::scope(|scope| {
        let threads: Vec<_> = (images.iter().filter(|i| i.file.is_none()))
            .map(|image| {
                scope.spawn(|| {
                    let png = png(image.size, image.pixels.as_ref()?).ok()?;
                    Some((place(image)?, png.into()))
                })
            })
            .collect();
        let done = threads.into_iter().map(|t| t.join());
        done.filter_map(|r| r.ok().flatten()).collect()
    })
}

/// (Packed the fastest way: a third less time than the next one, for files 3% larger.)
fn png([width, height]: [u32; 2], pixels: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut png = png::Encoder::new(&mut out, width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.set_compression(png::Compression::Fastest);
    let mut png = png.write_header()?;
    png.write_image_data(pixels)?;
    png.finish()?;
    Ok(out)
}

/// Writes the pixels of `image` to a new PNG named after it.
fn save(job: &Job, image: &AiImage, folder: &Path) -> io::Result<PathBuf> {
    let Some(pixels) = &image.pixels else {
        return Err(io::Error::other("an image without pixels"));
    };
    let ready = place(image).and_then(|p| job.packed.lock().get(&p).cloned());
    let png = match ready {
        Some(png) => png,
        None => png(image.size, pixels)?.into(),
    };
    let (path, mut file) = new_file(image.name.as_deref(), folder)?;
    file.write_all(&png)?;
    drop(file);
    bae_media::still::just_written(&path, image.size, pixels.clone());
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

/// Straight RGBA, 8 bits a channel.
pub struct Drawn {
    pub size: [u32; 2],
    pub pixels: Vec<u8>,
}

/// Draws the first frame of a comp.
pub type Draw<'d> = &'d dyn Fn(&Stage, &PrimPath) -> Result<Drawn, String>;

impl Job {
    /// Draws `copied` as pictures, `scale` pixels to a point, and gives back the same artwork
    /// made of these; on any thread.
    pub fn draw(
        &self,
        copied: &Copied,
        what: Pictures,
        scale: f64,
        target: &Target,
        draw: Draw<'_>,
    ) -> Result<Copied, String> {
        let mut images = Vec::new();
        for piece in copied.pictures(what) {
            if self.cancelled() {
                return Err(CANCELLED.into());
            }
            let size = [piece.area.width(), piece.area.height()]
                .map(|v| (v * scale - 1e-6).ceil().clamp(1.0, 16_384.0));
            let mut alone = piece.copied;
            // The comp is a whole number of pixels: the artboard as much larger.
            let board = kurbo::Rect::new(0.0, 0.0, size[0] / scale, size[1] / scale);
            alone.boards = vec![Board {
                name: String::new(),
                rect: board,
            }];
            let (stage, comp) = self.scratch(&alone, size, target)?;
            let drawn = draw(&stage, &comp)?;
            // The area leaves room for letters that may be wide.
            let whole = what == Pictures::Board;
            let Some((at, drawn)) = trimmed(drawn, whole) else {
                continue;
            };
            images.push(AiImage {
                name: piece.name,
                size: drawn.size,
                pixels: Some(Arc::new(drawn.pixels)),
                file: None,
                to_board: kurbo::Affine::translate(piece.area.origin().to_vec2())
                    * kurbo::Affine::scale(1.0 / scale)
                    * kurbo::Affine::translate((f64::from(at[0]), f64::from(at[1]))),
                opacity: 1.0,
                blend: bae_vector::BlendMode::Normal,
                hidden: false,
                clips: Vec::new(),
                tile: None,
                blends: false,
            });
        }
        self.step("draw");
        match images.is_empty() {
            true => Err("there is nothing to see in it".into()),
            false => Ok(copied.with_images(images)),
        }
    }

    /// Has the pattern fills in `copied` drawn; on any thread.
    pub fn with_patterns(&self, mut copied: Copied, target: &Target, draw: Draw<'_>) -> Copied {
        if copied.has_patterns() {
            copied.fill_patterns(&mut |tile, size| {
                let drawn = (self.scratch(tile, size.map(f64::from), target))
                    .and_then(|(stage, comp)| draw(&stage, &comp));
                match drawn {
                    Ok(drawn) => (drawn.size == size).then_some(drawn.pixels),
                    Err(why) => {
                        tracing::warn!("a pattern was not drawn: {why}");
                        None
                    }
                }
            });
            self.step("patterns");
        }
        copied
    }

    /// A project with only `copied` in a comp of `size`.
    fn scratch(
        &self,
        copied: &Copied,
        size: [f64; 2],
        target: &Target,
    ) -> Result<(Stage, PrimPath), String> {
        let mut stage = Stage::new();
        let author = AuthorId::system();
        let new = serde_json::json!({
            "name": "Picture",
            "width": size[0] as u32,
            "height": size[1] as u32,
        });
        let made = run(bae_motion::CreateComp, &mut stage, &author, new)?;
        let comp: PrimPath =
            serde_json::from_value(made["path"].clone()).map_err(|e| e.to_string())?;
        let inside = Target {
            comp: comp.clone(),
            size,
            before: Vec::new(),
            above: None,
            frame_rate: FrameRate::from_fps(30.0),
            duration: Time::from_seconds(1.0),
            pictures: target.pictures.clone(),
            start: None,
            filed: false,
            undo_group: None,
        };
        let job = Job::new(Placing {
            fit: Fit::Whole,
            board: false,
            outlines: false,
            ..self.placing
        });
        let placement = Placement::new(&job, copied, inside)?;
        // (The files of its embedded images are only for this.)
        self.scraps.lock().append(&mut job.written.lock());
        placement.all(&mut |i: &Invocation| {
            let params = i.params.clone();
            match i.id.as_str() {
                "comp.create" => run(bae_motion::CreateComp, &mut stage, &author, params),
                "layer.paste_artwork" => run(bae_motion::PasteArtwork, &mut stage, &author, params),
                "layer.add_artwork" => run(bae_motion::AddArtwork, &mut stage, &author, params),
                other => Err(format!("{other} is not for this")),
            }
        })?;
        Ok((stage, comp))
    }
}

/// Runs `command` on `stage`.
fn run<C: Command>(
    command: C,
    stage: &mut Stage,
    author: &AuthorId,
    params: Json,
) -> Result<Json, String> {
    let params = serde_json::from_value(params).map_err(|e| e.to_string())?;
    let done = stage.transact(author, C::TITLE, |tx| command.run(tx, params));
    let (made, _) = done.map_err(|e: CommandError| e.to_string())?;
    serde_json::to_value(made).map_err(|e| e.to_string())
}

/// Without the empty edges, and where that starts; `None` where nothing is drawn. `whole`: as
/// it is.
fn trimmed(drawn: Drawn, whole: bool) -> Option<([u32; 2], Drawn)> {
    let [w, h] = drawn.size.map(|v| v as usize);
    if whole {
        return Some(([0, 0], drawn));
    }
    let pixels = drawn.pixels.as_chunks::<4>().0;
    let row = |y: usize| &pixels[y * w..(y + 1) * w];
    let drawn_on = |p: &[u8; 4]| p[3] > 0;
    let seen = |y: &usize| row(*y).iter().any(drawn_on);
    let top = (0..h).find(seen)?;
    let bottom = (0..h).rfind(seen)? + 1;
    let (mut left, mut right) = (w, 0);
    for y in top..bottom {
        if let Some(first) = row(y).iter().position(drawn_on) {
            left = left.min(first);
            right = right.max(row(y).iter().rposition(drawn_on).map_or(w, |last| last + 1));
        }
    }
    let rows = (top..bottom).flat_map(|y| &row(y)[left..right]);
    let pixels = rows.flatten().copied().collect();
    let size = [(right - left) as u32, (bottom - top) as u32];
    Some(([left as u32, top as u32], Drawn { size, pixels }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_edges_are_cut_off() {
        let mut pixels = vec![0; 5 * 4 * 4];
        for (x, y) in [(1, 1), (3, 2)] {
            pixels[(y * 5 + x) * 4 + 3] = 255;
        }
        let drawn = |pixels: &[u8]| Drawn {
            size: [5, 4],
            pixels: pixels.to_vec(),
        };
        let (at, cut) = trimmed(drawn(&pixels), false).unwrap();
        assert_eq!((at, cut.size), ([1, 1], [3, 2]));
        let alphas: Vec<_> = cut.pixels.chunks(4).map(|p| p[3]).collect();
        assert_eq!(alphas, [255, 0, 0, 0, 0, 255]);
        assert_eq!(trimmed(drawn(&pixels), true).unwrap().1.size, [5, 4]);
        assert!(trimmed(drawn(&[0; 80]), false).is_none());
    }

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
