//! A movie packed as only the part that is used (`file:trim_start`) sounds as it
//! did before: the same samples at the same time, copied or encoded again.
#![cfg(any(windows, target_os = "macos"))]

use std::path::Path;

use bae_media::audio::time_to_sample;
use bae_media::export::AudioEncodeSettings;
use bae_media::mix::AudioMix;
use bae_media::visual_audio::AudioWindows;
use bae_media::{
    AlphaMode, AudioBuffer, ColorInfo, CpuFrame, EncodeSettings, FileAudio, FrameRate, ItemSound,
    MediaEncoders, MediaFormats, OpenOptions, PixelFormat, Time, TimeRange, TrimMode, TrimRequest,
    VideoCodec, Waveform,
};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};

const RATE: FrameRate = FrameRate::FPS_25;
const HZ: u32 = 48_000;
const FRAMES: i64 = 150;

/// A tone that rises: no part of it is like another.
fn heard(sample: i64) -> f32 {
    let t = sample as f64 / f64::from(HZ);
    ((200.0 + 60.0 * t) * t * std::f64::consts::TAU).sin() as f32 * 0.5
}

/// Six seconds of picture and sound.
fn movie(path: &Path, codec: VideoCodec, sound: &str) {
    let mut settings = EncodeSettings::new(path, codec, 160, 96, RATE);
    settings.keyframe_interval = Some(25);
    settings.audio = Some(AudioEncodeSettings {
        codec: sound.into(),
        ..AudioEncodeSettings::aac_stereo()
    });
    let mut writer = MediaEncoders::builtin().create(&settings).unwrap();
    // The sound goes ahead: a writer may wait for it.
    for f in 0..FRAMES {
        let start = time_to_sample(RATE.frame_to_time(f), HZ);
        let end = time_to_sample(RATE.frame_to_time(f + 1), HZ);
        let samples = (start..end).flat_map(|s| [heard(s), -heard(s)]).collect();
        writer
            .push_audio(&AudioBuffer {
                sample_rate: HZ,
                channels: 2,
                samples,
            })
            .unwrap();
    }
    writer.end_audio().unwrap();
    for f in 0..FRAMES {
        let shade = 40 + f as u8;
        writer
            .push_frame(&CpuFrame {
                width: 160,
                height: 96,
                format: PixelFormat::Bgra8,
                data: [shade, shade, shade, 255].repeat(160 * 96),
                pixel_aspect: settings.pixel_aspect,
                alpha: AlphaMode::Opaque,
                color: ColorInfo::default(),
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

/// Two seconds of a layer that starts 2.5 seconds into the movie `file`, or its
/// part from `trimmed` on: as they are played, what Audio Spectrum and Audio
/// Waveform read of them, and the peaks the Timeline draws.
fn heard_of(file: &Path, trimmed: Option<Time>) -> [Vec<f32>; 3] {
    let mut stage = Stage::new();
    let reg = CommandRegistry::with_builtins();
    let user = AuthorId::new("user:test").unwrap();
    let mut run = |id: &str, params| {
        reg.execute(&mut stage, &user, id, params).unwrap();
    };
    for (path, ty) in [
        ("/clip", "Asset"),
        ("/comp", "Comp"),
        ("/comp/layers", "Folder"),
        ("/comp/layers/l", "Layer"),
    ] {
        run(
            "prim.create",
            serde_json::json!({"path": path, "prim_type": ty}),
        );
    }
    let time = |t: f64| Value::Time(Time::from_seconds(t));
    let mut values = vec![
        ("/clip", "kind", Value::Enum("footage".into())),
        ("/clip", "has_audio", Value::Bool(true)),
        ("/clip", "frame_rate", Value::FrameRate(RATE)),
        ("/clip", "duration", Value::Time(RATE.frame_to_time(FRAMES))),
        (
            "/clip",
            "file:original",
            Value::String(file.to_string_lossy().into_owned()),
        ),
        ("/comp", "duration", time(2.0)),
        (
            "/comp/layers/l",
            "source",
            Value::PrimRef(PrimPath::new("/clip").unwrap()),
        ),
        ("/comp/layers/l", "start_time", time(-2.5)),
        ("/comp/layers/l", "out_point", time(2.0)),
    ];
    if let Some(start) = trimmed {
        values.push(("/clip", "file:trim_start", Value::Time(start)));
    }
    for (path, attr, value) in values {
        run(
            "attr.set",
            serde_json::json!({"path": path, "attr": attr, "value": value}),
        );
    }
    let mut mix = AudioMix::from_stage(&stage, &PrimPath::new("/comp").unwrap());
    let mut played = vec![[0.0; 2]; 2 * HZ as usize];
    let mut at = 0;
    for block in played.chunks_mut(1024) {
        mix.render(at, HZ, block).unwrap();
        at += block.len() as i64;
    }
    let path = |p: &str| PrimPath::new(p).unwrap();
    let sound = ItemSound::of(&stage.prim(&path("/clip")).unwrap());
    let timing = bae_anim::layer_timing(
        &stage.prim(&path("/comp/layers/l")).unwrap(),
        Time::from_seconds(2.0),
    );
    let read = AudioWindows::default()
        .read(file, sound, timing, Time::from_seconds(0.7), 20_000, 2)
        .unwrap();
    let wave = Waveform::from_source(&mut FileAudio::open(file).unwrap(), 1).unwrap();
    let peaks = (0..200).flat_map(|x| {
        let at = |x: i64| timing.layer_time(Time::from_seconds(x as f64 / 100.0));
        let ranges = sound.times(at(x), at(x + 1));
        let peaks = ranges.map(|(a, b)| wave.bucket_range(a, b)).into_iter();
        let highest = peaks.flatten().map(|i| wave.peaks[i * 2][1]);
        [highest.fold(0.0, f32::max)]
    });
    let peaks = peaks.collect();
    [played.iter().map(|s| s[0]).collect(), read, peaks]
}

#[test]
fn a_trimmed_movie_sounds_as_the_whole_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut cases = vec![("mp4", VideoCodec::H264, "aac")];
    if cfg!(target_os = "macos") {
        cases.push(("mov", VideoCodec::H264, "pcm_s16le"));
    }
    let mut wrong = Vec::new();
    for (ext, codec, sound) in cases {
        let quicktime = ext == "mov";
        let whole = dir.path().join(format!("whole_{sound}.{ext}"));
        movie(&whole, codec, sound);
        let before = heard_of(&whole, None);
        // (AAC is within that of what was written, from the first sample on.)
        let first = (2.5 * f64::from(HZ)) as i64;
        let played = before[0].iter().zip(first..);
        let written = played.map(|(v, i)| (v - heard(i)).abs());
        let written = written.fold(0.0, f32::max);
        println!("new pictures| {sound}: whole, off by {written}");
        if written > 0.02 {
            wrong.push(format!("{sound}, whole: off by {written}"));
        }
        let source = MediaFormats::builtin()
            .open(&whole, &OpenOptions::default())
            .unwrap();
        let info = source.info().clone();
        for mode in [TrimMode::Passthrough, TrimMode::Reencode] {
            let what = format!("{sound}, {mode:?}");
            let request = TrimRequest {
                source: whole.clone(),
                output: dir.path().join(format!("part_{sound}_{mode:?}.{ext}")),
                range: TimeRange::new(Time::from_seconds(2.4), Time::from_seconds(4.6)),
                handles: Time::ZERO,
                mode,
                reencode_codec: Some(VideoCodec::H264),
            };
            let trimmers = bae_media::builtin_trimmers();
            let trimmer = trimmers.iter().find(|t| t.supports(&info)).unwrap();
            let cut = trimmer.trim(&request).unwrap();
            let after = heard_of(&request.output, Some(cut.source_range.start));
            // Copied, or written again uncompressed, it is the same; AAC written
            // again is close to it.
            let again = cut.passthrough || quicktime;
            let most = if again { 1e-5 } else { 0.05 };
            let off = [0, 1, 2].map(|i| {
                let pairs = before[i].iter().zip(&after[i]);
                pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
            });
            println!(
                "new pictures| {what}: from {:?} on, off by {off:?}",
                cut.first_frame
            );
            if off.iter().any(|off| *off > most) {
                wrong.push(format!("{what}: off by {off:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
