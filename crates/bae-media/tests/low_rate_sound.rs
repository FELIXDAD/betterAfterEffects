//! Sound of low bit rates (#2555): HE-AAC, whose core alone would play at the
//! wrong speed or without its high notes, and MP3 behind a large cover. The
//! system's decoder reads the first; the files are of
//! `fixtures/generate_sound.py`.

use std::path::{Path, PathBuf};

use bae_media::audio::file_info;
use bae_media::{AudioSource, FileAudio};

const RATE: u32 = 44_100;

fn fixture(name: &str) -> PathBuf {
    let sound = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sound");
    sound.join(name)
}

/// How loud `frequency` is in `samples`.
fn level(samples: &[f32], frequency: f32) -> f32 {
    let step = std::f32::consts::TAU * frequency / RATE as f32;
    let (mut a, mut b) = (0.0_f64, 0.0_f64);
    for (i, s) in samples.iter().enumerate() {
        let angle = f64::from(step) * i as f64;
        a += f64::from(*s) * angle.cos();
        b += f64::from(*s) * angle.sin();
    }
    (a.hypot(b) * 2.0 / samples.len() as f64) as f32
}

/// All of a file, and what must be true of each of them: the pitches where they
/// belong, the louder part at 1.0 s, the whole length.
fn heard(path: &Path) -> Vec<f32> {
    let mut audio = FileAudio::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let name = path.file_name().unwrap().to_string_lossy();
    let info = audio.info().clone();
    assert_eq!((info.sample_rate, info.channels), (RATE, 2), "{name}");
    let all = audio.read(0, 10 * u64::from(RATE)).unwrap().samples;
    let seconds = (all.len() / 2) as f64 / f64::from(RATE);
    assert!((1.49..1.70).contains(&seconds), "{name}: {seconds} s");
    let side = |side: usize| {
        all.iter()
            .skip(side)
            .step_by(2)
            .copied()
            .collect::<Vec<_>>()
    };
    let start = |samples: &[f32]| samples.iter().position(|s| s.abs() > 0.15).unwrap();
    for (samples, own, other) in [(side(0), 1000.0, 3000.0), (side(1), 3000.0, 1000.0)] {
        let from = start(&samples);
        let at = from as f64 / f64::from(RATE);
        // HE-AAC as macOS's encoder makes it is 48 ms late in AE 26.2.1 as well.
        let want = if name.starts_with("he") { 1.048 } else { 1.0 };
        assert!((at - want).abs() < 0.005, "{name}: louder at {at} s");
        let loud = &samples[from + 2000..from + 6410];
        assert!(
            level(loud, own) > 0.4,
            "{name}: {own} Hz {}",
            level(loud, own)
        );
        assert!(
            level(loud, other) < 0.06,
            "{name}: {other} Hz {}",
            level(loud, other)
        );
    }
    all
}

#[test]
fn he_aac_is_heard_whole() {
    for name in ["he-aac.m4a", "he-aac-said.m4a", "he-aac.aac"] {
        heard(&fixture(name));
    }
    let info = file_info(&fixture("he-aac-said.m4a")).expect("it can be imported");
    assert!(info.video.is_none());
    assert_eq!(info.audio[0].sample_rate, RATE);
}

#[test]
fn parametric_stereo_has_both_channels() {
    for name in ["he-aac-v2-said.m4a", "he-aac-v2.aac"] {
        stereo(&fixture(name));
    }
}

fn stereo(path: &Path) {
    let mut audio = FileAudio::open(path).unwrap();
    assert_eq!((audio.info().sample_rate, audio.info().channels), (RATE, 2));
    let all = audio.read(0, 10 * u64::from(RATE)).unwrap().samples;
    let loud = |side: usize| -> Vec<f32> {
        let from = (1.06 * f64::from(RATE)) as usize;
        let side = all.iter().skip(side).step_by(2);
        side.skip(from).take(4410).copied().collect()
    };
    // (Stereo is only described: each side has more of its own.)
    let (left, right) = (loud(0), loud(1));
    assert!(
        level(&left, 1000.0) > 0.3,
        "louder at 1.05 s, as it was made"
    );
    assert!(level(&left, 1000.0) > 2.0 * level(&right, 1000.0));
    assert!(level(&right, 3000.0) > 2.0 * level(&left, 3000.0));
}

#[test]
fn a_jump_reads_the_same_sound() {
    for name in ["he-aac.m4a", "he-aac-said.m4a", "he-aac.aac", "tone.mp3"] {
        let path = fixture(name);
        let all = heard(&path);
        let mut audio = FileAudio::open(&path).unwrap();
        for from in [50_000_u64, 44_100, 20_000, 0, 60_000] {
            let part = audio.read(from, 2_000).unwrap().samples;
            assert_eq!(part.len(), 4_000, "{name} at {from}");
            let whole = &all[from as usize * 2..][..4_000];
            let off = part.iter().zip(whole).map(|(a, b)| (a - b).abs());
            let most = off.fold(0.0, f32::max);
            assert!(most < 0.02, "{name} at {from}: {most} off");
        }
        // Past the end there is nothing.
        assert!(
            audio.read(500_000, 100).unwrap().samples.is_empty(),
            "{name}"
        );
    }
}

/// An ID3v2 tag with a picture of `size` bytes.
fn tag(size: usize) -> Vec<u8> {
    let sevens = |n: usize| [21, 14, 7, 0].map(|shift| (n >> shift & 127) as u8);
    let picture = [b"\0image/png\0\x03\0".as_slice(), &vec![0x55; size]].concat();
    let mut tag = b"ID3\x03\0\0".to_vec();
    tag.extend(sevens(picture.len() + 10));
    tag.extend(b"APIC");
    tag.extend((picture.len() as u32).to_be_bytes());
    tag.extend([0, 0]);
    tag.extend(picture);
    tag
}

#[test]
fn an_mp3_opens_behind_any_cover() {
    let dir = tempfile::tempdir().unwrap();
    let sound = std::fs::read(fixture("tone.mp3")).unwrap();
    let plain = heard(&fixture("tone.mp3"));
    // (With 3 MB it was not opened; two tags in a row happen too.)
    for (name, front) in [
        ("small.mp3", tag(20_000)),
        ("large.mp3", tag(3_000_000)),
        ("two.mp3", [tag(1_500_000), tag(2_000_000)].concat()),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, [front, sound.clone()].concat()).unwrap();
        assert_eq!(heard(&path), plain, "{name}");
        let info = file_info(&path).expect("it can be imported");
        assert!(
            info.video.is_none(),
            "the cover is no picture of the footage"
        );
        // (Back to the start, behind the tag.)
        let mut audio = FileAudio::open(&path).unwrap();
        audio.read(60_000, 100).unwrap();
        assert_eq!(audio.read(0, 100).unwrap().samples, plain[..200], "{name}");
    }
    // A tag that says it is longer than its file is no tag.
    let mut cut = tag(3_000_000);
    cut.truncate(5_000);
    let path = dir.path().join("cut.mp3");
    std::fs::write(&path, [cut, sound].concat()).unwrap();
    heard(&path);
}
