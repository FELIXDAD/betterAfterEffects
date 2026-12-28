//! Audio uses its own demux cursor so video seeks cannot move it.
use super::{Reader, ffi::Ptr};
use crate::{AudioInfo, MediaError};
use std::{path::Path, ptr::null_mut};

pub(crate) struct Sound {
    reader: Reader,
    pub(crate) info: AudioInfo,
    swr: Ptr,
    format: i32,
    /// The sound's first sample is this one of the source, which begins with the first
    /// picture: silence before it, or (negative) what is not heard.
    late: i64,
    /// Decoded samples still to leave out.
    skip: u64,
    start: u64,
    window: Vec<f32>,
    eof: bool,
}
// SAFETY: the resampler is private to the decoder and only used with &mut self.
unsafe impl Send for Sound {}
impl Drop for Sound {
    fn drop(&mut self) {
        // SAFETY: swr is either null or the instance allocated by swr_alloc_set_opts2.
        unsafe { (self.reader.api.swr_free)(&mut self.swr) }
    }
}
impl Sound {
    pub(crate) fn open(path: &Path) -> Result<Self, MediaError> {
        let reader = Reader::open(path, 1, false, Default::default())?;
        let mut info = reader
            .audio_info(reader.stream())
            .ok_or_else(|| MediaError::decode(path, "invalid audio stream"))?;
        let late = (reader.after_picture() * f64::from(info.sample_rate)).round() as i64;
        info.frame_count = (info.frame_count).map(|n| n.saturating_add_signed(late));
        Ok(Self {
            late,
            skip: late.min(0).unsigned_abs(),
            reader,
            info,
            swr: null_mut(),
            format: -1,
            start: 0,
            window: Vec::new(),
            eof: false,
        })
    }
    fn decode(&mut self) -> Result<(), MediaError> {
        let channels = self.info.channels as usize;
        let end = self.start + (self.window.len() / channels) as u64;
        let silence = (self.late.max(0) as u64).saturating_sub(end);
        if silence > 0 {
            let samples = silence.min(8192) as usize * channels;
            self.window.resize(self.window.len() + samples, 0.);
            return Ok(());
        }
        let r = &mut self.reader;
        if !r.next()? {
            self.eof = true;
            return Ok(());
        }
        // SAFETY: the decoder owns the frame and its extended channel pointers.
        // Input and output have the same layout/rate. The only conversion is
        // to interleaved float (AV_SAMPLE_FMT_FLT), with room for all samples.
        unsafe {
            let f = &*r.frame;
            if f.samples <= 0
                || f.samples > 16_777_216
                || f.layout.channels != i32::from(self.info.channels)
                || f.sample_rate != self.info.sample_rate as i32
                || f.extended.is_null()
            {
                return Err(MediaError::decode(&r.path, "invalid audio frame"));
            }
            if self.swr.is_null() || self.format != f.format {
                (r.api.swr_free)(&mut self.swr);
                r.check((r.api.swr_alloc_set_opts2)(
                    &mut self.swr,
                    &f.layout,
                    3,
                    f.sample_rate,
                    &f.layout,
                    f.format,
                    f.sample_rate,
                    0,
                    null_mut(),
                ))?;
                r.check((r.api.swr_init)(self.swr))?;
                self.format = f.format;
            }
            let offset = self.window.len();
            let count = f.samples as usize * channels;
            self.window
                .try_reserve(count)
                .map_err(|e| MediaError::decode(&r.path, e))?;
            self.window.resize(offset + count, 0.);
            let mut data = self.window[offset..].as_mut_ptr().cast();
            let n = (r.api.swr_convert)(self.swr, &mut data, f.samples, f.extended, f.samples);
            r.check(n)?;
            self.window.truncate(offset + n as usize * channels);
            let left_out = self.skip.min(n as u64);
            (self.window).drain(offset..offset + left_out as usize * channels);
            self.skip -= left_out;
        }
        Ok(())
    }
    /// The sample the packet just decoded begins with, which the file has at `seconds`. Matroska
    /// has whole milliseconds, up to 48 samples beside it: packets of one length are where they
    /// add up.
    fn packet_begins(&self, seconds: f64) -> i64 {
        let rate = f64::from(self.info.sample_rate);
        let at = (seconds * rate).round() as i64;
        // SAFETY: the decoder owns its frame, which stays between calls.
        let samples = i64::from(unsafe { (*self.reader.frame).samples }).max(1);
        let whole = (at + samples / 2).div_euclid(samples) * samples;
        let unsure = (self.reader.stream().time_base.seconds() * rate).ceil() as i64;
        match (whole - at).abs() <= unsure {
            true => whole,
            false => at,
        }
    }

    pub(crate) fn read_window(&mut self, start: u64, count: u64) -> Result<&[f32], MediaError> {
        let channels = self.info.channels as usize;
        let end = start.saturating_add(count);
        let rate = u64::from(self.info.sample_rate);
        let limit = self
            .start
            .saturating_add((self.window.len() / channels) as u64);
        if start < self.start || start > limit.saturating_add(rate * 2) {
            // Include decoder preroll before the requested sample.
            let own = start.saturating_add_signed(self.late.saturating_neg());
            self.reader
                .seek(own.saturating_sub(rate / 2) as f64 / rate as f64)?;
            self.window.clear();
            self.eof = false;
            self.skip = 0;
            if (start as i64) < self.late {
                // In the silence: the sound follows from its beginning.
                self.start = start;
            } else {
                self.start = self.late.max(0) as u64;
                self.decode()?;
                let at = self.packet_begins(self.reader.seconds().unwrap_or(0.0)) + self.late;
                self.start = at.max(0) as u64;
                let early = at.min(0).unsigned_abs();
                let held = (self.window.len() / channels) as u64;
                self.window.drain(..early.min(held) as usize * channels);
                self.skip = early.saturating_sub(held);
            }
        }
        while !self.eof
            && self
                .start
                .saturating_add((self.window.len() / channels) as u64)
                < end
        {
            self.decode()?;
        }
        let skip = start
            .saturating_sub(self.start)
            .min((self.window.len() / channels) as u64);
        self.window.drain(..skip as usize * channels);
        self.start += skip;
        Ok(&self.window[..end
            .saturating_sub(self.start)
            .min((self.window.len() / channels) as u64) as usize
            * channels])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Other files go to the system first: here the optional decoder has them itself.
    #[test]
    #[ignore = "needs the optional decoder in a private BAE_HOME"]
    fn sound_begins_where_the_movie_has_it() {
        assert!(crate::component::installed());
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for (file, tone) in [
            ("late-sound.mkv", 1.0),
            ("late-picture.mkv", 0.48),
            ("late-sound.ts", 1.0),
            ("late-picture.ts", 0.48),
        ] {
            let mut sound = Sound::open(&fixtures.join(file)).unwrap();
            let whole = sound.read_window(0, 144_000).unwrap().to_vec();
            let heard = whole.iter().position(|v| v.abs() > 0.1).expect(file) as f64 / 48_000.0;
            assert!((heard - tone).abs() < 0.03, "{file}: heard at {heard} s");
            for start in [60_000, 100, 22_000, 47_000, 0, 30_000] {
                let part = sound.read_window(start, 4000).unwrap();
                let same = &whole[start as usize..start as usize + 4000];
                let apart = |(a, b): (&f32, &f32)| (a - b).abs() > 2e-3;
                assert_eq!(part.len(), 4000, "{file} at {start}");
                assert!(!part.iter().zip(same).any(apart), "{file} at {start}");
            }
        }
    }
}
