//! Subtitle files: SubRip (.srt), and WebVTT where it is the same.

use bae_model::Time;

/// What is said, from when to when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cue {
    pub from: Time,
    pub to: Time,
    pub text: String,
}

const MS: i64 = Time::FLICKS_PER_SECOND / 1000;

/// The cues of a file, by where they begin. What is not one is passed over: numbers, notes and
/// settings are not needed, and a broken one does not take the others along.
pub fn read(file: &str) -> Vec<Cue> {
    let file = file.trim_start_matches('\u{feff}');
    let vtt = file.starts_with("WEBVTT");
    let lines: Vec<&str> = file.lines().map(str::trim).collect();
    let mut out: Vec<Cue> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some((from, to)) = times(lines[i]) else {
            i += 1;
            continue;
        };
        i += 1;
        let start = i;
        // (An empty line ends it. But some .srt have empty lines within what is said: there it
        // goes on to the number before the next times.)
        while i < lines.len() && times(lines[i]).is_none() && !(vtt && lines[i].is_empty()) {
            i += 1;
        }
        let mut end = i;
        let apart = end >= start + 2 && lines[end - 2].is_empty();
        if !vtt && i < lines.len() && apart && number(lines[end - 1]) {
            end -= 1;
        }
        let said = lines[start..end].iter().map(|l| plain(l));
        let said: Vec<String> = said.collect();
        let text = said.join("\n").trim().to_owned();
        if to > from && !text.is_empty() {
            out.push(Cue { from, to, text });
        }
    }
    out.sort_by_key(|c| (c.from, c.to));
    out
}

fn number(line: &str) -> bool {
    !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit())
}

/// `00:00:01,500 --> 00:00:04,000 X1:…`
fn times(line: &str) -> Option<(Time, Time)> {
    let (from, to) = line.split_once("-->")?;
    let to = to.trim().split_whitespace().next()?;
    Some((time(from.trim())?, time(to)?))
}

/// `[hh:]mm:ss[,.]mmm`
fn time(s: &str) -> Option<Time> {
    let (whole, part) = match s.split_once([',', '.']) {
        Some((whole, part)) => (whole, part),
        None => (s, "0"),
    };
    let mut seconds = 0_i64;
    let mut parts = 0;
    for n in whole.split(':') {
        let n: u32 = n.trim().parse().ok()?;
        seconds = seconds * 60 + i64::from(n);
        parts += 1;
    }
    let known = (2..=3).contains(&parts) && part.bytes().all(|b| b.is_ascii_digit());
    // (`,5` is half a second.)
    let ms: i64 = format!("{part:0<3}").get(..3)?.parse().ok()?;
    known.then(|| Time(seconds * Time::FLICKS_PER_SECOND + ms * MS))
}

/// Without `<i>`, `<font …>`, `{\an8}` and the names of characters.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(['<', '{']) {
        out.push_str(&rest[..at]);
        let inside = &rest[at + 1..];
        let first = inside.chars().next();
        let (is, close) = match rest.as_bytes()[at] {
            b'<' => (
                first.is_some_and(|c| c.is_ascii_alphabetic() || c == '/'),
                '>',
            ),
            _ => (first == Some('\\'), '}'),
        };
        match inside.find(close).filter(|_| is) {
            Some(end) => rest = &inside[end + 1..],
            None => {
                out.push_str(&rest[at..=at]);
                rest = inside;
            }
        }
    }
    out.push_str(rest);
    if !out.contains('&') {
        return out;
    }
    let names = [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&amp;", "&"),
    ];
    names.iter().fold(out, |s, (name, is)| s.replace(name, is))
}

/// A SubRip file: numbers from 1, times in milliseconds, an empty line behind each.
pub fn write(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (i, c) in cues.iter().enumerate() {
        let lines = c.text.lines().map(str::trim_end);
        let text: Vec<&str> = lines.filter(|l| !l.is_empty()).collect();
        out += &format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            stamp(c.from),
            stamp(c.to),
            text.join("\n")
        );
    }
    out
}

fn stamp(t: Time) -> String {
    let ms = (t.0.max(0) + MS / 2) / MS;
    let (s, ms) = (ms / 1000, ms % 1000);
    format!("{:02}:{:02}:{:02},{ms:03}", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(from: i64, to: i64, text: &str) -> Cue {
        Cue {
            from: Time(from * MS),
            to: Time(to * MS),
            text: text.to_owned(),
        }
    }

    #[test]
    fn what_is_written_is_read_again() {
        let cues = [
            cue(0, 1500, "做动画的人"),
            cue(1500, 3_723_004, "two\nlines"),
        ];
        let file = write(&cues);
        assert!(file.starts_with("1\n00:00:00,000 --> 00:00:01,500\n做动画的人\n\n2\n"));
        assert!(file.contains("00:00:01,500 --> 01:02:03,004\ntwo\nlines\n"));
        assert_eq!(read(&file), cues);
    }

    #[test]
    fn files_as_they_come() {
        // A mark at the beginning, lines ending as on Windows, tags, no empty line at the end.
        let file = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,000 X1:10\r\n{\\an8}<i>He said</i> 1 < 2\r\n\r\n2\r\n00:00:03,5 --> 00:00:04,000\r\n1984\r\n\r\nthen\r\n\r\n3\r\n00:00:05,000 --> 00:00:04,000\r\nbackwards";
        assert_eq!(
            read(file),
            [
                cue(1000, 2000, "He said 1 < 2"),
                cue(3500, 4000, "1984\n\nthen")
            ]
        );
        // WebVTT: no hours, a dot, names of characters; the later one first.
        let file = "WEBVTT\n\nNOTE by hand\n\n00:03.000 --> 00:04.000 line:0\nb\n\nfirst\n00:01.250 --> 00:02.000\na &amp; b\n";
        assert_eq!(read(file), [cue(1250, 2000, "a & b"), cue(3000, 4000, "b")]);
        assert_eq!(read("nothing of the kind"), []);
        assert_eq!(read("1\n--> \nx\n::,, --> 1\n"), []);
    }
}
