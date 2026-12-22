//! The file of a movie being written. A movie is of no use until its encoder
//! closed it, so:
//!
//! - one that could not be closed (a full disk) is removed;
//! - a file that is there already is replaced by the finished movie only: it
//!   is written next to it first.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::export::{EncodeOutput, EncodeSettings, Encoder};
use crate::{AlphaMode, AudioBuffer, CpuFrame, MediaError, PixelFormat};

/// The encoder `create` makes for the movie `settings`.
pub(crate) fn encoder(
    settings: &EncodeSettings,
    create: impl FnOnce(&EncodeSettings) -> Result<Box<dyn Encoder>, MediaError>,
) -> Result<Box<dyn Encoder>, MediaError> {
    let path = &settings.path;
    let mut written = settings.clone();
    if path.is_file() {
        // Known now, not after hours of rendering: a movie open in a player
        // (Windows) or a read-only file cannot be replaced.
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|e| MediaError::write(path, e))?;
        written.path = name_beside(path);
    }
    match create(&written) {
        Ok(inner) => Ok(Box::new(MovieFile {
            settings: settings.clone(),
            written: written.path,
            inner,
        })),
        Err(error) => {
            // Nothing was there, or it is untouched.
            let _ = std::fs::remove_file(&written.path);
            Err(renamed(error, &written.path, path))
        }
    }
}

/// A name in the folder of `path` that is free: `shot (rendering).mov`,
/// `shot (rendering 2).mov` …
fn name_beside(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|n| match n {
            1 => format!("{stem} (rendering).{extension}"),
            n => format!("{stem} (rendering {n}).{extension}"),
        })
        .map(|name| path.with_file_name(name))
        .find(|p| !p.exists())
        .expect("a free name")
}

/// `error` about the file at `from`, told about `to`.
pub(crate) fn renamed(error: MediaError, from: &Path, to: &Path) -> MediaError {
    match error {
        MediaError::Write { path, source } if path == from => MediaError::write(to, source),
        MediaError::Io { path, source } if path == from => MediaError::io(to, source),
        error => error,
    }
}

struct MovieFile {
    settings: EncodeSettings,
    /// Where `inner` writes: the movie's own path, or next to it.
    written: PathBuf,
    inner: Box<dyn Encoder>,
}

impl MovieFile {
    fn told<T>(&self, result: Result<T, MediaError>) -> Result<T, MediaError> {
        result.map_err(|e| renamed(e, &self.written, &self.settings.path))
    }
}

impl Encoder for MovieFile {
    fn settings(&self) -> &EncodeSettings {
        &self.settings
    }

    fn push_frame(&mut self, frame: &CpuFrame) -> Result<(), MediaError> {
        let result = self.inner.push_frame(frame);
        self.told(result)
    }

    fn push_frame_owned(&mut self, frame: CpuFrame) -> Result<(), MediaError> {
        let result = self.inner.push_frame_owned(frame);
        self.told(result)
    }

    fn push_mapped_rows(
        &mut self,
        format: PixelFormat,
        alpha: AlphaMode,
        size: [u32; 2],
        stride: usize,
        bytes: &[u8],
    ) -> Result<bool, MediaError> {
        let result = self
            .inner
            .push_mapped_rows(format, alpha, size, stride, bytes);
        self.told(result)
    }

    fn push_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
        let result = self.inner.push_audio(audio);
        self.told(result)
    }

    fn end_audio(&mut self) -> Result<(), MediaError> {
        let result = self.inner.end_audio();
        self.told(result)
    }

    fn frames_written(&self) -> u64 {
        self.inner.frames_written()
    }

    fn bytes_written(&self) -> u64 {
        self.inner.bytes_written()
    }

    fn input_format(&self) -> Option<(PixelFormat, AlphaMode)> {
        self.inner.input_format()
    }

    fn finish(self: Box<Self>) -> Result<EncodeOutput, MediaError> {
        let Self {
            settings,
            written,
            inner,
        } = *self;
        let path = settings.path;
        let mut output = match inner.finish() {
            Ok(output) => output,
            Err(error) => {
                let _ = std::fs::remove_file(&written);
                return Err(renamed(error, &written, &path));
            }
        };
        if written != path {
            if let Err(error) = std::fs::rename(&written, &path) {
                // The rendered movie stays where it is.
                return Err(MediaError::write(
                    &path,
                    std::io::Error::new(
                        match error.kind() {
                            // Windows: the old movie was opened meanwhile.
                            ErrorKind::PermissionDenied if cfg!(windows) => ErrorKind::ResourceBusy,
                            kind => kind,
                        },
                        format!("{error}; the movie is in {}", written.display()),
                    ),
                ));
            }
            for file in &mut output.files {
                if *file == written {
                    file.clone_from(&path);
                }
            }
        }
        Ok(output)
    }

    fn abort(self: Box<Self>) {
        self.inner.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VideoCodec;
    use bae_model::FrameRate;

    /// Writes one byte a frame; closing fails when `full`.
    struct Fake {
        settings: EncodeSettings,
        frames: u64,
        full: bool,
    }

    impl Encoder for Fake {
        fn settings(&self) -> &EncodeSettings {
            &self.settings
        }

        fn push_frame(&mut self, _: &CpuFrame) -> Result<(), MediaError> {
            self.frames += 1;
            std::fs::write(&self.settings.path, vec![7; self.frames as usize]).unwrap();
            Ok(())
        }

        fn frames_written(&self) -> u64 {
            self.frames
        }

        fn finish(self: Box<Self>) -> Result<EncodeOutput, MediaError> {
            if self.full {
                return Err(MediaError::write(
                    &self.settings.path,
                    ErrorKind::StorageFull.into(),
                ));
            }
            Ok(EncodeOutput {
                files: vec![self.settings.path.clone()],
                frames: self.frames,
                stats: Default::default(),
            })
        }

        fn abort(self: Box<Self>) {
            let _ = std::fs::remove_file(&self.settings.path);
        }
    }

    fn start(path: &Path, full: bool) -> Box<dyn Encoder> {
        let settings = EncodeSettings::new(path, VideoCodec::Animation, 1, 1, FrameRate::FPS_30);
        let mut encoder = encoder(&settings, |s| {
            Ok(Box::new(Fake {
                settings: s.clone(),
                frames: 0,
                full,
            }))
        })
        .unwrap();
        assert_eq!(encoder.settings().path, path);
        let frame = CpuFrame {
            width: 1,
            height: 1,
            format: PixelFormat::Rgba8,
            data: vec![0; 4],
            alpha: AlphaMode::Straight,
            color: Default::default(),
            pixel_aspect: crate::PixelAspect::SQUARE,
        };
        for frames in 1..=3 {
            encoder.push_frame(&frame).unwrap();
            assert_eq!(encoder.bytes_written(), frames);
        }
        encoder
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_movie_that_cannot_be_closed_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.mov");
        let error = start(&path, true).finish().unwrap_err();
        assert!(matches!(error, MediaError::Write { path: p, .. } if p == path));
        assert!(names(dir.path()).is_empty());
    }

    #[test]
    fn an_older_movie_stays_until_the_new_one_is_complete() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.mov");
        std::fs::write(&path, b"the old one").unwrap();
        let old = || std::fs::read(&path).unwrap() == b"the old one";
        // A failed and an aborted render leave it alone.
        let error = start(&path, true).finish().unwrap_err();
        assert!(matches!(error, MediaError::Write { path: p, .. } if p == path));
        assert!(old());
        let encoder = start(&path, false);
        assert_eq!(names(dir.path()), ["shot (rendering).mov", "shot.mov"]);
        encoder.abort();
        assert!(old());
        assert_eq!(names(dir.path()), ["shot.mov"]);
        let output = start(&path, false).finish().unwrap();
        assert_eq!(output.files, std::slice::from_ref(&path));
        assert_eq!(std::fs::read(&path).unwrap(), [7; 3]);
        assert_eq!(names(dir.path()), ["shot.mov"]);
    }

    #[test]
    fn a_read_only_file_is_refused_before_rendering() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.mov");
        std::fs::write(&path, b"x").unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions.clone()).unwrap();
        let settings = EncodeSettings::new(&path, VideoCodec::Animation, 1, 1, FrameRate::FPS_30);
        let result = encoder(&settings, |_| unreachable!("not started"));
        assert!(matches!(
            result.err(),
            Some(MediaError::Write { source, .. }) if source.kind() == ErrorKind::PermissionDenied
        ));
        #[cfg(windows)]
        {
            // Read-only files cannot be deleted with the folder on Windows.
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            std::fs::set_permissions(&path, permissions).unwrap();
        }
    }
}
