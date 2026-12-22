//! Audio uses its own demux cursor so video seeks cannot move it.
use super::{Reader, ffi::Ptr};
use crate::{AudioInfo, MediaError};
use std::{path::Path, ptr::null_mut};

pub(crate) struct Sound {
    reader: Reader,
    pub(crate) info: AudioInfo,
    swr: Ptr,
    format: i32,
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
        let reader = Reader::open(path, 1, super::reader::Mode::Software, Default::default())?;
        let info = reader
            .audio_info(reader.stream())
            .ok_or_else(|| MediaError::decode(path, "invalid audio stream"))?;
        Ok(Self {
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
            let channels = self.info.channels as usize;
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
        }
        Ok(())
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
            self.reader
                .seek(start.saturating_sub(rate / 2) as f64 / rate as f64)?;
            self.window.clear();
            self.eof = false;
            self.decode()?;
            self.start = self
                .reader
                .seconds()
                .map_or(0, |s| (s * rate as f64).round() as u64);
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
