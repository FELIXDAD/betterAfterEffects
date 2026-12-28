//! What the menus and keys do with captions (`edit.caption`), and the files they come from and go
//! to. The tracks are the timeline's, the list of what they say is the Text panel's (`text`).

use std::path::{Path, PathBuf};

use bae_edit::captions::{USUAL, cues};
use bae_edit::query::{Clip, TrackKind};
use bae_edit::srt::{self, Cue};
use bae_edit::{Timeline, Track};
use bae_model::{FrameRate, PrimPath, Time, UNDO_GROUP, UndoGroup};
use bae_ui::files::{OpenRequest, SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};
use serde_json::{Value, json};

use crate::export::{file_name, usual_folder};
use crate::properties::PANEL as PROPERTIES;
use crate::session::{EditSession, SharedEdit};
use crate::timecode::timecode;

pub(crate) const CAPTION: &str = "edit.caption";
/// File > Export > Captions.
pub(crate) const EXPORT: &str = "pr.export_captions";
/// The Text panel.
pub(crate) const TEXT: &str = "pr.text";
/// No file of what is said is larger; what is, is something else.
const MOST: u64 = 64 << 20;

pub(crate) fn tracks(t: &Timeline) -> impl DoubleEndedIterator<Item = &Track> {
    let is = |t: &&Track| t.info.kind == TrackKind::Caption;
    t.tracks.iter().filter(is)
}

/// Which of them are to be seen, as the lines of the menu say it.
pub(crate) fn shown(t: &Timeline) -> Option<&'static str> {
    let all = tracks(t).count();
    match tracks(t).filter(|t| t.info.enabled).count() {
        _ if all == 0 => None,
        0 => Some("hide_all"),
        on if on == all => Some("show_all"),
        1 => Some("show_active"),
        _ => None,
    }
}

/// The track that is meant: that of a caption that is selected, the one that was chosen, the
/// first one.
pub(crate) fn active<'t>(session: &EditSession, t: &'t Timeline) -> Option<&'t Track> {
    let of = |c: &PrimPath| Some(&t.tracks[t.clip(c)?.0]);
    let chosen = session.chosen();
    let selected = chosen.iter().filter_map(of);
    let selected = { selected }.find(|t| t.info.kind == TrackKind::Caption);
    let own = session.captions.as_ref();
    let named = || tracks(t).find(|t| Some(&t.info.path) == own);
    selected.or_else(named).or_else(|| tracks(t).next())
}

/// Those of the selected clips that are captions.
pub(crate) fn chosen<'t>(session: &EditSession, t: &'t Timeline) -> Vec<&'t Clip> {
    let own = session.chosen();
    let own = own.iter().filter_map(|c| t.clip(c));
    let own = own.filter(|(track, _)| t.tracks[*track].info.kind == TrackKind::Caption);
    let mut own: Vec<&Clip> = own.map(|(_, c)| c).collect();
    own.sort_by_key(|c| c.place.start());
    own
}

/// `edit.caption`.
pub(crate) fn run(shared: &SharedEdit, cx: &mut PanelContext<'_>, params: &Value) {
    let word = |key: &str| params.get(key).and_then(Value::as_str);
    let what = word("what").unwrap_or_default();
    if what == "export" {
        return export(shared, cx, word("kind").unwrap_or("srt"));
    }
    if what == "import" {
        return ask(shared, cx);
    }
    let mut session = shared.lock();
    session.sync(cx.stage);
    let Some(t) = session.timeline().cloned() else {
        return cx.notice("No sequence is open.");
    };
    let sequence = t.sequence.path.clone();
    let now = session.playhead();
    let track = active(&session, &t);
    match what {
        "panel" => cx.open_panel(TEXT),
        "properties" => cx.open_panel(PROPERTIES),
        "write" => {
            let clip = word("clip").and_then(|c| PrimPath::new(c).ok());
            if let Some(clip) = clip.filter(|c| t.clip(c).is_some()) {
                session.select(&clip, false, true);
                session.says = Some(clip);
                cx.open_panel(TEXT);
            }
        }
        "track" => {
            let params = json!({"sequence": sequence, "kind": "caption"});
            cx.invoke_with("track.add", params);
        }
        "add" => {
            let mut own = track.into_iter().flat_map(|t| t.clips());
            if own.any(|c| c.place.contains(now)) {
                return cx.notice("There is a caption already.");
            }
            let own = track.map(|t| &t.info.path);
            let text = tr("New caption");
            let params = json!({"sequence": sequence, "track": own, "at": now, "text": text});
            session.pasted(now, now + USUAL + USUAL);
            cx.invoke_with("caption.add", params);
        }
        "next" | "previous" => {
            let own = track.into_iter().flat_map(|t| t.clips());
            let starts = own.map(|c| (c.place.start(), &c.path));
            let to = match what {
                "next" => { starts }.filter(|s| s.0 > now).min(),
                _ => { starts }.filter(|s| s.0 < now).max(),
            };
            if let Some((at, clip)) = to {
                session.go_to(at);
                session.select(clip, false, true);
            }
        }
        "show_all" | "hide_all" | "show_active" => {
            let own = track.map(|t| &t.info.path);
            let group = UndoGroup::new();
            for track in tracks(&t).map(|t| &t.info) {
                let on = match what {
                    "show_all" => true,
                    "hide_all" => false,
                    _ => Some(&track.path) == own,
                };
                if on != track.enabled {
                    let mut params = json!({"track": track.path, "enabled": on});
                    params[UNDO_GROUP] = json!(group);
                    cx.invoke_with("track.set", params);
                }
            }
        }
        "to_graphics" => {
            let own = chosen(&session, &t);
            let own: Vec<_> = own.iter().map(|c| &c.path).collect();
            if own.is_empty() {
                return cx.notice("No caption is selected.");
            }
            let params = json!({"sequence": sequence, "captions": own});
            cx.invoke_with("graphic.from_captions", params);
        }
        "split" => {
            // At the playhead where that is within it, else in the middle.
            let own = chosen(&session, &t);
            let here = track.into_iter().flat_map(|t| t.clips());
            let here = { here }.find(|c| c.place.contains(now));
            let Some(clip) = own.first().copied().or(here) else {
                return cx.notice("No caption is selected.");
            };
            let within = clip.place.start() < now && now < clip.place.end();
            let params = json!({"clip": clip.path, "at": within.then_some(now)});
            cx.invoke_with("caption.split", params);
        }
        "merge" => {
            let mut own = chosen(&session, &t);
            // (One alone goes with the next one.)
            let alone = match own[..] {
                [one] => Some(one.place.end()),
                _ => None,
            };
            if let Some((end, track)) = alone.zip(track) {
                let next = track.clips().iter().find(|c| c.place.start() >= end);
                own.extend(next);
            }
            if own.len() < 2 {
                return cx.notice("Select captions that follow each other.");
            }
            let clips: Vec<_> = own.iter().map(|c| &c.path).collect();
            cx.invoke_with("caption.merge", json!({ "clips": clips }));
        }
        _ => {}
    }
}

fn is_captions(file: &Path) -> bool {
    let known = |e: &std::ffi::OsStr| ["srt", "vtt"].iter().any(|k| e.eq_ignore_ascii_case(k));
    file.is_file() && file.extension().is_some_and(known)
}

/// What is said, whichever Unicode it is in. `None`: it is none.
fn decoded(bytes: Vec<u8>) -> Option<String> {
    let wide = |of: fn([u8; 2]) -> u16| {
        let all = bytes[2..].as_chunks::<2>().0.iter().map(|b| of(*b));
        String::from_utf16(&all.collect::<Vec<_>>()).ok()
    };
    match bytes.get(..2) {
        Some([0xff, 0xfe]) => wide(u16::from_le_bytes),
        Some([0xfe, 0xff]) => wide(u16::from_be_bytes),
        _ => String::from_utf8(bytes).ok(),
    }
}

/// Files with captions among `files`: each goes to a new track of the sequence in front, at the
/// times it says itself. What is left.
pub(crate) fn import(
    cx: &mut PanelContext<'_>,
    sequence: Option<&PrimPath>,
    files: Vec<PathBuf>,
) -> Vec<PathBuf> {
    let (own, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| is_captions(f));
    for file in own {
        let Some(sequence) = sequence else {
            cx.notice("Open a sequence first: captions go onto a track of it.");
            break;
        };
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let large = std::fs::metadata(&file).is_ok_and(|m| m.len() > MOST);
        let text = match std::fs::read(&file) {
            Err(why) => Err(why.to_string()),
            Ok(_) if large => Err(tr("There are no captions in it.").to_owned()),
            Ok(bytes) => decoded(bytes).ok_or_else(|| {
                tr("It is not in UTF-8. Save it so and import it again.").to_owned()
            }),
        };
        match text {
            Ok(text) if srt::read(&text).is_empty() => {
                cx.notice(format!("{name}: {}", tr("There are no captions in it.")));
            }
            Ok(text) => {
                let params = json!({"sequence": sequence, "file": text});
                cx.invoke_with("caption.import", params);
            }
            Err(why) => cx.notice(format!("{name}: {why}")),
        }
    }
    files
}

/// Which file, the user says. (Nothing is held while that window waits.)
fn ask(shared: &SharedEdit, cx: &mut PanelContext<'_>) {
    let sequence = shared.lock().active.clone();
    let request = OpenRequest {
        title: tr("Import captions from file").to_owned(),
        filters: vec![("SRT, VTT".to_owned(), vec!["srt".into(), "vtt".into()])],
        multiple: true,
        ..OpenRequest::default()
    };
    let files = SharedFilePicker::open(cx.resources, &request);
    import(cx, sequence.as_ref(), files);
}

/// What a file of the kind says.
fn written(cues: &[Cue], kind: &str, (rate, start): (FrameRate, Time)) -> String {
    match kind {
        "txt" => { cues.iter() }.map(|c| format!("{}\n", c.text)).collect(),
        // (With a mark at its beginning, so that Excel takes it for Unicode.)
        "csv" => {
            let quoted = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
            let time = |t: Time| timecode(rate, t + start);
            let head = ["Start", "End", "Text"].map(|t| quoted(tr(t))).join(",");
            let mut out = format!("\u{feff}{head}\r\n");
            for c in cues {
                let line = [quoted(&time(c.from)), quoted(&time(c.to)), quoted(&c.text)];
                out += &format!("{}\r\n", line.join(","));
            }
            out
        }
        _ => srt::write(cues),
    }
}

/// The captions of the track that is meant into a file, the user says where. (Nothing is held
/// while that window waits.)
fn export(shared: &SharedEdit, cx: &mut PanelContext<'_>, kind: &str) {
    let of = {
        let mut session = shared.lock();
        session.sync(cx.stage);
        let t = session.timeline().cloned();
        t.and_then(|t| {
            let cues = cues(&t, &active(&session, &t)?.info.path);
            let times = (t.sequence.frame_rate, t.sequence.start_timecode);
            Some((cues, t.sequence.name.clone(), times))
        })
    };
    let Some((cues, name, times)) = of.filter(|of| !of.0.is_empty()) else {
        return cx.notice("There are no captions to export.");
    };
    let request = SaveRequest {
        title: tr("Export captions").to_owned(),
        filters: vec![(kind.to_uppercase(), vec![kind.to_owned()])],
        directory: Some(usual_folder(cx.resources)),
        file_name: format!("{}.{kind}", file_name(&name)),
    };
    let Some(mut file) = SharedFilePicker::save(cx.resources, &request) else {
        return;
    };
    if { file.extension() }.is_none_or(|e| !e.eq_ignore_ascii_case(kind)) {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        file = file.with_file_name(format!("{name}.{kind}"));
    }
    match std::fs::write(&file, written(&cues, kind, times)) {
        Ok(()) => cx.notice(format!("{} {}", tr("Exported:"), file.display())),
        Err(why) => cx.notice(format!("{}: {why}", file.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files() {
        let cue = |from: f64, to: f64, text: &str| Cue {
            from: Time::from_seconds(from),
            to: Time::from_seconds(to),
            text: text.to_owned(),
        };
        let cues = [cue(1.0, 2.5, "一\n二"), cue(3.0, 4.0, "say \"three\"")];
        let times = (FrameRate::FPS_25, Time::from_seconds(3600.0));
        assert_eq!(written(&cues, "txt", times), "一\n二\nsay \"three\"\n");
        let csv = written(&cues, "csv", times);
        assert!(csv.ends_with(
            "\"01:00:01:00\",\"01:00:02:12\",\"一\n二\"\r\n\"01:00:03:00\",\"01:00:04:00\",\"say \"\"three\"\"\"\r\n"
        ), "{csv}");
        assert_eq!(srt::read(&written(&cues, "srt", times)), cues);

        let wide = |of: fn(u16) -> [u8; 2], mark: [u8; 2]| {
            let all = "字幕 a".encode_utf16().flat_map(of);
            decoded(mark.into_iter().chain(all).collect())
        };
        let said = Some("字幕 a".to_owned());
        assert_eq!(wide(u16::to_le_bytes, [0xff, 0xfe]), said);
        assert_eq!(wide(u16::to_be_bytes, [0xfe, 0xff]), said);
        assert_eq!(decoded("字幕 a".as_bytes().to_vec()), said);
        // (GBK.)
        assert_eq!(decoded(vec![0xd7, 0xd6, 0xc4, 0xbb]), None);
    }
}
