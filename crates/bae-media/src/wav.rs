//! Uncompressed PCM WAV output: 8-bit (unsigned), 16 or 24-bit integer or
//! 32-bit float, mono or stereo. The final path is published only after the
//! sizes and data have been flushed successfully.
use crate::pcm::{self, Pcm};
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

pub struct WavWriter {
    out: BufWriter<NamedTempFile>,
    path: PathBuf,
    channels: u16,
    pcm: Pcm,
    /// Header bytes before the samples.
    header: u32,
    bytes: u32,
    scratch: Vec<u8>,
}

impl WavWriter {
    /// Stereo 24-bit.
    pub fn create(path: &Path, rate: u32) -> io::Result<Self> {
        Self::create_with(path, rate, 2, Pcm::Int24)
    }

    pub fn create_with(path: &Path, rate: u32, channels: u16, pcm: Pcm) -> io::Result<Self> {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut temp = tempfile::Builder::new();
        // Temporary files are the user's alone; this one becomes the export,
        // which others may read (a shared folder).
        #[cfg(unix)]
        temp.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        let mut out = BufWriter::new(temp.tempfile_in(dir)?);
        let align = channels
            .checked_mul(pcm.bytes())
            .filter(|a| *a > 0)
            .ok_or_else(|| io::Error::other("Invalid WAV channel count"))?;
        let byte_rate = rate
            .checked_mul(u32::from(align))
            .filter(|r| *r > 0)
            .ok_or_else(|| io::Error::other("Invalid WAV sample rate"))?;
        out.write_all(b"RIFF\0\0\0\0WAVEfmt ")?;
        // Float data: WAVE_FORMAT_IEEE_FLOAT with an empty extension and the
        // `fact` chunk it requires.
        let float = pcm.is_float();
        out.write_all(&(if float { 18_u32 } else { 16 }).to_le_bytes())?;
        out.write_all(&(if float { 3_u16 } else { 1 }).to_le_bytes())?;
        out.write_all(&channels.to_le_bytes())?;
        out.write_all(&rate.to_le_bytes())?;
        out.write_all(&byte_rate.to_le_bytes())?;
        out.write_all(&align.to_le_bytes())?;
        out.write_all(&pcm.bits().to_le_bytes())?;
        if float {
            out.write_all(&0_u16.to_le_bytes())?;
            out.write_all(b"fact\x04\0\0\0\0\0\0\0")?;
        }
        out.write_all(b"data\0\0\0\0")?;
        Ok(Self {
            out,
            path: path.to_owned(),
            channels,
            pcm,
            header: if float { 58 } else { 44 },
            bytes: 0,
            scratch: Vec::new(),
        })
    }

    /// Stereo sample frames (a stereo writer).
    pub fn write(&mut self, frames: &[[f32; 2]]) -> io::Result<()> {
        if self.channels != 2 {
            return Err(io::Error::other("the WAV file is not stereo"));
        }
        self.write_interleaved(frames.as_flattened())
    }

    /// Samples interleaved by the writer's channel count.
    pub fn write_interleaved(&mut self, samples: &[f32]) -> io::Result<()> {
        let size = samples.len() as u64 * u64::from(self.pcm.bytes());
        let bytes = u64::from(self.bytes).saturating_add(size);
        if bytes > u64::from(u32::MAX - self.header) {
            return Err(io::Error::other("PCM data exceeds the RIFF size limit"));
        }
        self.scratch.clear();
        if self.pcm == Pcm::Int8 {
            // WAV's 8-bit samples are unsigned.
            self.scratch
                .extend(samples.iter().map(|&s| (pcm::int(s, 8) + 128) as u8));
        } else {
            self.pcm.write(samples, &mut self.scratch);
        }
        self.out.write_all(&self.scratch)?;
        self.bytes = bytes as u32;
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<u64> {
        self.out.seek(SeekFrom::Start(4))?;
        self.out
            .write_all(&(self.bytes + self.header - 8).to_le_bytes())?;
        if self.pcm.is_float() {
            let frames = self.bytes / u32::from(self.channels * self.pcm.bytes());
            self.out.seek(SeekFrom::Start(46))?;
            self.out.write_all(&frames.to_le_bytes())?;
        }
        self.out.seek(SeekFrom::Start(u64::from(self.header) - 4))?;
        self.out.write_all(&self.bytes.to_le_bytes())?;
        self.out.flush()?;
        let temp = self.out.into_inner().map_err(|e| e.into_error())?;
        temp.persist(&self.path)?;
        Ok(u64::from(self.bytes) + u64::from(self.header))
    }
}
