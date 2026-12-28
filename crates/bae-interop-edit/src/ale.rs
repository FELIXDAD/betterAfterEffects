//! The footage of a project as an Avid Log Exchange file: a table that other applications read
//! names, timecodes and files from.

use bae_model::FrameRate;

use crate::edl::timecode;
use crate::timeline::{Source, SourceKind};

/// The files among `sources`; `rate`: that of the list.
pub fn write(sources: &[Source], rate: FrameRate) -> String {
    let high = sources.iter().filter_map(|s| s.size).map(|(_, h)| h).max();
    // (The kinds of picture it knows; everything else is one of its own.)
    let format = match high {
        Some(1080) => "1080",
        Some(720) => "720",
        Some(576) => "PAL",
        Some(486) => "NTSC",
        _ => "CUSTOM",
    };
    let fps = (rate.as_f64() * 1000.0).round() / 1000.0;
    let mut out = format!(
        "Heading\r\nFIELD_DELIM\tTABS\r\nVIDEO_FORMAT\t{format}\r\nAUDIO_FORMAT\t48khz\r\nFPS\t{fps}\r\n\r\n\
         Column\r\nName\tTracks\tStart\tEnd\tDuration\tTape\tSource File\r\n\r\nData\r\n"
    );
    // (Neither can be in a cell.)
    let cell = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let files = sources
        .iter()
        .filter(|s| s.kind == SourceKind::Media && s.path.is_some());
    for s in files {
        let long = s.duration.unwrap_or_default();
        let own = s.frame_rate.unwrap_or(rate);
        let at = |t| timecode(own, t);
        let tracks = match (s.has_video, s.has_audio) {
            (true, true) => "VA1A2",
            (true, false) => "V",
            _ => "A1A2",
        };
        let path = s.path.as_deref().unwrap_or_default();
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let cells = [
            cell(&s.name),
            tracks.to_owned(),
            at(s.start_timecode),
            at(s.start_timecode + long),
            at(long),
            String::new(),
            cell(file),
        ];
        out.push_str(&cells.join("\t"));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::Time;

    #[test]
    fn a_line_for_every_film() {
        let film = Source {
            name: "Take\t1".into(),
            path: Some("C:\\footage\\take1.mov".into()),
            size: Some((1920, 1080)),
            frame_rate: Some(FrameRate::FPS_25),
            duration: Some(Time::from_seconds(10.0)),
            start_timecode: Time::from_seconds(3600.0),
            has_video: true,
            has_audio: true,
            ..Source::default()
        };
        let still = Source {
            kind: SourceKind::Still,
            ..film.clone()
        };
        let text = write(&[film, still], FrameRate::FPS_25);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[2..5],
            ["VIDEO_FORMAT\t1080", "AUDIO_FORMAT\t48khz", "FPS\t25"]
        );
        assert_eq!(
            lines[10..],
            ["Take 1\tVA1A2\t01:00:00:00\t01:00:10:00\t00:00:10:00\t\ttake1.mov"]
        );
    }
}
