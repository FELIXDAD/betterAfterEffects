//! Optional movie reader. FFmpeg's tools load their sibling shared libraries
//! in a separate process. No codecs are linked into the application.
use crate::{
    AlphaMode, AudioInfo, ColorInfo, CpuFrame, FrameRate, FrameRequest, MediaError, MediaFormat,
    MediaInfo, MediaKind, MediaSource, PixelAspect, PixelFormat, SampleType, VideoInfo,
};
use serde_json::Value;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Per-user component folder. Never discover executables on PATH or next to a movie.
pub fn directory() -> Option<PathBuf> {
    bae_platform::dirs::AppDirs::resolve()
        .ok()
        .map(|d| d.data.join("Decoders").join("ffmpeg"))
}

fn binary(name: &str) -> Option<PathBuf> {
    let bin = directory()?
        .join("bin")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    (bin.is_absolute() && bin.is_file()).then_some(bin)
}

/// Both tools are required, including for offline installation.
pub fn installed() -> bool {
    binary("ffmpeg").is_some() && binary("ffprobe").is_some()
}

fn command(name: &str) -> Result<Command, MediaError> {
    let exe = binary(name).ok_or(MediaError::DecoderComponentRequired)?;
    let mut cmd = Command::new(&exe);
    cmd.current_dir(exe.parent().unwrap())
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-format_whitelist",
        "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,asf,mpegts,mxf,gif,ogg,aac,wav,aiff,flac,mp3",
    ]);
    Ok(cmd)
}

fn probe(path: &Path) -> Result<Value, MediaError> {
    let output = command("ffprobe")?
        .args(["-show_streams", "-show_format", "-of", "json", "-i"])
        .arg(std::path::absolute(path).map_err(|e| MediaError::io(path, e))?)
        .output()
        .map_err(|e| MediaError::decode(path, e))?;
    if !output.status.success() {
        return Err(MediaError::decode(path, "cannot read media headers"));
    }
    serde_json::from_slice(&output.stdout).map_err(|e| MediaError::decode(path, e))
}

fn duration(stream: &Value, doc: &Value) -> Option<f64> {
    [&stream["duration"], &doc["format"]["duration"]]
        .into_iter()
        .find_map(|x| {
            x.as_str()?
                .parse::<f64>()
                .ok()
                .filter(|s| s.is_finite() && *s > 0.)
        })
}

fn ratio(s: &Value) -> Option<(u32, u32)> {
    let (a, b) = s.as_str()?.split_once(['/', ':'])?;
    let a = a.parse().ok()?;
    let b = b.parse().ok()?;
    (a != 0 && b != 0).then_some((a, b))
}

fn audio_info(s: &Value, doc: &Value) -> Option<AudioInfo> {
    if s["codec_type"] != "audio" {
        return None;
    }
    let sample_rate = s["sample_rate"].as_str()?.parse::<u32>().ok()?;
    let channels = u16::try_from(s["channels"].as_u64()?).ok()?;
    if !(1..=64).contains(&channels) || !(1..=768000).contains(&sample_rate) {
        return None;
    }
    Some(AudioInfo {
        sample_rate,
        channels,
        frame_count: duration(s, doc).map(|d| (d * sample_rate as f64).round() as u64),
        codec: s["codec_name"].as_str()?.into(),
    })
}

fn metadata(path: &Path, doc: &Value) -> Result<MediaInfo, MediaError> {
    let bad = |m| MediaError::decode(path, m);
    let streams = doc["streams"].as_array().ok_or_else(|| bad("no tracks"))?;
    let v = streams
        .iter()
        .find(|v| v["codec_type"] == "video" && v["disposition"]["attached_pic"] != 1)
        .ok_or_else(|| bad("no video stream"))?;
    let (num, den) = ratio(&v["avg_frame_rate"])
        .or_else(|| ratio(&v["r_frame_rate"]))
        .ok_or_else(|| bad("unknown video rate"))?;
    let rate = FrameRate::new(num, den);
    if !crate::time::is_valid_rate(rate) {
        return Err(bad("invalid video rate"));
    }
    let dimension = |x: &Value| {
        x.as_u64()
            .filter(|v| (1..=32768).contains(v))
            .map(|v| v as u32)
            .ok_or_else(|| bad("invalid video dimensions"))
    };
    let (width, height) = (dimension(&v["width"])?, dimension(&v["height"])?);
    if u64::from(width) * u64::from(height) > 134217728 {
        return Err(bad("picture too large"));
    }
    let (x, y) = ratio(&v["sample_aspect_ratio"]).unwrap_or((1, 1));
    let pix = v["pix_fmt"].as_str().unwrap_or("");
    let depth = v["bits_per_raw_sample"]
        .as_str()
        .and_then(|s| s.parse::<u8>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            if pix.contains("10") {
                10
            } else if pix.contains("12") {
                12
            } else if pix.contains("16") {
                16
            } else {
                8
            }
        });
    let alpha = if pix.starts_with("yuva")
        || pix.starts_with("gbrap")
        || matches!(
            pix,
            "rgba" | "bgra" | "argb" | "abgr" | "pal8" | "rgba64le" | "rgba64be"
        ) {
        AlphaMode::Straight
    } else {
        AlphaMode::Opaque
    };
    let codec = v["codec_name"]
        .as_str()
        .ok_or_else(|| bad("unknown video codec"))?;
    let prim = match v["color_primaries"].as_str() {
        Some("bt2020") => 9,
        Some("smpte432") => 12,
        Some("bt709") => 1,
        _ => 2,
    };
    let trc = match v["color_transfer"].as_str() {
        Some("smpte2084") => 16,
        Some("arib-std-b67") => 18,
        Some("bt709") => 1,
        Some("iec61966-2-1") => 13,
        _ => 2,
    };
    let frame_count = v["nb_frames"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .filter(|n| *n != 0)
        .or_else(|| duration(v, doc).map(|d| (d * num as f64 / den as f64).round().max(1.) as u64));
    let video = VideoInfo {
        width,
        height,
        frame_rate: Some(rate),
        frame_count,
        pixel_aspect: PixelAspect::new(x, y),
        bit_depth: depth,
        sample_type: SampleType::UInt,
        alpha,
        alpha_unlabeled: false,
        matte: [0; 3],
        color: ColorInfo::from_cicp(prim, trc, 0, true),
        codec: codec.into(),
    };
    Ok(MediaInfo {
        path: path.into(),
        kind: MediaKind::Movie,
        format: "ffmpeg".into(),
        video: Some(video),
        audio: streams.iter().filter_map(|s| audio_info(s, doc)).collect(),
        timecode: None,
        sequence: None,
    })
}

/// One decoder per active stream. A sequential read advances the pipe; a
/// discontinuity closes and reaps the child before the next accurate seek.
struct Pipe(Child);

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Pipe {
    fn open(
        path: &Path,
        seconds: f64,
        options: &[&str],
        output: &[&str],
    ) -> Result<Self, MediaError> {
        let mut cmd = command("ffmpeg")?;
        cmd.args(["-nostdin", "-threads", "2", "-filter_threads", "1"])
            .args(options);
        if seconds > 0. {
            cmd.args(["-ss", &format!("{seconds:.9}")]);
        }
        cmd.arg("-i")
            .arg(std::path::absolute(path).map_err(|e| MediaError::io(path, e))?)
            .args(output)
            .arg("pipe:1")
            .stdout(Stdio::piped())
            .spawn()
            .map(Self)
            .map_err(|e| MediaError::decode(path, e))
    }

    fn read(&mut self, data: &mut [u8]) -> io::Result<()> {
        self.0.stdout.as_mut().unwrap().read_exact(data)
    }
}

#[derive(Debug)]
pub(crate) struct Movies;
impl MediaFormat for Movies {
    fn id(&self) -> &str {
        "ffmpeg"
    }
    fn extensions(&self) -> &[&str] {
        &["mov", "mp4", "m4v"]
    }
    fn sniff(&self, _: &[u8]) -> bool {
        false
    }
    fn priority(&self) -> i32 {
        -1
    }
    fn is_image(&self) -> bool {
        false
    }
    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let doc = probe(path)?;
        let info = metadata(path, &doc)?;
        let orientation = crate::mp4::read_moov(path)
            .as_deref()
            .and_then(crate::mp4::orientation)
            .unwrap_or_default();
        let display = crate::orientation::Display::new(&info, orientation);
        #[cfg(windows)]
        let cuda = crate::media_foundation::hardware_enabled()
            && info
                .video
                .as_ref()
                .is_some_and(|v| v.codec == "h264" && v.bit_depth == 10)
            && doc["streams"]
                .as_array()
                .is_some_and(|s| s.iter().any(|v| v["pix_fmt"] == "yuv422p10le"));
        #[cfg(not(windows))]
        let cuda = false;
        Ok(Box::new(Movie {
            info,
            display,
            cuda,
            pipe: None,
            next: 0,
        }))
    }
}

struct Movie {
    info: MediaInfo,
    display: crate::orientation::Display,
    cuda: bool,
    pipe: Option<Pipe>,
    next: i64,
}

impl MediaSource for Movie {
    fn info(&self) -> &MediaInfo {
        self.display.info(&self.info)
    }
    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
        crate::source::check_index(&self.info, request.index)?;
        let v = self.info.video.as_ref().unwrap();
        let rate = v.frame_rate.unwrap();
        let wide = v.bit_depth > 8;
        let (fmt, pix) = if wide {
            (PixelFormat::Rgba16, "rgba64le")
        } else {
            (PixelFormat::Rgba8, "rgba")
        };
        if request.index != self.next {
            self.pipe = None;
        }
        let mut data =
            vec![0; v.width as usize * v.height as usize * fmt.bytes_per_pixel() as usize];
        loop {
            if self.pipe.is_none() {
                let seconds = rate.frame_to_time(request.index).as_seconds();
                let input: &[&str] = if self.cuda {
                    &["-noautorotate", "-hwaccel", "cuda"]
                } else {
                    &["-noautorotate"]
                };
                self.pipe = Some(Pipe::open(
                    &self.info.path,
                    seconds,
                    input,
                    &[
                        "-map",
                        "0:V:0",
                        "-fps_mode",
                        "passthrough",
                        "-pix_fmt",
                        pix,
                        "-threads",
                        "1",
                        "-f",
                        "rawvideo",
                    ],
                )?);
            }
            match self.pipe.as_mut().unwrap().read(&mut data) {
                Ok(()) => break,
                Err(e) => {
                    // NVDEC may reject a profile after initialization. Reopen
                    // at this exact frame in software, once per source.
                    self.pipe = None;
                    if !self.cuda {
                        return Err(MediaError::decode(&self.info.path, e));
                    }
                    self.cuda = false;
                }
            }
        }
        self.next = request.index + 1;
        Ok(self.display.orientation.frame(CpuFrame {
            width: v.width,
            height: v.height,
            format: fmt,
            data,
            alpha: v.alpha,
            color: v.color.clone(),
            pixel_aspect: v.pixel_aspect,
        }))
    }
}
