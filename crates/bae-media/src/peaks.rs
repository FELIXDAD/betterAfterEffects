//! How loud files are all along, for drawing: read through once on a thread, small, kept on
//! disk beside the conformed sound, and not without end in memory.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use bae_model::Time;
use parking_lot::Mutex;

use crate::audio::time_to_sample;
use crate::conform::ConformedAudio;
use crate::{MediaError, Waveform, source_id_for};

/// Samples in the finest peak: 5 ms and less.
const FINEST: u32 = 256;
/// Coarser than this many peaks is not needed.
const COARSEST: usize = 64;

/// The lowest and the highest of each channel, bucket by bucket, in 127ths; what is louder
/// than full is full. From fine to coarse, each level half as many as the one before.
#[derive(Clone, Debug, PartialEq)]
pub struct Peaks {
    sample_rate: u32,
    channels: u16,
    levels: Vec<Vec<[i8; 2]>>,
}

/// One level of [`Peaks`].
#[derive(Clone, Copy, Debug)]
pub struct Level<'a> {
    frames_per_bucket: i64,
    sample_rate: u32,
    channels: usize,
    peaks: &'a [[i8; 2]],
}

impl Peaks {
    pub fn of(wave: &Waveform) -> Self {
        let small = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
        let finest = wave.peaks.iter().map(|p| p.map(small)).collect();
        Self::with_levels(wave.sample_rate, wave.channels.max(1), finest)
    }

    fn with_levels(sample_rate: u32, channels: u16, finest: Vec<[i8; 2]>) -> Self {
        let wide = usize::from(channels);
        let mut levels = vec![finest];
        while let Some(last) = levels.last().filter(|l| l.len() > COARSEST * wide) {
            let pairs = last.chunks(2 * wide);
            let half = pairs.flat_map(|pair| {
                (0..wide).map(move |c| {
                    let (a, b) = (pair[c], pair.get(wide + c).copied().unwrap_or(pair[c]));
                    [a[0].min(b[0]), a[1].max(b[1])]
                })
            });
            let half = half.collect();
            levels.push(half);
        }
        Peaks {
            sample_rate,
            channels,
            levels,
        }
    }

    pub fn channels(&self) -> usize {
        usize::from(self.channels)
    }

    /// How long the file is.
    pub fn duration(&self) -> Time {
        let buckets = self.levels[0].len() / self.channels();
        crate::audio::sample_to_time(buckets as i64 * i64::from(FINEST), self.sample_rate)
    }

    /// The coarsest level of which `long` holds at least one peak.
    pub fn level(&self, long: Time) -> Level<'_> {
        let samples = long.as_seconds() * f64::from(self.sample_rate);
        let fits = |i: &usize| f64::from(FINEST) * 2_f64.powi(*i as i32) <= samples;
        let i = (0..self.levels.len()).rev().find(fits).unwrap_or(0);
        Level {
            frames_per_bucket: i64::from(FINEST) << i,
            sample_rate: self.sample_rate,
            channels: self.channels(),
            peaks: &self.levels[i],
        }
    }

    fn bytes(&self) -> usize {
        self.levels.iter().map(|l| l.len() * 2).sum()
    }

    /// The finest level: the others are quickly made of it.
    fn write(&self, source: &Path, out: &mut impl Write) -> io::Result<()> {
        let name = source.to_string_lossy();
        out.write_all(MAGIC)?;
        for n in [
            name.len() as u32,
            self.sample_rate,
            u32::from(self.channels),
        ] {
            out.write_all(&n.to_le_bytes())?;
        }
        out.write_all(name.as_bytes())?;
        out.write_all(bytemuck::cast_slice(&self.levels[0]))
    }

    /// The file they are of, its rate and its channels: what is before the peaks.
    fn read_head(from: &mut impl Read) -> io::Result<(PathBuf, u32, u16)> {
        let mut head = [0; MAGIC.len()];
        from.read_exact(&mut head)?;
        let mut number = || -> io::Result<u32> {
            let mut n = [0; 4];
            from.read_exact(&mut n)?;
            Ok(u32::from_le_bytes(n))
        };
        let (long, rate, channels) = (number()?, number()?, number()?);
        if head != *MAGIC || long > 65_536 || rate == 0 || !(1..=256).contains(&channels) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut name = vec![0; long as usize];
        from.read_exact(&mut name)?;
        let name = String::from_utf8(name).map_err(|_| io::ErrorKind::InvalidData)?;
        Ok((name.into(), rate, channels as u16))
    }

    /// With the file they are of.
    fn read(from: &mut impl Read) -> io::Result<(PathBuf, Self)> {
        let (name, rate, channels) = Self::read_head(from)?;
        let mut all = Vec::new();
        from.read_to_end(&mut all)?;
        if all.len() % (2 * usize::from(channels)) != 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let finest = bytemuck::pod_collect_to_vec(&all);
        Ok((name, Self::with_levels(rate, channels, finest)))
    }
}

const MAGIC: &[u8; 8] = b"BAEpeak1";

impl Level<'_> {
    /// The lowest and the highest of `channel` between two times of the file, from -1 to 1.
    pub fn between(&self, from: Time, to: Time, channel: usize) -> [f32; 2] {
        let bucket = |t: Time| time_to_sample(t, self.sample_rate).max(0) / self.frames_per_bucket;
        let last = self.peaks.len() / self.channels;
        let (a, b) = (bucket(from) as usize, bucket(to) as usize + 1);
        let (a, b) = (a.min(last), b.min(last));
        let mut out = [0_i8; 2];
        for i in a..b {
            let [low, high] = self.peaks[i * self.channels + channel];
            out = [out[0].min(low), out[1].max(high)];
        }
        out.map(|v| f32::from(v) / 127.0)
    }

    /// How far from silence the loudest channel gets between two times of the file.
    pub fn loudest(&self, from: Time, to: Time) -> f32 {
        let all = (0..self.channels).map(|c| self.between(from, to, c));
        all.fold(0.0, |loud, [low, high]| loud.max(high).max(-low))
    }
}

/// Removes those in `folder` whose file is gone or is another by now.
pub(crate) fn clean(folder: &Path) -> io::Result<()> {
    let all = match std::fs::read_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        all => all?,
    };
    for file in all.flatten().map(|f| f.path()) {
        if file.extension().is_none_or(|x| x != EXTENSION) {
            continue;
        }
        let source = std::fs::File::open(&file);
        let source = source.and_then(|f| Peaks::read_head(&mut io::BufReader::new(f)));
        let of = file
            .file_stem()
            .and_then(|s| u64::from_str_radix(s.to_str()?, 16).ok());
        let old = |p: &Path| match std::fs::metadata(p) {
            Ok(_) => of.is_some_and(|id| id != source_id_for(p)),
            // (A drive that is not there now does not say that.)
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        };
        if source.is_ok_and(|(source, ..)| old(&source)) {
            std::fs::remove_file(file)?;
        }
    }
    Ok(())
}

pub(crate) const EXTENSION: &str = "peaks";

impl ConformedAudio {
    /// The peaks of a file: from the cache, or read through and put there. On a worker.
    pub fn peaks(cache: Option<&Self>, path: &Path) -> Result<Peaks, MediaError> {
        let kept = cache.map(|c| c.peaks_file(path));
        if let Some(kept) = &kept
            && let Ok(mut file) = std::fs::File::open(kept)
            && let Ok((source, peaks)) = Peaks::read(&mut io::BufReader::new(&mut file))
            && source == path
        {
            return Ok(peaks);
        }
        let mut file = Self::open_source(cache, path)?;
        let peaks = Peaks::of(&Waveform::from_source(&mut file, FINEST)?);
        if let Some(kept) = kept
            && let Err(error) = store(&peaks, path, &kept)
        {
            tracing::debug!("peaks of {} are not kept: {error}", path.display());
        }
        Ok(peaks)
    }
}

fn store(peaks: &Peaks, path: &Path, kept: &Path) -> io::Result<()> {
    let folder = kept.parent().ok_or(io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    peaks.write(path, &mut io::BufWriter::new(file.as_file_mut()))?;
    file.persist(kept)?;
    Ok(())
}

/// How much memory peaks may take: about 50 hours of stereo.
const ROOM: usize = 256 << 20;
/// How often a file that is drawn is looked at again, and one that could not be read.
const AGAIN: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(5);

/// Finds a file, on the reading thread.
pub type Find = Box<dyn FnOnce() -> Option<PathBuf> + Send>;

struct Ask {
    key: String,
    find: Find,
    /// Which version of the file is there.
    known: Option<u64>,
}

#[derive(Default)]
struct Kept {
    peaks: Option<(u64, Arc<Peaks>)>,
    /// `None`: it is being looked at.
    again: Option<Instant>,
    drawn: Option<Instant>,
}

/// Peaks that are drawn, by a name for each file.
pub struct PeakStore {
    kept: Arc<Mutex<HashMap<String, Kept>>>,
    asks: Option<Sender<Ask>>,
    room: usize,
}

impl std::fmt::Debug for PeakStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PeakStore")
            .field("files", &self.kept.lock().len())
            .finish_non_exhaustive()
    }
}

impl PeakStore {
    /// `wake` is called on the reading thread when there is something new to draw.
    pub fn new(cache: Option<Arc<ConformedAudio>>, wake: impl Fn() + Send + 'static) -> Self {
        let kept: Arc<Mutex<HashMap<String, Kept>>> = Arc::default();
        let (asks, waiting) = channel::<Ask>();
        let there = Arc::downgrade(&kept);
        let work = move || {
            bae_gpu::warm_up::lower_priority();
            for ask in waiting {
                if !look(&there, ask, cache.as_deref(), &wake) {
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("bae-audio-peaks".into());
        let started = thread.spawn(work).is_ok();
        PeakStore {
            kept,
            asks: started.then_some(asks),
            room: ROOM,
        }
    }

    /// The peaks of the file called `key`, once they are read; `find` says where it is and is
    /// asked for only when it is to be looked at. A file that changed is read again, and one
    /// that could not be read is tried again.
    pub fn get(&self, key: &str, find: impl FnOnce() -> Find) -> Option<Arc<Peaks>> {
        let now = Instant::now();
        let mut kept = self.kept.lock();
        if !kept.contains_key(key) {
            let new = Kept {
                again: Some(now),
                ..Kept::default()
            };
            kept.insert(key.to_owned(), new);
        }
        let own = kept.get_mut(key)?;
        own.drawn = Some(now);
        if own.again.is_some_and(|at| now >= at)
            && let Some(asks) = &self.asks
        {
            own.again = None;
            let known = own.peaks.as_ref().map(|(id, _)| *id);
            let (key, find) = (key.to_owned(), find());
            let _ = asks.send(Ask { key, find, known });
        }
        let peaks = own.peaks.as_ref().map(|(_, peaks)| peaks.clone());
        self.make_room(&mut kept, now);
        peaks
    }

    /// Lets go of those that were not drawn for the longest time.
    fn make_room(&self, kept: &mut HashMap<String, Kept>, now: Instant) {
        let bytes = |k: &Kept| k.peaks.as_ref().map_or(0, |(_, p)| p.bytes());
        let mut all: usize = kept.values().map(bytes).sum();
        while all > self.room {
            // (Not what is on the screen: it would be read again at once.)
            let old = kept
                .iter()
                .filter(|(_, k)| k.peaks.is_some() && k.drawn.is_none_or(|t| now - t > AGAIN));
            let Some(key) = old.min_by_key(|(_, k)| k.drawn).map(|(k, _)| k.clone()) else {
                return;
            };
            all -= kept.remove(&key).as_ref().map_or(0, bytes);
        }
    }
}

/// `false`: nobody draws them any more.
fn look(
    kept: &Weak<Mutex<HashMap<String, Kept>>>,
    ask: Ask,
    cache: Option<&ConformedAudio>,
    wake: &impl Fn(),
) -> bool {
    let found = (ask.find)().map(|path| (source_id_for(&path), path));
    let new = match &found {
        Some((id, _)) if ask.known == Some(*id) => None,
        Some((id, path)) => Some(match ConformedAudio::peaks(cache, path) {
            Ok(peaks) => Some((*id, Arc::new(peaks))),
            Err(error) => {
                tracing::debug!("no waveform of {}: {error}", path.display());
                None
            }
        }),
        None => Some(None),
    };
    let Some(kept) = kept.upgrade() else {
        return false;
    };
    let mut kept = kept.lock();
    // (It may have been let go meanwhile.)
    if let Some(own) = kept.get_mut(&ask.key) {
        let changed = new.is_some();
        if let Some(new) = new {
            own.peaks = new;
        }
        let wait = if own.peaks.is_some() { AGAIN } else { RETRY };
        own.again = Some(Instant::now() + wait);
        drop(kept);
        if changed {
            wake();
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conform::CacheFolders;

    fn s(seconds: f64) -> Time {
        Time::from_seconds(seconds)
    }

    /// A second of silence and one at `loud`, in stereo.
    fn write(path: &Path, loud: f32) {
        let mut wav = crate::wav::WavWriter::create(path, 48_000).unwrap();
        wav.write(&vec![[0.0; 2]; 48_000]).unwrap();
        wav.write(&vec![[loud, -loud / 2.0]; 48_000]).unwrap();
        wav.finish().unwrap();
    }

    #[test]
    fn coarse_and_fine_and_from_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let folders = CacheFolders::new(&dir.path().join("index"), &dir.path().join("pcm"));
        let cache = ConformedAudio::new(folders.clone());
        let file = dir.path().join("a.wav");
        write(&file, 0.5);
        let peaks = ConformedAudio::peaks(Some(&cache), &file).unwrap();
        for long in [0.001, 0.02, 0.5] {
            let level = peaks.level(s(long));
            assert!(level.loudest(s(0.1), s(0.4)) == 0.0, "{long}");
            assert!((level.loudest(s(1.3), s(1.4)) - 0.5).abs() < 0.01, "{long}");
            let [low, high] = level.between(s(1.3), s(1.4), 1);
            assert!((low + 0.25).abs() < 0.01 && high == 0.0);
            assert_eq!(level.loudest(s(3.0), s(4.0)), 0.0, "past its end");
        }
        // Kept on the disk, and what is kept is what comes back.
        let kept = cache.peaks_file(&file);
        let mut stored = std::fs::File::open(&kept).unwrap();
        assert_eq!(
            Peaks::read(&mut stored).unwrap(),
            (file.clone(), peaks.clone())
        );
        assert_eq!(ConformedAudio::peaks(Some(&cache), &file).unwrap(), peaks);
        // A broken one is not believed.
        std::fs::write(&kept, b"BAEpeak1 nonsense").unwrap();
        assert_eq!(ConformedAudio::peaks(Some(&cache), &file).unwrap(), peaks);
        clean(kept.parent().unwrap()).unwrap();
        assert!(kept.is_file());
        // Of an older version of the file, and of one that is gone.
        let old = kept.with_file_name("0123456789abcdef.peaks");
        std::fs::copy(&kept, &old).unwrap();
        clean(kept.parent().unwrap()).unwrap();
        assert!(kept.is_file() && !old.exists());
        std::fs::remove_file(&file).unwrap();
        clean(kept.parent().unwrap()).unwrap();
        assert!(!kept.exists());
    }

    /// Read again when the file is another, and when it comes back; the ones not drawn for the
    /// longest time go when there is no more room.
    #[test]
    fn files_change_and_memory_ends() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.wav");
        let mut store = PeakStore::new(None, || {});
        let find = |path: &Path| -> Find {
            let path = path.to_owned();
            Box::new(move || path.exists().then_some(path))
        };
        let soon = |store: &PeakStore| {
            for kept in store.kept.lock().values_mut() {
                kept.again = kept.again.map(|_| Instant::now());
            }
        };
        let wait = |store: &PeakStore, path: &Path, loud: Option<f32>| {
            for _ in 0..1000 {
                soon(store);
                let there = store.get(&path.to_string_lossy(), || find(path));
                let now = there.map(|p| p.level(s(0.1)).loudest(s(1.3), s(1.4)));
                match (now, loud) {
                    (None, None) => return,
                    (Some(now), Some(loud)) if (now - loud).abs() < 0.01 => return,
                    _ => std::thread::sleep(Duration::from_millis(3)),
                }
            }
            panic!("{loud:?} did not come");
        };
        wait(&store, &file, None);
        write(&file, 0.5);
        wait(&store, &file, Some(0.5));
        // (Another length: the clock of a file system can be coarse.)
        write(&file, 0.25);
        let mut more = std::fs::read(&file).unwrap();
        more.extend([0; 8]);
        std::fs::write(&file, more).unwrap();
        wait(&store, &file, Some(0.25));
        std::fs::remove_file(&file).unwrap();
        wait(&store, &file, None);

        let others: Vec<PathBuf> = (0..3)
            .map(|i| dir.path().join(format!("{i}.wav")))
            .collect();
        for other in &others {
            write(other, 0.5);
            wait(&store, other, Some(0.5));
        }
        let one = store
            .get(&others[2].to_string_lossy(), || find(&others[2]))
            .unwrap();
        store.room = one.bytes() * 2;
        for (i, kept) in others.iter().enumerate() {
            let long_ago = Instant::now() - Duration::from_secs(10 - i as u64);
            let mut all = store.kept.lock();
            all.get_mut(&*kept.to_string_lossy()).unwrap().drawn = Some(long_ago);
        }
        let _ = store.get(&others[2].to_string_lossy(), || find(&others[2]));
        let there = store.kept.lock();
        let is = |i: usize| there.contains_key(&*others[i].to_string_lossy());
        assert!(!is(0) && is(1) && is(2));
    }
}
