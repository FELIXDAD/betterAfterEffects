//! Audio decoding with symphonia: exact PCM, random access, waveforms, and —
//! on macOS, with files made by the system's `afconvert` at test time — AAC
//! timing (encoder priming removed), FLAC and AIFF.

use std::path::Path;

use bae_media::audio;
use bae_media::{AudioSource, FileAudio, MemoryAudio, Time, Waveform};

const RATE: u32 = 48_000;

/// Interleaved stereo test signal: left 440 Hz sine, right a slow ramp.
fn signal(frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| {
            let t = i as f32 / RATE as f32;
            [
                (t * 440.0 * std::f32::consts::TAU).sin() * 0.5,
                (i as f32 / frames as f32) * 1.6 - 0.8,
            ]
        })
        .collect()
}

/// 16-bit PCM WAV writer (the format is simple enough to write by hand).
fn write_wav(path: &Path, channels: u16, samples: &[f32]) {
    let to_i16 = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&to_i16(s).to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

/// Exercise the device clock without making an audible sound.
#[test]
fn native_output_loops_and_stops_at_the_sample_boundary() {
    use bae_media::{mix::AudioMix, playback::AudioOutput};
    use std::time::{Duration, Instant};
    let output = match AudioOutput::open() {
        Ok(output) => output,
        Err(e) => {
            eprintln!("Skipping output device: {e}");
            return;
        }
    };
    let end = Time::from_seconds(0.1);
    let range = bae_model::TimeRange::new(Time::ZERO, end);
    output.prepare(AudioMix::default());
    output.seek(Time::ZERO, range, true);
    let deadline = Instant::now() + Duration::from_secs(4);
    while output.elapsed() <= end && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        output.elapsed() > end,
        "device clock did not cross the loop point"
    );
    output.seek(Time::ZERO, range, false);
    while !output.finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(output.finished());
    assert!((output.elapsed() - end).as_seconds().abs() < 0.001);
}

/// What the 16-bit file actually stores.
fn quantized(samples: &[f32]) -> Vec<f32> {
    samples
        .iter()
        .map(|&v| f32::from((v.clamp(-1.0, 1.0) * 32767.0).round() as i16) / 32768.0)
        .collect()
}

fn assert_samples_close(actual: &[f32], expected: &[f32], tolerance: f32) {
    assert_eq!(actual.len(), expected.len());
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        assert!((a - e).abs() <= tolerance, "sample {i}: {a} vs {e}");
    }
}

#[test]
fn wav_decodes_exactly_with_random_access() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tone.wav");
    let frames = RATE as usize; // one second
    let source = signal(frames);
    write_wav(&path, 2, &source);
    let reference = quantized(&source);

    let info = audio::file_info(&path).unwrap();
    assert_eq!(info.kind, bae_media::MediaKind::Audio);
    assert!(
        info.asset_attributes()
            .contains(&("duration", bae_model::Value::Time(Time::from_seconds(1.0))))
    );
    let streams = audio::probe(&path);
    assert_eq!(streams.len(), 1);
    assert_eq!((streams[0].sample_rate, streams[0].channels), (RATE, 2));
    assert_eq!(streams[0].frame_count, Some(frames as u64));

    let mut audio = FileAudio::open(&path).unwrap();
    // Sequential chunks.
    let mut all = Vec::new();
    let mut position = 0;
    loop {
        let chunk = audio.read(position, 1000).unwrap();
        if chunk.frames() == 0 {
            break;
        }
        position += chunk.frames() as u64;
        all.extend_from_slice(&chunk.samples);
    }
    assert_eq!(position, frames as u64);
    assert_samples_close(&all, &reference, 1e-6);

    // Random access: backwards, far ahead, near the end, past the end.
    for start in [30_000_u64, 100, 47_000, 12_345, 0] {
        let chunk = audio.read(start, 500).unwrap();
        let s = start as usize * 2;
        let expected = &reference[s..(s + chunk.samples.len()).min(reference.len())];
        assert_samples_close(&chunk.samples, expected, 1e-6);
    }
    assert_eq!(audio.read(47_900, 500).unwrap().frames(), 100);
    assert_eq!(audio.read(60_000, 10).unwrap().frames(), 0);
    assert_eq!(
        audio.read(48_000, 1).unwrap().duration(),
        Time::from_flicks(0)
    );
}

#[test]
fn waveform_from_file_matches_memory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wave.wav");
    let source = signal(RATE as usize / 2);
    write_wav(&path, 2, &source);
    let mut file = FileAudio::open(&path).unwrap();
    let from_file = Waveform::from_source(&mut file, 480).unwrap();
    let mut memory = MemoryAudio::new(RATE, 2, quantized(&source));
    let from_memory = Waveform::from_source(&mut memory, 480).unwrap();
    assert_eq!(from_file.buckets(), 50);
    assert_eq!(from_file, from_memory);
    // The sine's peaks are ±0.5 in every 10 ms bucket.
    let [lo, hi] = from_file.peak(10, 0).unwrap();
    assert!(
        (hi - 0.5).abs() < 0.01 && (lo + 0.5).abs() < 0.01,
        "{lo} {hi}"
    );
}

#[cfg(target_vendor = "apple")]
fn afconvert(args: &[&str]) -> bool {
    std::process::Command::new("/usr/bin/afconvert")
        .args(args)
        .status()
        .is_ok_and(|s| s.success())
}

/// AAC in M4A: rate, length and timing. A click written at exactly 0.5 s must
/// decode at 0.5 s (the encoder's priming samples are removed).
#[cfg(target_vendor = "apple")]
#[test]
fn aac_keeps_sync() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("click.wav");
    let m4a = dir.path().join("click.m4a");
    let frames = RATE as usize;
    let mut samples = vec![0.0_f32; frames * 2];
    // A short burst centred on 0.5 s.
    let click = RATE as usize / 2;
    for i in click - 24..click + 24 {
        let v = if i % 2 == 0 { 0.9 } else { -0.9 };
        samples[2 * i] = v;
        samples[2 * i + 1] = v;
    }
    write_wav(&wav, 2, &samples);
    if !afconvert(&[
        "-f",
        "m4af",
        "-d",
        "aac",
        wav.to_str().unwrap(),
        m4a.to_str().unwrap(),
    ]) {
        eprintln!("skipping: afconvert could not write AAC");
        return;
    }
    let mut audio = FileAudio::open(&m4a).unwrap();
    let info = audio.info().clone();
    assert_eq!(
        (info.sample_rate, info.channels, info.codec.as_str()),
        (RATE, 2, "aac")
    );
    let count = info.frame_count.unwrap();
    assert!(count.abs_diff(frames as u64) <= 1, "{count} frames");
    let decoded = audio.read(0, frames as u64).unwrap();
    let peak = decoded
        .samples
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .max_by(|a, b| a.1[0].abs().total_cmp(&b.1[0].abs()))
        .unwrap()
        .0;
    assert!(
        peak.abs_diff(click) <= 48,
        "click decoded at frame {peak}, expected {click} (priming not removed?)"
    );
    assert_eq!(
        audio::time_to_sample(audio::sample_to_time(peak as i64, RATE), RATE),
        peak as i64
    );
    // Seeking back to the click finds the same samples.
    let again = audio.read(click as u64 - 100, 200).unwrap();
    let s = (click - 100) * 2;
    assert_samples_close(&again.samples, &decoded.samples[s..s + 400], 1e-4);
}

#[cfg(target_vendor = "apple")]
#[test]
fn flac_and_aiff_are_lossless() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("src.wav");
    let source = signal(10_000);
    write_wav(&wav, 2, &source);
    let reference = quantized(&source);
    for (name, args) in [
        ("lossless.flac", ["-f", "flac", "-d", "flac"]),
        ("lossless.aif", ["-f", "AIFF", "-d", "BEI16"]),
    ] {
        let out = dir.path().join(name);
        let mut full = args.to_vec();
        full.extend([wav.to_str().unwrap(), out.to_str().unwrap()]);
        if !afconvert(&full) {
            eprintln!("skipping {name}: afconvert failed");
            continue;
        }
        let mut audio = FileAudio::open(&out).unwrap();
        assert_eq!(audio.info().frame_count, Some(10_000), "{name}");
        let decoded = audio.read(0, 10_000).unwrap();
        assert_samples_close(&decoded.samples, &reference, 1e-6);
        let tail = audio.read(9_000, 2_000).unwrap();
        assert_samples_close(&tail.samples, &reference[18_000..], 1e-6);
    }
}

/// Decoding a whole file in order, as building its waveform does (the
/// benchmark behind the symphonia `opt-level` choice, `docs/perf.md`). Run in
/// release with a long file:
///
/// `BAE_BENCH_AUDIO=<file.m4a> cargo test --release -p bae-media --test audio decode_throughput -- --ignored --nocapture`
#[test]
#[ignore = "benchmark: needs a long audio file (BAE_BENCH_AUDIO)"]
fn decode_throughput() {
    let Some(path) = std::env::var_os("BAE_BENCH_AUDIO") else {
        return;
    };
    let path = Path::new(&path);
    let rounds: usize = std::env::var("BAE_BENCH_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let mut times = Vec::new();
    let mut seconds = 0.0;
    for _ in 0..rounds {
        let mut file = FileAudio::open(path).unwrap();
        let info = file.info().clone();
        let start = std::time::Instant::now();
        let waveform = Waveform::from_source(&mut file, 256).unwrap();
        times.push(start.elapsed().as_secs_f64());
        seconds = (waveform.buckets() as f64 * 256.0) / f64::from(info.sample_rate);
    }
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    println!(
        "{}: {seconds:.0} s of audio decoded in {median:.2} s (median of {rounds}, {:.0}× real time; all: {times:.2?})",
        path.display(),
        seconds / median
    );
}

/// A project with the sound file `file` as footage of `attrs` in one layer.
fn footage_comp(
    file: &Path,
    attrs: &[(&str, bae_model::Value)],
    layer: &[(&str, bae_model::Value)],
) -> (bae_model::Stage, bae_model::PrimPath) {
    use bae_model::{PrimPath, Value};
    let mut stage = bae_model::Stage::new();
    let reg = bae_model::CommandRegistry::with_builtins();
    let user = bae_model::AuthorId::new("user:test").unwrap();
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
    let asset = [
        ("kind", Value::Enum("footage".into())),
        ("has_audio", Value::Bool(true)),
        (
            "file:original",
            Value::String(file.to_string_lossy().into_owned()),
        ),
    ];
    let second = |t| Value::Time(Time::from_seconds(t));
    let own = [
        ("source", Value::PrimRef(PrimPath::new("/clip").unwrap())),
        ("out_point", second(60.0)),
    ];
    let comp = [("duration", second(60.0))];
    for (path, values) in [
        ("/clip", &asset[..]),
        ("/clip", attrs),
        ("/comp", &comp),
        ("/comp/layers/l", &own),
        ("/comp/layers/l", layer),
    ] {
        for (attr, value) in values {
            run(
                "attr.set",
                serde_json::json!({"path": path, "attr": attr, "value": value}),
            );
        }
    }
    (stage, PrimPath::new("/comp").unwrap())
}

/// Footage that loops is heard without a gap, a click or a sample too many: the
/// samples AE 26.2.1 renders at 48 kHz around each seam (each says where in the
/// file it is from).
#[test]
fn sound_that_loops_goes_on_at_the_next_sample() {
    use bae_model::{FrameRate, Value};
    let dir = tempfile::tempdir().unwrap();
    let ramp = dir.path().join("ramp.wav");
    let of = |i: usize| (3000 + 20_000 * i / RATE as usize) as f32 / 32767.0;
    write_wav(&ramp, 1, &(0..RATE as usize).map(of).collect::<Vec<_>>());
    let half = dir.path().join("half.wav");
    write_wav(&half, 1, &(0..24_000).map(of).collect::<Vec<_>>());

    let time = |t: f64| Value::Time(Time::from_seconds(t));
    let rate = |fps: f64| Value::FrameRate(FrameRate::from_fps(fps));
    let three = ("loop", Value::Int(3));
    let sound = vec![("duration", time(1.0)), three.clone()];
    // A movie of 8 frames at 24 fps with half a second of sound.
    let movie = |fps: f64| {
        let frames = Value::Time(FrameRate::FPS_24.frame_to_time(8));
        let mut attrs = vec![
            ("duration", frames),
            three.clone(),
            ("frame_rate", rate(fps)),
        ];
        if fps != 24.0 {
            attrs.push(("file:frame_rate", rate(24.0)));
        }
        attrs
    };
    let remap = [
        ("time_remap_enabled", Value::Bool(true)),
        ("time_remap", time(0.0)),
    ];
    let end = [22_999, 22_999, 3000, 3000, 3000];
    for (what, file, attrs, layer, seams) in [
        (
            "sound",
            &ramp,
            sound.clone(),
            vec![],
            vec![
                (48_000, end),
                (96_000, end),
                (144_000, [22_999, 22_999, 0, 0, 0]),
            ],
        ),
        (
            "movie",
            &half,
            movie(24.0),
            vec![],
            vec![
                (16_000, [9665, 9666, 3000, 3000, 3000]),
                (32_000, [9665, 9666, 3000, 3000, 3000]),
                (48_000, [9665, 9666, 0, 0, 0]),
            ],
        ),
        (
            "movie at 12 fps",
            &half,
            movie(12.0),
            vec![],
            vec![
                (24_000, [12_999, 12_999, 0, 0, 0]),
                (32_000, [0, 0, 3000, 3000, 3000]),
                (64_000, [0, 0, 3000, 3000, 3000]),
            ],
        ),
        (
            "movie at 48 fps",
            &half,
            movie(48.0),
            vec![],
            vec![
                (8000, [6332, 6332, 3000, 3000, 3000]),
                (24_000, [6332, 6332, 0, 0, 0]),
            ],
        ),
        (
            "movie at 29.97 fps",
            &half,
            movie(29.97),
            vec![],
            vec![
                (12_813, [8337, 8338, 3000, 3000, 3000]),
                (25_626, [8337, 8338, 3000, 3000, 3000]),
            ],
        ),
        (
            "backwards",
            &ramp,
            sound.clone(),
            vec![("stretch", Value::Float(-100.0)), ("start_time", time(3.0))],
            // (One sample after AE's, as all sound that plays backwards is.)
            vec![(48_001, [3000, 3000, 22_999, 22_999, 22_998])],
        ),
        ("held", &ramp, sound, remap.to_vec(), vec![(48_000, [0; 5])]),
    ] {
        let (stage, comp) = footage_comp(file, &attrs, &layer);
        let mut mix = bae_media::mix::AudioMix::from_stage(&stage, &comp);
        // As playback asks for it, in blocks that meet the seams anywhere.
        let mut heard = vec![[0.0_f32; 2]; 150_000];
        let mut at = 0;
        for block in heard.chunks_mut(1111) {
            mix.render(at, RATE, block).unwrap();
            at += block.len() as i64;
        }
        for (seam, want) in seams {
            let got: Vec<i32> = heard[seam - 2..seam + 3]
                .iter()
                .map(|s| (s[0] * 32_768.0).round() as i32)
                .collect();
            let close = got.iter().zip(want).all(|(a, b)| (a - b).abs() <= 1);
            assert!(close, "{what} at {seam}: {got:?}, not {want:?}");
        }
        // Another block, asked for first.
        let mut late = [[0.0; 2]; 64];
        let mut mix = bae_media::mix::AudioMix::from_stage(&stage, &comp);
        mix.render(95_980, RATE, &mut late).unwrap();
        assert_eq!(late[..], heard[95_980..96_044], "{what}");
    }

    // A tone of whole waves: no step at a seam is larger than those in it, at
    // half and at one and a half times the speed too.
    let tone = dir.path().join("tone.wav");
    let wave = |i: usize| (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5;
    write_wav(&tone, 1, &(0..RATE as usize).map(wave).collect::<Vec<_>>());
    for stretch in [100.0, 200.0, 66.0] {
        let attrs = [("duration", time(1.0)), three.clone()];
        let layer = [("stretch", Value::Float(stretch))];
        let (stage, comp) = footage_comp(&tone, &attrs, &layer);
        let mut heard = vec![[0.0_f32; 2]; (3.0 * stretch / 100.0 * 48_000.0) as usize - 100];
        let mut mix = bae_media::mix::AudioMix::from_stage(&stage, &comp);
        mix.render(0, RATE, &mut heard).unwrap();
        let steps = |range: std::ops::Range<usize>| {
            let pairs = heard[range].windows(2).map(|p| (p[1][0] - p[0][0]).abs());
            pairs.fold(0.0_f32, f32::max)
        };
        let usual = steps(2000..10_000);
        assert!(usual > 0.01);
        assert!(steps(10_000..heard.len()) < usual * 1.01, "{stretch}");
    }
}

/// Movies whose picture and sound begin apart (`fixtures/generate_offsets.sh`): the source
/// begins with the first picture, and the sound is where the movie has it (After Effects
/// 26.2.1). One in fragments has its sound at all.
#[test]
fn sound_begins_where_the_movie_has_it() {
    tone_begins("late-sound.mp4", 1.0, 1.6);
    tone_begins("late-picture.mp4", 0.48, 1.58);
    tone_begins("fragmented.mp4", 1.0, 1.6);
    tone_begins("pieces.mp4", 1.0, 1.6);
}

/// An MP3 file with a varying bit rate that does not say its length: 3 s of silence, 3 of noise.
#[test]
fn an_mp3_without_a_length_is_counted() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let path = fixtures.join("no-length.mp3");
    let mut source = FileAudio::open(&path).unwrap();
    let info = source.info().clone();
    let length = info.frame_count.unwrap() as f64 / f64::from(info.sample_rate);
    assert!((6.0..6.2).contains(&length), "{length} s");
    assert_eq!(audio::probe(&path)[0], info);
    // The end is there.
    let late = source
        .read(u64::from(info.sample_rate) * 11 / 2, 2000)
        .unwrap();
    assert_eq!(late.frames(), 2000);
    assert!(late.samples.iter().any(|v| v.abs() > 0.05));
}

/// The same where the system decodes the sound: HE-AAC, and on Windows Matroska and transport
/// streams. (The HE-AAC encoder puts 65 ms more before the sound than these files say, of which
/// 20 are known. After Effects 26.2.1 has the tones at 0.999 and 0.523 s; in the transport
/// streams at 0.978 and 0.459, a packet before where they were.)
#[cfg(any(windows, target_vendor = "apple"))]
#[test]
fn sound_of_the_system_begins_where_the_movie_has_it() {
    let mut movies = vec![("late-sound-he.mp4", 1.044), ("late-picture-he.mp4", 0.524)];
    if cfg!(windows) {
        movies.extend([("late-sound.mkv", 1.0), ("late-picture.mkv", 0.48)]);
        movies.extend([("late-sound.ts", 1.0), ("late-picture.ts", 0.48)]);
    }
    for (file, tone) in movies {
        let mut source = FileAudio::open(&fixture(file)).unwrap();
        assert_eq!(source.info().codec, "system", "{file}");
        heard_at(file, &mut source, tone, 0.012);
    }
}

fn fixture(file: &str) -> std::path::PathBuf {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    fixtures.join(file)
}

/// In the time of the source `file` the tone begins at `tone`, and the source is `length` long.
fn tone_begins(file: &str, tone: f64, length: f64) {
    let path = fixture(file);
    let mut source = FileAudio::open(&path).unwrap();
    assert_eq!(audio::probe(&path)[0], *source.info(), "{file}");
    let frames = source.info().frame_count.unwrap() as f64 / f64::from(RATE);
    assert!((frames - length).abs() < 0.03, "{file}: {frames} s");
    heard_at(file, &mut source, tone, 0.005);
}

/// The tone in `source` begins at `tone`, give or take `near`, wherever it is read from.
fn heard_at(file: &str, source: &mut FileAudio, tone: f64, near: f64) {
    assert_eq!(source.info().sample_rate, RATE, "{file}");
    // (Media Foundation has two channels of HE-AAC in one.)
    let channels = usize::from(source.info().channels);
    let whole = source.read(0, u64::from(RATE) * 3).unwrap().samples;
    let heard = whole.iter().position(|v| v.abs() > 0.1);
    let heard = heard.unwrap_or_else(|| panic!("{file} is silent")) / channels;
    let heard = heard as f64 / f64::from(RATE);
    assert!((heard - tone).abs() < near, "{file}: heard at {heard} s");
    // (Windows' reader leaves out the last group of packets of a transport stream, here 0.32 s.)
    let length = whole.len() / channels;
    assert!(length > 60_000, "{file}: {length} samples");
    // In the silence, across the beginning, after a jump back.
    for start in [56_000, 100, 22_000, 47_000, 0, 30_000] {
        let part = source.read(start, 4000).unwrap().samples;
        let same = &whole[start as usize * channels..(start as usize + 4000) * channels];
        let apart = |(a, b): (&f32, &f32)| (a - b).abs() > 2e-3;
        assert_eq!(part.len(), 4000 * channels, "{file} at {start}");
        assert!(!part.iter().zip(same).any(apart), "{file} at {start}");
    }
}
