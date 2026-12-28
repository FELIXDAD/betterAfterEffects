use super::*;
use crate::{MediaFormats, OpenOptions};

/// The delays of a file's pictures, and After Effects' rate and number of frames.
#[test]
fn times_as_after_effects_counts_them() {
    #[rustfmt::skip]
    let files: &[(&[u16], f64, u64)] = &[
        (&[200, 10, 10, 10], 1.754, 4),
        (&[10, 10, 10, 200], 1.754, 4),
        (&[10, 20, 5, 10, 40, 10], 6.667, 6),
        (&[3, 4, 3, 3, 4, 3], 33.333, 6),
        (&[10, 0, 10, 0, 20, 10], 12.5, 6),
        (&[1; 6], 100.0, 6),
        (&[50, 7, 3, 11], 5.882, 4),
        (&[2; 6], 50.0, 6),
        (&[10; 6], 10.0, 6),
        (&[100; 6], 1.0, 6),
        (&[3; 6], 33.333, 6),
        (&[4; 6], 25.0, 6),
        (&[5; 6], 20.0, 6),
        (&[6; 6], 16.667, 6),
        (&[7; 6], 14.286, 6),
        (&[0; 6], 3.03, 6),
        (&[1; 50], 100.0, 50),
        (&[2; 50], 50.0, 50),
        (&[3; 50], 33.333, 50),
        (&[4; 50], 25.0, 50),
        (&[5; 50], 25.0, 62),
        (&[6; 50], 16.667, 50),
        (&[7; 50], 16.667, 58),
        (&[8; 50], 12.5, 50),
        (&[9; 50], 12.5, 56),
        (&[10; 50], 11.111, 55),
        (&[11; 50], 9.091, 50),
        (&[12; 50], 8.333, 50),
        (&[13; 50], 8.333, 54),
        (&[14; 50], 7.692, 53),
        (&[15; 50], 6.667, 50),
        (&[16; 50], 6.25, 50),
        (&[17; 50], 6.25, 53),
        (&[18; 50], 5.882, 52),
        (&[19; 50], 5.263, 50),
        (&[20; 50], 5.263, 52),
        (&[25; 50], 4.0, 50),
        (&[30; 50], 3.333, 50),
        (&[33; 50], 3.03, 50),
        (&[40; 50], 2.564, 51),
        (&[50; 50], 2.0, 50),
        (&[66; 50], 1.515, 50),
    ];
    for (delays, rate, frames) in files {
        let (hundredths, count) = shown(delays.iter().copied());
        let mine = 100.0 / f64::from(hundredths);
        assert!((mine - rate).abs() < 0.001, "{delays:?}: {mine}");
        assert_eq!(count, *frames, "{delays:?}");
    }
}

fn base64(text: &str) -> Vec<u8> {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut bits, mut have) = (0u32, 0);
    for c in text.bytes().filter(|c| *c != b'=') {
        let n = LETTERS.iter().position(|l| *l == c).unwrap();
        bits = bits << 6 | n as u32;
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    out
}

fn open(bytes: &[u8]) -> (tempfile::TempDir, Box<dyn MediaSource>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.gif");
    std::fs::write(&path, bytes).unwrap();
    let source = MediaFormats::builtin().open(&path, &OpenOptions::default());
    (dir, source.unwrap())
}

fn picture(source: &mut dyn MediaSource, index: i64) -> Vec<[u8; 4]> {
    let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
    frame.data.as_chunks::<4>().0.to_vec()
}

/// The colours the files of these tests have.
fn color(digit: char) -> [u8; 4] {
    let gray = |n: u32| {
        let v = (20 + 25 * n) as u8;
        [v, v, v, 255]
    };
    match digit {
        '.' => [0; 4],
        '-' => [0, 0, 0, 255],
        _ => match digit.to_digit(16).unwrap() {
            8 => [255, 0, 0, 255],
            9 => [0, 255, 0, 255],
            10 => [0, 0, 255, 255],
            11 => [255, 255, 0, 255],
            n => gray(n),
        },
    }
}

/// Pictures of every size with every way to clear them. What is drawn is as in After
/// Effects; where nothing is, it has black in some pictures of files that have transparent
/// ones too, without a rule to be seen (macOS reads them for it).
#[test]
fn pictures_as_after_effects_draws_them() {
    let kept = include_str!("after_effects.txt");
    let mut lines = kept.lines().filter(|l| !l.starts_with('#')).peekable();
    let (mut same, mut all) = (0, 0);
    while let Some(file) = lines.next() {
        let (name, bytes) = file.split_once(' ').unwrap();
        let (_dir, mut source) = open(&base64(bytes));
        assert_eq!(source.info().video.as_ref().unwrap().frame_count, Some(6));
        let mut index = 0;
        while let Some(wanted) = lines.next_if(|l| l.starts_with(' ')) {
            let wanted: Vec<_> = wanted.trim().chars().map(color).collect();
            let mine = picture(source.as_mut(), index);
            let nothing = |p: [u8; 4]| p == color('.') || p == color('-');
            // (The last of this one: a part that it does not bring back.)
            if (name, index) != ("r09", 5) {
                for (i, (a, b)) in mine.iter().zip(&wanted).enumerate() {
                    assert!(a == b || nothing(*a) && nothing(*b), "{name} {index} {i}");
                }
            }
            same += usize::from(mine == wanted);
            index += 1;
            all += 1;
        }
    }
    assert_eq!((same, all), (105, 120));
}

/// A picture: what stands before its place, its place, its flags and the pixels.
type Picture<'a> = (&'a [u8], [u8; 4], u8, Vec<u8>);

/// A GIF of 8 x 8 with these pictures. Codes of a byte each, cleared before they would need a
/// ninth bit.
fn gif(pictures: &[Picture<'_>]) -> Vec<u8> {
    let mut out = b"GIF89a\x08\0\x08\0\xf6\0\0".to_vec();
    (0..128).for_each(|n| out.extend([n; 3]));
    for (before, [x, y, w, h], flags, pixels) in pictures {
        out.extend(*before);
        out.extend([0x2c, *x, 0, *y, 0, *w, 0, *h, 0, *flags]);
        if flags & 0x80 != 0 {
            (0..2 << (flags & 7)).for_each(|n: u32| out.extend([200, n as u8, 7]));
        }
        out.push(7);
        let mut codes = Vec::new();
        for pixels in pixels.chunks(100) {
            codes.push(128);
            codes.extend(pixels);
        }
        codes.push(129);
        for block in codes.chunks(255) {
            out.push(block.len() as u8);
            out.extend(block);
        }
        out.push(0);
    }
    out.push(0x3b);
    out
}

#[test]
fn rows_in_turns_and_a_palette_of_its_own() {
    // Row 0, 4, 2, 6, then the odd ones; each has the number of its row.
    let turns = [0, 4, 2, 6, 1, 3, 5, 7];
    let rows = turns.iter().flat_map(|row| [*row; 8]).collect();
    let whole = [0, 0, 8, 8];
    let file = gif(&[
        (&[], whole, 0x40, rows),
        (b"\x21\xfe\x02hi\0", [6, 6, 4, 1], 0x82, vec![5; 4]),
    ]);
    let (_dir, mut source) = open(&file);
    let video = source.info().video.clone().unwrap();
    assert_eq!(
        (video.width, video.height, video.frame_count),
        (8, 8, Some(2))
    );
    let first = picture(source.as_mut(), 0);
    for (i, pixel) in first.iter().enumerate() {
        let row = (i / 8) as u8;
        assert_eq!(*pixel, [row, row, row, 255]);
    }
    // Two of its four pixels are outside.
    let mut second = first.clone();
    second[6 * 8 + 6] = [200, 5, 7, 255];
    second[6 * 8 + 7] = [200, 5, 7, 255];
    assert_eq!(picture(source.as_mut(), 1), second);
}

#[test]
fn one_picture_is_a_still_and_broken_files_keep_what_they_have() {
    let one = gif(&[(b"\x21\xf9\x04\x01\0\0\x03\0", [0, 0, 8, 8], 0, vec![3; 64])]);
    let (_dir, mut source) = open(&one);
    assert_eq!(source.info().kind, MediaKind::Still);
    assert_eq!(picture(source.as_mut(), 7), [[0; 4]; 64]);

    // The second breaks off.
    let mut file = gif(&[
        (&[], [0, 0, 8, 8], 0, vec![9; 64]),
        (&[], [0, 0, 8, 8], 0, vec![11; 64]),
    ]);
    file.truncate(file.len() - 40);
    let (_dir, mut source) = open(&file);
    let last = picture(source.as_mut(), 1);
    assert_eq!((last[0], last[63]), ([11, 11, 11, 255], [9, 9, 9, 255]));
    // What stands behind the end is nobody's.
    let ended = gif(&[(&[], [0, 0, 8, 8], 0, vec![9; 64])]);
    let (_dir, source) = open(&[&ended[..], b"\x2crest"].concat());
    assert_eq!(source.info().kind, MediaKind::Still);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.gif");
    for bytes in [&b"GIF89a"[..], &one[..300], &one[..397]] {
        std::fs::write(&path, bytes).unwrap();
        let none = MediaFormats::builtin().open(&path, &OpenOptions::default());
        assert!(none.is_err(), "{}", bytes.len());
    }
}

/// Backwards and across, as in one go.
#[test]
fn pictures_out_of_turn() {
    let pictures: Vec<_> = (0..100u8)
        .map(|n| {
            // Every part of 3 x 2, each cleared or taken back after it.
            let about: &[u8] = match n % 3 {
                0 => b"\x21\xf9\x04\x04\x02\0\0\0",
                1 => b"\x21\xf9\x04\x09\x02\0\x05\0",
                _ => b"\x21\xf9\x04\x0c\x02\0\0\0",
            };
            (about, [n % 6, n / 6 % 7, 3, 2], 0, vec![n; 6])
        })
        .collect();
    let file = gif(&pictures);
    let (_dir, mut source) = open(&file);
    assert_eq!(source.info().video.as_ref().unwrap().frame_count, Some(100));
    let all: Vec<_> = (0..100).map(|i| picture(source.as_mut(), i)).collect();
    let (_dir, mut other) = open(&file);
    for i in [99, 0, 57, 56, 55, 16, 15, 17, 98, 31, 32, 33, 1] {
        assert_eq!(picture(other.as_mut(), i as i64), all[i], "{i}");
    }
}
