//! Files of blocks (`*.blocks`): one record after the other, and at the end where each is. One
//! that was not finished (a crash, a power cut, somebody still writing) is read from its start as
//! far as it goes.
//!
//! ```text
//! "BAEBLOCK" version:u32 0:u32
//! [ name:16 length:u32 record ]…
//! [ name:16 offset:u64 length:u32 ]… count:u32 where the list begins:u64 "BLOCKEND"
//! ```

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use bae_model::BlockName;
use parking_lot::Mutex;

const START: &[u8; 8] = b"BAEBLOCK";
const END: &[u8; 8] = b"BLOCKEND";
const VERSION: u32 = 1;
const HEAD: u64 = 16;
/// Name and length before a record.
const RECORD_HEAD: usize = 20;
/// Of a block in the list.
const ENTRY: usize = 28;
/// After the list.
const TAIL: usize = 20;
/// No record is longer: a damaged length is not believed.
const MAX_RECORD: u32 = 1 << 30;

/// Where a record is in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub offset: u64,
    pub len: u32,
}

/// Part of a file that others may write at the end of: a file of blocks, or one in a project's.
#[derive(Clone, Debug)]
pub struct Part {
    file: Handle,
    pub path: Arc<Path>,
    pub from: u64,
    pub len: u64,
}

/// On Windows, and on a share, a file that somebody has open cannot be replaced or deleted: those
/// that others write too are open only while they are read (all who read at a time share it).
#[derive(Clone, Debug)]
enum Handle {
    Open(Arc<File>),
    WhileRead(Arc<Mutex<Weak<File>>>),
}

impl Part {
    /// All of a file as long as it is now.
    pub fn whole(path: &Path) -> io::Result<Self> {
        Self::opened(path).map(|(part, _)| part)
    }

    /// And the file: what is read while it is there is all of the same one.
    pub fn opened(path: &Path) -> io::Result<(Self, Arc<File>)> {
        let file = Arc::new(open_shared(path)?);
        let part = Part {
            len: file.metadata()?.len(),
            file: Handle::WhileRead(Arc::new(Mutex::new(Arc::downgrade(&file)))),
            path: path.into(),
            from: 0,
        };
        Ok((part, file))
    }

    /// Not held open any more: the file can go.
    pub fn closed(&self) -> Self {
        Part {
            file: Handle::WhileRead(Arc::default()),
            ..self.clone()
        }
    }

    /// `len` bytes of the same file, from `from` on.
    pub fn at(&self, from: u64, len: u64) -> Self {
        Part {
            from,
            len,
            ..self.clone()
        }
    }

    fn open(&self) -> io::Result<Arc<File>> {
        let known = match &self.file {
            Handle::Open(file) => return Ok(file.clone()),
            Handle::WhileRead(known) => known,
        };
        let mut known = known.lock();
        if let Some(file) = known.upgrade() {
            return Ok(file);
        }
        let file = Arc::new(open_shared(&self.path)?);
        *known = Arc::downgrade(&file);
        Ok(file)
    }

    fn read(&self, file: &File, at: u64, len: usize) -> io::Result<Vec<u8>> {
        if at.checked_add(len as u64).is_none_or(|end| end > self.len) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut out = vec![0; len];
        read_at(file, &mut out, self.from + at)?;
        Ok(out)
    }

    /// `len` bytes from `at` on.
    pub fn bytes(&self, at: u64, len: usize) -> io::Result<Vec<u8>> {
        self.read(&*self.open()?, at, len)
    }

    pub fn record(&self, place: Place) -> io::Result<Vec<u8>> {
        self.read(&*self.open()?, place.offset, place.len as usize)
    }

    /// The blocks in it, those from `from` on (0: all) if it is not finished; and how far it was
    /// read.
    pub fn list(&self, from: u64) -> io::Result<(Vec<(BlockName, Place)>, u64)> {
        let file = &*self.open()?;
        if from <= HEAD {
            let head = match self.read(file, 0, HEAD as usize) {
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok((Vec::new(), 0)),
                head => head?,
            };
            if head[..8] != *START || number(&head[8..]) != VERSION {
                return Err(io::Error::other(
                    "not a file of blocks, or of a later version",
                ));
            }
        }
        if let Some(list) = self.finished(file)? {
            return Ok((list, self.len));
        }
        let mut at = from.max(HEAD);
        let mut out = Vec::new();
        while at + RECORD_HEAD as u64 <= self.len {
            let head = self.read(file, at, RECORD_HEAD)?;
            let (name, len) = entry_head(&head);
            let offset = at + RECORD_HEAD as u64;
            if len == 0 || len > MAX_RECORD || offset + u64::from(len) > self.len {
                break;
            }
            out.push((name, Place { offset, len }));
            at = offset + u64::from(len);
        }
        Ok((out, at))
    }

    fn finished(&self, file: &File) -> io::Result<Option<Vec<(BlockName, Place)>>> {
        let Some(tail_at) = self.len.checked_sub(TAIL as u64).filter(|at| *at >= HEAD) else {
            return Ok(None);
        };
        let tail = self.read(file, tail_at, TAIL)?;
        let count = u64::from(number(&tail[..4]));
        let mut at = [0; 8];
        at.copy_from_slice(&tail[4..12]);
        let at = u64::from_le_bytes(at);
        if tail[12..] != *END || at.checked_add(count * ENTRY as u64) != Some(tail_at) {
            return Ok(None);
        }
        let list = self.read(file, at, (tail_at - at) as usize)?;
        let entry = |entry: &[u8; ENTRY]| {
            let mut offset = [0; 8];
            offset.copy_from_slice(&entry[16..24]);
            let place = Place {
                offset: u64::from_le_bytes(offset),
                len: number(&entry[24..]),
            };
            (entry_head(entry).0, place)
        };
        Ok(Some(
            list.as_chunks::<ENTRY>().0.iter().map(entry).collect(),
        ))
    }
}

fn number(bytes: &[u8]) -> u32 {
    let mut out = [0; 4];
    out.copy_from_slice(&bytes[..4]);
    u32::from_le_bytes(out)
}

fn entry_head(bytes: &[u8]) -> (BlockName, u32) {
    let mut name = [0; 16];
    name.copy_from_slice(&bytes[..16]);
    (BlockName(name), number(&bytes[16..]))
}

/// Writes a file of blocks.
#[derive(Debug)]
pub struct Writer {
    file: File,
    path: Arc<Path>,
    at: u64,
    blocks: Vec<(BlockName, Place)>,
}

impl Writer {
    /// A new file. (One that is there already is an error.)
    pub fn create(path: &Path) -> io::Result<Self> {
        let mut file = create_shared(path)?;
        let mut head = [0; HEAD as usize];
        head[..8].copy_from_slice(START);
        head[8..12].copy_from_slice(&VERSION.to_le_bytes());
        file.write_all(&head)?;
        Ok(Writer {
            file,
            path: path.into(),
            at: HEAD,
            blocks: Vec::new(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Bytes so far.
    pub fn size(&self) -> u64 {
        self.at
    }

    /// Writes these after the others, in one go: whoever reads meanwhile sees whole ones, and the
    /// last perhaps not yet.
    pub fn add<'r>(
        &mut self,
        records: impl IntoIterator<Item = (BlockName, &'r [u8])>,
    ) -> io::Result<Vec<(BlockName, Place)>> {
        let mut bytes = Vec::new();
        let mut new = Vec::new();
        for (name, record) in records {
            let len = u32::try_from(record.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
            bytes.extend(name.0);
            bytes.extend(len.to_le_bytes());
            let offset = self.at + bytes.len() as u64;
            bytes.extend(record);
            new.push((name, Place { offset, len }));
        }
        if let Err(e) = self.file.write_all(&bytes) {
            // What was half written is written over by the next.
            use std::io::Seek as _;
            let _ = self.file.set_len(self.at);
            let _ = self.file.seek(io::SeekFrom::Start(self.at));
            return Err(e);
        }
        self.at += bytes.len() as u64;
        self.blocks.extend(&new);
        Ok(new)
    }

    /// Its blocks can be read from now on.
    pub fn part(&self) -> io::Result<Part> {
        Ok(Part {
            file: Handle::Open(Arc::new(open_shared(&self.path)?)),
            path: self.path.clone(),
            from: 0,
            len: self.at,
        })
    }

    /// Writes where everything is. It is then complete.
    pub fn finish(mut self) -> io::Result<PathBuf> {
        let mut bytes = Vec::with_capacity(self.blocks.len() * ENTRY + TAIL);
        for (name, place) in &self.blocks {
            bytes.extend(name.0);
            bytes.extend(place.offset.to_le_bytes());
            bytes.extend(place.len.to_le_bytes());
        }
        let count = u32::try_from(self.blocks.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        bytes.extend(count.to_le_bytes());
        bytes.extend(self.at.to_le_bytes());
        bytes.extend(END);
        self.file.write_all(&bytes)?;
        Ok(self.path.to_path_buf())
    }
}

#[cfg(unix)]
fn read_at(file: &File, out: &mut [u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, out, at)
}

#[cfg(windows)]
fn read_at(file: &File, mut out: &mut [u8], mut at: u64) -> io::Result<()> {
    while !out.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(file, out, at) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                out = &mut out[n..];
                at += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// To read, while others write into it, rename it or delete it. (Rust opens files on Windows so.)
fn open_shared(path: &Path) -> io::Result<File> {
    File::open(path)
}

fn create_shared(path: &Path) -> io::Result<File> {
    File::options().write(true).create_new(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(n: u8) -> BlockName {
        BlockName([n; 16])
    }

    fn written(dir: &Path) -> (Writer, Vec<Vec<u8>>) {
        let records: Vec<Vec<u8>> = (0..5).map(|n| vec![n; 100 + usize::from(n)]).collect();
        let mut writer = Writer::create(&dir.join("a.blocks")).unwrap();
        for (n, record) in (0..).zip(&records) {
            writer.add([(name(n), &record[..])]).unwrap();
        }
        (writer, records)
    }

    fn check(part: &Part, records: &[Vec<u8>]) {
        let (list, _) = part.list(0).unwrap();
        assert_eq!(list.len(), records.len());
        for (n, (known, place)) in list.iter().enumerate() {
            assert_eq!(*known, name(n as u8));
            assert_eq!(part.record(*place).unwrap(), records[n]);
        }
    }

    #[test]
    fn a_file_is_read_finished_and_not() {
        let dir = tempfile::tempdir().unwrap();
        let (writer, records) = written(dir.path());
        check(&writer.part().unwrap(), &records);
        check(&Part::whole(&writer.path).unwrap(), &records);
        let path = writer.finish().unwrap();
        let whole = Part::whole(&path).unwrap();
        assert!(
            whole
                .finished(&File::open(&path).unwrap())
                .unwrap()
                .is_some()
        );
        check(&whole, &records);
        // In another file, as in a project.
        let bytes = std::fs::read(&path).unwrap();
        let other = dir.path().join("b");
        std::fs::write(&other, [&[9; 77][..], &bytes, &[8; 5]].concat()).unwrap();
        let part = Part {
            from: 77,
            len: bytes.len() as u64,
            ..Part::whole(&other).unwrap()
        };
        check(&part, &records);
    }

    #[test]
    fn as_much_as_was_written_is_read_and_the_rest_later() {
        let dir = tempfile::tempdir().unwrap();
        let (mut writer, records) = written(dir.path());
        let bytes = std::fs::read(&*writer.path).unwrap();
        let cut = dir.path().join("cut");
        let mut last = 0;
        for end in 0..=bytes.len() {
            std::fs::write(&cut, &bytes[..end]).unwrap();
            let (list, _) = Part::whole(&cut).unwrap().list(0).unwrap();
            assert!(list.len() == last || list.len() == last + 1);
            last = list.len();
        }
        assert_eq!(last, records.len());
        let (_, end) = writer.part().unwrap().list(0).unwrap();
        writer.add([(name(9), &[1, 2, 3][..])]).unwrap();
        let part = Part::whole(&writer.path).unwrap();
        let (new, _) = part.list(end).unwrap();
        assert_eq!(new.len(), 1);
        assert_eq!(part.record(new[0].1).unwrap(), [1, 2, 3]);
        // Finished since: the list at its end is not taken for more of them.
        let (_, end) = part.list(end).unwrap();
        writer.finish().unwrap();
        let (all, _) = Part::whole(&part.path).unwrap().list(end).unwrap();
        assert_eq!(all.len(), records.len() + 1);
        assert_eq!(all[5], new[0]);
    }

    #[test]
    fn something_else_is_not_a_file_of_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        std::fs::write(&path, vec![0; 200]).unwrap();
        assert!(Part::whole(&path).unwrap().list(0).is_err());
        // What was cut off right after the start has none, and is no error.
        std::fs::write(&path, &START[..4]).unwrap();
        assert_eq!(Part::whole(&path).unwrap().list(0).unwrap().0, []);
    }
}
