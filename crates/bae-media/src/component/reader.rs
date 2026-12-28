//! Persistent demuxer and decoder. One owner, access serialized by MediaLibrary.
use super::ffi::*;
use crate::{AudioInfo, MediaError};
use std::{
    ffi::{CStr, CString},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Reader {
    pub api: &'static Api,
    pub path: PathBuf,
    fmt: *mut Format,
    codec: *mut Codec,
    packet: *mut Packet,
    pub frame: *mut Frame,
    index: i32,
    draining: bool,
    transport_keys: Option<std::collections::BTreeMap<i64, i64>>,
    pub cancel: Arc<AtomicBool>,
    pub hardware: bool,
    prefer_hardware: bool,
    lease: Option<Arc<super::admission::Lease>>,
}
// SAFETY: every pointer belongs to this decoder. No borrowed plane escapes
// the read call. FFmpeg may call the interrupt callback from its own threads,
// but that callback only reads the shared atomic.
unsafe impl Send for Reader {}
impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: all free functions accept null and reset their owning pointers.
        unsafe {
            (self.api.av_frame_free)(&mut self.frame);
            (self.api.av_packet_free)(&mut self.packet);
            (self.api.avcodec_free_context)(&mut self.codec);
            (self.api.avformat_close_input)(&mut self.fmt);
        }
    }
}
unsafe extern "C" fn interrupt(opaque: Ptr) -> i32 {
    // SAFETY: the Arc outlives the input context.
    i32::from(unsafe { &*opaque.cast::<AtomicBool>() }.load(Ordering::Relaxed))
}
unsafe extern "C" fn hardware_format<const PIXEL: i32>(
    ctx: *mut Codec,
    mut formats: *const i32,
) -> i32 {
    // SAFETY: AVCodecContext.get_format receives an AV_PIX_FMT_NONE terminated list.
    unsafe {
        while *formats != -1 {
            if *formats == PIXEL {
                if PIXEL == CUDA {
                    // The reader owns this lease until after avcodec_free_context.
                    // Rejecting hardware selects the persistent CPU reader.
                    let lease = &*(*ctx).opaque.cast::<super::admission::Lease>();
                    if !lease.reserve(ctx) {
                        return -1;
                    }
                }
                return PIXEL;
            }
            formats = formats.add(1);
        }
    }
    -1
}
impl Reader {
    pub fn check(&self, code: i32) -> Result<(), MediaError> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(MediaError::Canceled);
        }
        if code >= 0 {
            return Ok(());
        }
        let mut msg = [0; 128];
        // SAFETY: av_strerror writes a terminated string or fails.
        unsafe {
            if (self.api.av_strerror)(code, msg.as_mut_ptr(), msg.len()) >= 0 {
                return Err(MediaError::decode(
                    &self.path,
                    CStr::from_ptr(msg.as_ptr()).to_string_lossy(),
                ));
            }
        }
        Err(MediaError::decode(&self.path, code))
    }
    pub fn open(
        path: &Path,
        kind: i32,
        hardware: bool,
        cancel: Arc<AtomicBool>,
    ) -> Result<Self, MediaError> {
        let api = api().ok_or(MediaError::DecoderComponentRequired)?;
        let absolute = std::path::absolute(path).map_err(|e| MediaError::io(path, e))?;
        let file = CString::new(
            absolute
                .to_str()
                .ok_or_else(|| MediaError::decode(path, "invalid path"))?,
        )
        .map_err(|e| MediaError::decode(path, e))?;
        // SAFETY: all allocations go into the owner before any fallible operation.
        // open_input also frees and clears fmt on failure. The options dictionary
        // belongs to the caller even on failure.
        unsafe {
            let mut r = Self {
                api,
                path: path.to_owned(),
                fmt: (api.avformat_alloc_context)(),
                codec: null_mut(),
                packet: (api.av_packet_alloc)(),
                frame: (api.av_frame_alloc)(),
                index: -1,
                draining: false,
                transport_keys: (kind == 0
                    && path.extension().and_then(|s| s.to_str()).is_some_and(|e| {
                        [
                            "ts", "mts", "m2ts", "mpg", "mpeg", "vob", "m1v", "m2v", "h263", "263",
                        ]
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(e))
                    }))
                .then(Default::default),
                cancel,
                hardware: false,
                prefer_hardware: hardware,
                lease: None,
            };
            if r.fmt.is_null() || r.packet.is_null() || r.frame.is_null() {
                return Err(MediaError::decode(path, "decoder allocation failed"));
            }
            (*r.fmt).interrupt = Interrupt {
                callback: interrupt,
                opaque: Arc::as_ptr(&r.cancel).cast_mut().cast(),
            };
            let mut options = null_mut();
            let containers = c"mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,asf,mpegts,mxf,gif,ogg,aac,wav,aiff,flac,mp3,mpeg,mpegvideo,flv,dv,h263,ac3,ape,w64,caf,dts,amr";
            for (name, value) in [
                (c"protocol_whitelist", c"file"),
                (c"format_whitelist", containers),
            ] {
                let code = (api.av_dict_set)(&mut options, name.as_ptr(), value.as_ptr(), 0);
                if code < 0 {
                    (api.av_dict_free)(&mut options);
                    r.check(code)?;
                }
            }
            let code =
                (api.avformat_open_input)(&mut r.fmt, file.as_ptr(), null_mut(), &mut options);
            (api.av_dict_free)(&mut options);
            r.check(code)?;
            r.check((api.avformat_find_stream_info)(r.fmt, null_mut()))?;
            let index = (api.av_find_best_stream)(r.fmt, kind, -1, -1, null_mut(), 0);
            r.check(index)?;
            r.index = index;
            let stream = r.stream();
            let params = stream.params;
            if !stream.time_base.valid() || params.is_null() {
                return Err(MediaError::decode(path, "invalid stream"));
            }
            if kind == 0 {
                super::dimensions(path, (*params).width, (*params).height)?;
            }
            let decoder = (api.avcodec_find_decoder)((*params).id);
            if decoder.is_null() {
                return Err(MediaError::Unsupported(r.name(&*params)));
            }
            Ok(r)
        }
    }
    fn activate(&mut self) -> Result<(), MediaError> {
        if !self.codec.is_null() {
            return Ok(());
        }
        let api = self.api;
        let params = self.stream().params;
        // SAFETY: the demuxer owns the parameters. Configure a private
        // context before publishing it to the decode loop.
        unsafe {
            let p = &*params;
            let name = self.name(p);
            // The native AV1 decoder drives FFmpeg hardware accelerators.
            // Select dav1d explicitly for CPU decoding, including a retry
            // after the hardware session failed on this stream.
            #[cfg(target_os = "macos")]
            let vt = self.prefer_hardware
                && name == "av1"
                && objc2_video_toolbox::VTIsHardwareDecodeSupported(
                    objc2_core_media::kCMVideoCodecType_AV1,
                );
            #[cfg(not(target_os = "macos"))]
            let vt = false;
            let decoder = if name == "av1" {
                self.hardware = vt;
                let name = if vt { c"av1" } else { c"libdav1d" };
                (api.avcodec_find_decoder_by_name)(name.as_ptr())
            } else {
                (api.avcodec_find_decoder)(p.id)
            };
            if decoder.is_null() {
                return Err(MediaError::Unsupported(name));
            }
            if cfg!(windows)
                && self.prefer_hardware
                && name == "h264"
                && super::pixels::descriptor(api, p.format).is_ok_and(|v| v.horizontal == 1)
            {
                self.lease = super::admission::Lease::acquire(api, p);
            }
            let mut codec = (api.avcodec_alloc_context3)(decoder);
            if codec.is_null() {
                return Err(MediaError::decode(&self.path, "codec allocation failed"));
            }
            let setup = (|| {
                self.check((api.avcodec_parameters_to_context)(codec, params))?;
                (*codec).time_base = self.stream().time_base;
                if let Some(lease) = &self.lease {
                    self.hardware = true;
                    (*codec).threads = 1;
                    (*codec).device = lease.reference();
                    if (*codec).device.is_null() {
                        return Err(MediaError::decode(
                            &self.path,
                            "CUDA device reference failed",
                        ));
                    }
                    (*codec).opaque = Arc::as_ptr(lease).cast_mut().cast();
                    (*codec).get_format = hardware_format::<CUDA>;
                } else if vt {
                    (*codec).threads = 1;
                    self.check((api.av_hwdevice_ctx_create)(
                        &mut (*codec).device,
                        HWDEVICE_VIDEOTOOLBOX,
                        null(),
                        null_mut(),
                        0,
                    ))?;
                    (*codec).get_format = hardware_format::<VIDEOTOOLBOX>;
                } else {
                    (*codec).threads =
                        std::thread::available_parallelism().map_or(2, |n| n.get().min(8) as i32);
                }
                self.check((api.avcodec_open2)(codec, decoder, null_mut()))
            })();
            if let Err(error) = setup {
                (api.avcodec_free_context)(&mut codec);
                self.lease = None;
                return Err(error);
            }
            self.codec = codec;
            Ok(())
        }
    }
    pub fn stream(&self) -> &Stream {
        // SAFETY: av_find_best_stream returned this index into fmt.streams.
        unsafe { &**(*self.fmt).streams.add(self.index as usize) }
    }
    pub fn params(&self) -> &Params {
        // SAFETY: a stream's parameters remain valid for the input lifetime.
        unsafe { &*self.stream().params }
    }
    pub fn name(&self, p: &Params) -> String {
        // SAFETY: returns a static terminated name including for unknown codecs.
        unsafe {
            CStr::from_ptr((self.api.avcodec_get_name)(p.id))
                .to_string_lossy()
                .into_owned()
        }
    }
    pub fn duration(&self, s: &Stream) -> Option<f64> {
        if s.duration > 0 && s.time_base.valid() {
            return Some(s.duration as f64 * s.time_base.seconds());
        }
        // SAFETY: the input remains open.
        let us = unsafe { (*self.fmt).duration };
        (us > 0).then_some(us as f64 / 1e6)
    }
    pub fn audio_info(&self, s: &Stream) -> Option<AudioInfo> {
        // SAFETY: a demuxed stream has an owned parameters block.
        let p = unsafe { s.params.as_ref() }?;
        if p.kind != 1
            || !(1..=64).contains(&p.layout.channels)
            || !(1..=768000).contains(&p.sample_rate)
        {
            return None;
        }
        Some(AudioInfo {
            codec: self.name(p),
            sample_rate: p.sample_rate as u32,
            channels: p.layout.channels as u16,
            frame_count: self
                .duration(s)
                .map(|d| (d * p.sample_rate as f64).round() as u64),
        })
    }
    pub fn audio_tracks(&self) -> Vec<AudioInfo> {
        // SAFETY: the array is owned by the input. Never retained across reads.
        unsafe {
            (0..(*self.fmt).count as usize)
                .filter_map(|i| self.audio_info(&**(*self.fmt).streams.add(i)))
                .collect()
        }
    }
    /// How much later this stream begins than the first picture, in seconds (before it:
    /// negative); 0 in a file without one.
    pub fn after_picture(&self) -> f64 {
        let begins = |s: &Stream| match s.start {
            NOPTS => 0.0,
            start => start as f64 * s.time_base.seconds(),
        };
        // SAFETY: the streams and their parameters are owned by the open input.
        let picture = unsafe {
            (0..(*self.fmt).count as usize)
                .map(|i| &**(*self.fmt).streams.add(i))
                .find(|s| s.time_base.valid() && s.params.as_ref().is_some_and(|p| p.kind == 0))
        };
        picture.map_or(0.0, |picture| begins(self.stream()) - begins(picture))
    }
    fn start(&self) -> i64 {
        let t = self.stream().start;
        if t == NOPTS { 0 } else { t }
    }
    pub fn seconds(&self) -> Option<f64> {
        // SAFETY: frame was received on the current stream.
        let frame = unsafe { &*self.frame };
        let t = if frame.timestamp == NOPTS {
            frame.pts
        } else {
            frame.timestamp
        };
        (t != NOPTS)
            .then(|| t.saturating_sub(self.start()) as f64 * self.stream().time_base.seconds())
    }
    pub fn seek(&mut self, seconds: f64) -> Result<(), MediaError> {
        self.activate()?;
        let stamp = self
            .start()
            .saturating_add((seconds / self.stream().time_base.seconds()).round() as i64);
        // Unindexed program and transport streams can seek to
        // a non-sync PES. Use known key packet offsets (or the stream head),
        // and extend the index as packets are consumed.
        let (stream, target, flags) = if let Some(keys) = &self.transport_keys {
            (
                -1,
                keys.range(..=stamp).next_back().map_or(0, |(_, pos)| *pos),
                2,
            )
        } else {
            (self.index, stamp, 1)
        };
        // SAFETY: AVSEEK_FLAG_BYTE for transport packets, otherwise
        // AVSEEK_FLAG_BACKWARD for the demuxer's preceding keyframe.
        unsafe {
            self.check((self.api.av_seek_frame)(self.fmt, stream, target, flags))?;
            (self.api.avcodec_flush_buffers)(self.codec);
        }
        self.draining = false;
        Ok(())
    }
    pub fn next(&mut self) -> Result<bool, MediaError> {
        self.activate()?;
        let a = self.api;
        // SAFETY: receive until EAGAIN before sending one packet. On EOF send
        // one null packet and drain the decoder. Unref each demuxed packet once.
        unsafe {
            loop {
                self.check(0)?;
                let code = (a.avcodec_receive_frame)(self.codec, self.frame);
                if code == EOF {
                    return Ok(false);
                }
                if code != EAGAIN {
                    self.check(code)?;
                    if let Some(lease) = &self.lease {
                        lease.allocated();
                    }
                    return Ok(true);
                }
                if self.draining {
                    return Ok(false);
                }
                loop {
                    let code = (a.av_read_frame)(self.fmt, self.packet);
                    if code == EOF {
                        self.draining = true;
                        self.check((a.avcodec_send_packet)(self.codec, null()))?;
                        break;
                    }
                    if code >= 0 && self.cancel.load(Ordering::Relaxed) {
                        (a.av_packet_unref)(self.packet);
                        return Err(MediaError::Canceled);
                    }
                    if code < 0 {
                        self.check(code)?;
                    }
                    let matched = (*self.packet).stream == self.index;
                    if matched && let Some(keys) = &mut self.transport_keys {
                        let packet = &*self.packet;
                        if packet.flags & 1 != 0 && packet.pos >= 0 && packet.pts != NOPTS {
                            keys.insert(packet.pts, packet.pos);
                        }
                    }
                    let status = if matched {
                        (a.avcodec_send_packet)(self.codec, self.packet)
                    } else {
                        0
                    };
                    (a.av_packet_unref)(self.packet);
                    self.check(status)?;
                    if matched {
                        break;
                    }
                }
            }
        }
    }
    pub fn take_image(&mut self) -> Result<Image, MediaError> {
        // SAFETY: hand the whole decoder reference to the consumer. The
        // next receive uses an independent frame header.
        let fresh = unsafe { (self.api.av_frame_alloc)() };
        if fresh.is_null() {
            return Err(MediaError::decode(&self.path, "frame allocation failed"));
        }
        Ok(Image {
            api: self.api,
            frame: std::mem::replace(&mut self.frame, fresh),
        })
    }
}

pub(super) struct Image {
    pub api: &'static Api,
    frame: *mut Frame,
}
// SAFETY: the frame reference has been transferred, not borrowed. Only
// this owner can replace or free it. FFmpeg's AVBufferRef is thread safe.
unsafe impl Send for Image {}
impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: release this image's sole frame header and attached buffers.
        unsafe { (self.api.av_frame_free)(&mut self.frame) }
    }
}
impl Image {
    pub fn frame(&self) -> &Frame {
        // SAFETY: the owner is borrowed until the last use of this reference.
        unsafe { &*self.frame }
    }
    pub fn download(&mut self) -> Result<(), MediaError> {
        if matches!(self.frame().format, CUDA | VIDEOTOOLBOX) {
            let _timer = crate::timing::Timed::new(crate::timing::Stage::Readback);
            // SAFETY: the device frame and its device context are retained for
            // the transfer. The new CPU frame replaces it only after success.
            unsafe {
                let mut cpu = (self.api.av_frame_alloc)();
                if cpu.is_null() {
                    return Err(MediaError::Unsupported("frame allocation failed".into()));
                }
                let code = (self.api.av_hwframe_transfer_data)(cpu, self.frame, 0);
                if code >= 0 {
                    std::mem::swap(&mut cpu, &mut self.frame)
                }
                (self.api.av_frame_free)(&mut cpu);
                if code < 0 {
                    return Err(MediaError::Platform {
                        framework: "FFmpeg",
                        message: format!("hardware frame transfer failed ({code})"),
                    });
                }
            }
        }
        Ok(())
    }
}
