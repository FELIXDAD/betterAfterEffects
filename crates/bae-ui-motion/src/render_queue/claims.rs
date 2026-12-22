//! Render Settings ▸ Skip existing files: several machines render one
//! sequence into one folder. A frame belongs to who creates its file first; as
//! AE's, the file is empty until the frame is written, and one that is there
//! is left alone whatever is in it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bae_model::Time;
use bae_render::RenderError;

/// A numbered frame and its comp time.
pub(super) type Frame = (Option<i64>, Time);

/// The files of a few frames, empty until they are written.
#[derive(Debug, Default)]
pub(super) struct Claims(Vec<PathBuf>);

impl Claims {
    /// Creates the files, named after `pattern`, of the first `frames` nobody
    /// has: at most `most`, and without a gap, as the encoder numbers a
    /// sequence. Returns how many frames others have before them, and how
    /// many are taken.
    pub fn take(
        pattern: &Path,
        frames: &[Frame],
        most: usize,
    ) -> Result<(Self, usize, usize), RenderError> {
        let failed = |path: &Path, source| RenderError::Write {
            path: path.to_owned(),
            source,
        };
        if let Some(dir) = pattern.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| failed(dir, e))?;
        }
        let mut claims = Self::default();
        let mut others = 0;
        for &(number, _) in frames {
            if claims.0.len() == most {
                break;
            }
            let file = bae_render::frame_file(pattern, number.unwrap_or_default());
            match std::fs::File::create_new(&file) {
                Ok(_) => claims.0.push(file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !claims.0.is_empty() {
                        break;
                    }
                    others += 1;
                }
                Err(e) => return Err(failed(&file, e)),
            }
        }
        let taken = claims.0.len();
        Ok((claims, others, taken))
    }
}

/// Frames that were not written (Stop, an error) are given back.
impl Drop for Claims {
    fn drop(&mut self) {
        for file in &self.0 {
            if std::fs::metadata(file).is_ok_and(|m| m.len() == 0) {
                let _ = std::fs::remove_file(file);
            }
        }
    }
}

/// How many frames to take next. Few enough that others find work too while
/// they render, enough that the renderer's stages overlap.
#[derive(Debug)]
pub(super) struct Share(usize);

impl Share {
    const MOST: usize = 64;

    pub fn new() -> Self {
        Self(1)
    }

    pub fn frames(&self) -> usize {
        self.0
    }

    /// The last ones took `elapsed`: about two to eight seconds are right.
    pub fn took(&mut self, elapsed: Duration) {
        if elapsed < Duration::from_secs(2) {
            self.0 = (self.0 * 2).min(Self::MOST);
        } else if elapsed > Duration::from_secs(8) {
            self.0 = (self.0 / 2).max(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_belongs_to_who_creates_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let pattern = dir.path().join("new/f_[####].png");
        let frames: Vec<Frame> = (3..7).map(|n| (Some(n), Time(n))).collect();
        let (first, others, taken) = Claims::take(&pattern, &frames, 2).unwrap();
        assert_eq!((others, taken), (0, 2), "3 and 4");
        let (second, others, taken) = Claims::take(&pattern, &frames, 9).unwrap();
        assert_eq!((others, taken), (2, 2), "5 and 6");
        // One of mine is written; the other one is given back.
        let file = |n: i64| dir.path().join(format!("new/f_{n:04}.png"));
        std::fs::write(file(3), b"picture").unwrap();
        drop(first);
        drop(second);
        assert_eq!(
            [3, 4, 5, 6].map(|n| file(n).exists()),
            [true, false, false, false]
        );
        // Never past a gap: the frames of one export are numbered in a row.
        std::fs::write(file(5), b"theirs").unwrap();
        let (_claims, others, taken) = Claims::take(&pattern, &frames, 9).unwrap();
        assert_eq!((others, taken), (1, 1), "only 4");
    }

    #[test]
    fn the_share_follows_how_long_frames_take() {
        let mut share = Share::new();
        assert_eq!(share.frames(), 1);
        for _ in 0..9 {
            share.took(Duration::from_millis(10));
        }
        assert_eq!(share.frames(), 64);
        share.took(Duration::from_secs(5));
        assert_eq!(share.frames(), 64);
        for _ in 0..9 {
            share.took(Duration::from_secs(60));
        }
        assert_eq!(share.frames(), 1);
    }
}
