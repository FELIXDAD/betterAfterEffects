//! Illustrator and PDF files as footage: the artwork of their first artboard.
//! Whoever looks at a file off the UI thread has read all of it, so what it drew
//! is handed on to who draws the footage next.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use bae_vector::VectorScene;

use crate::Error;

/// How long a file is and when it was written.
pub type Stamp = (u64, Option<SystemTime>);

/// `None`: it is not there.
pub fn stamp(file: &Path) -> Option<Stamp> {
    let info = std::fs::metadata(file).ok()?;
    Some((info.len(), info.modified().ok()))
}

struct Read {
    file: PathBuf,
    stamp: Option<Stamp>,
    scene: Arc<VectorScene>,
}

/// The files read last that nobody has drawn yet.
static READ: Mutex<VecDeque<Read>> = Mutex::new(VecDeque::new());
/// As many of them. (An import reads hundreds that may never be drawn.)
const KEPT: usize = 8;

/// Reads `file`: the size of its first artboard, whose artwork is kept for
/// [`scene`]. A file being written is an error.
pub fn read(file: &Path) -> Result<[f64; 2], Error> {
    let stamp = stamp(file);
    let (size, scene) = draw(file)?;
    let mut read = READ.lock().unwrap();
    read.retain(|r| r.file != file);
    if read.len() == KEPT {
        read.pop_front();
    }
    let file = file.to_owned();
    read.push_back(Read { file, stamp, scene });
    Ok(size)
}

/// The artwork of the first artboard of `file`, as it is since `stamp`.
pub fn scene(file: &Path, stamp: Option<Stamp>) -> Result<Arc<VectorScene>, Error> {
    let mut read = READ.lock().unwrap();
    if let Some(at) = read.iter().position(|r| r.file == file)
        && let Some(read) = read.remove(at)
        && read.stamp == stamp
    {
        return Ok(read.scene);
    }
    drop(read);
    Ok(draw(file)?.1)
}

fn draw(file: &Path) -> Result<([f64; 2], Arc<VectorScene>), Error> {
    let document = crate::read_document(file)?;
    let Some(board) = document.artboards.first() else {
        return Err(Error::Unsupported("a file without artboards".into()));
    };
    let scene = VectorScene::from_group(&board.to_shape_group());
    Ok((board.size, Arc::new(scene)))
}

/// Whether `file` ends as an Illustrator or PDF file does: one that is being
/// written into does not yet, and may be read all the same.
pub fn is_whole(file: &Path) -> bool {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let end = || {
        let mut file = std::fs::File::open(file)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(1024)))?;
        let mut end = Vec::new();
        file.take(1024).read_to_end(&mut end)?;
        std::io::Result::Ok(end)
    };
    end().is_ok_and(|end| end.windows(5).any(|w| w == b"%%EOF"))
}
