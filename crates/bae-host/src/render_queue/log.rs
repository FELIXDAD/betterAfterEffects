//! What the queue writes down of a render (Log).

use std::io::{BufWriter, Write as _};

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogMode {
    #[default]
    Errors,
    Settings,
    Frames,
}

impl LogMode {
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Errors, "Errors Only"),
        (Self::Settings, "Plus Settings"),
        (Self::Frames, "Plus Per Frame Info"),
    ];
}

pub struct RenderLog {
    pub file: Option<(PathBuf, BufWriter<std::fs::File>)>,
    /// Why there is none, although one was asked for.
    pub failed: Option<String>,
    pub previous: Instant,
}

impl RenderLog {
    pub fn create(job: &Job) -> std::io::Result<(PathBuf, BufWriter<std::fs::File>)> {
        let output = Path::new(&job.outputs[0].output);
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| std::io::Error::other("missing output directory"))?;
        let dir = parent.join("Logs");
        std::fs::create_dir_all(&dir)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        for suffix in 0.. {
            let path = dir.join(format!(
                "{}-{stamp}-{suffix}.txt",
                sanitize(job.comp.as_str())
            ));
            match std::fs::File::create_new(&path) {
                Ok(file) => return Ok((path, BufWriter::new(file))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }

    pub fn new(job: &Job) -> Self {
        let mut log = Self {
            file: None,
            failed: None,
            previous: Instant::now(),
        };
        if job.log != LogMode::Errors {
            match Self::create(job) {
                Ok((path, mut out)) => {
                    let _ = writeln!(
                        out,
                        "{} · {}–{} · {:.3} fps",
                        job.comp,
                        job.start,
                        job.end,
                        job.frame_rate.unwrap_or(job.rate).as_f64()
                    );
                    for m in &job.outputs {
                        let _ = writeln!(
                            out,
                            "{} · {} · {}",
                            m.output,
                            format_label(m.format),
                            channels_label(m.channels)
                        );
                    }
                    log.file = Some((path, out));
                }
                Err(e) => {
                    tracing::warn!("Could not create render log: {e}");
                    log.failed = Some(e.to_string());
                }
            }
        }
        log
    }

    pub fn progress(&mut self, job: &Job, done: usize, total: usize) {
        if job.log == LogMode::Frames
            && done > 0
            && let Some((_, out)) = &mut self.file
        {
            let count = (total / job.outputs.len()).max(1);
            let first = Frames::of(job.rate, job.frame_rate, (job.start.max(0), job.end)).first;
            let frame = first + ((done - 1) % count) as i64;
            let _ = writeln!(
                out,
                "{} · {} · {:.3}s",
                (done - 1) / count + 1,
                frame,
                self.previous.elapsed().as_secs_f64()
            );
            self.previous = Instant::now();
        }
    }

    /// Ends the log with the item's status, then `cause`, the error as
    /// reported, when the status words it differently (#302).
    pub fn finish(
        mut self,
        job: &Job,
        status: &ItemStatus,
        cause: Option<&str>,
    ) -> Option<PathBuf> {
        let warned = matches!(status, ItemStatus::Done { warnings, .. } if !warnings.is_empty());
        if self.file.is_none() && (matches!(status, ItemStatus::Failed(_)) || warned) {
            self.file = Self::create(job).ok();
        }
        let (path, mut out) = self.file?;
        writeln!(out, "{status:?}").ok()?;
        if let Some(cause) =
            cause.filter(|c| !matches!(status, ItemStatus::Failed(m) if m.as_str() == *c))
        {
            writeln!(out, "{cause}").ok()?;
        }
        out.flush().ok()?;
        Some(path)
    }
}
