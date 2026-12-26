//! Premiere projects (`.prproj`): gzipped XML, one element per object under
//! `PremiereData`, that refer to each other by `ObjectID` / `ObjectUID`.
//! Adobe does not document it. What is here was worked out from projects After
//! Effects exports (`tests/data/make_ae_projects.jsx`) and from ones Premiere
//! saved; `docs/interop/pr-prproj.md` has it written down.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;

use bae_model::{FrameRate, Time};
use roxmltree::{Document, Node};

use crate::Error;
use crate::decibels::{decibels, to_decibels};
use crate::timeline::{
    Clip, Ease, Effect, EffectParam, FrameBlending, Interp, Key, Marker, Mask, Motion, Note, Param,
    Path, RemapKey, Sequence, Source, SourceKind, Timeline, Track, Transition, TransitionKind,
    Value,
};
use crate::transitions;

mod write;
pub use write::write;

/// Premiere counts 254016000000 ticks a second, 360 to a flick.
pub(crate) const TICKS_PER_FLICK: i64 = 360;
const TICKS_PER_SECOND: f64 = 254_016_000_000.0;

/// The most a project may unpack to. (A feature film's is a few hundred MB.)
const LARGEST: u64 = 1 << 31;

/// A gzip file, or the same XML unpacked.
pub fn is_prproj(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut head = [0; 400];
        let mut n = 0;
        let mut unpacked = flate2::read::GzDecoder::new(bytes);
        while let Ok(more @ 1..) = unpacked.read(&mut head[n..]) {
            n += more;
        }
        return find(&head[..n], b"<PremiereData");
    }
    find(&bytes[..bytes.len().min(400)], b"<PremiereData")
}

fn find(text: &[u8], what: &[u8]) -> bool {
    text.windows(what.len()).any(|w| w == what)
}

/// Reads a project's sequences and what they show.
pub fn read(bytes: &[u8]) -> Result<Timeline, Error> {
    let mut text = String::new();
    if bytes.starts_with(&[0x1f, 0x8b]) {
        flate2::read::GzDecoder::new(bytes)
            .take(LARGEST)
            .read_to_string(&mut text)
            .map_err(|e| Error::Format(format!("not a whole Premiere project: {e}")))?;
        if text.len() as u64 >= LARGEST {
            return Err(Error::Format("the project is too large".into()));
        }
    } else {
        text = std::str::from_utf8(bytes)
            .map_err(|e| Error::Format(format!("not UTF-8: {e}")))?
            .to_owned();
    }
    let xml = Document::parse(&text).map_err(|e| Error::Format(format!("not whole XML: {e}")))?;
    let root = xml.root_element();
    if root.tag_name().name() != "PremiereData" {
        return Err(Error::Format("not a Premiere project".into()));
    }
    let mut reader = Reader::new(root);
    reader.project(root);
    reader.out.turn_backwards();
    Ok(reader.out)
}

struct Reader<'a, 'x> {
    objects: HashMap<&'a str, Node<'a, 'x>>,
    /// Binary values are written once, and later only named by their hash.
    binaries: HashMap<&'a str, &'a str>,
    /// Where each master clip is: its bins.
    bins: HashMap<&'a str, Vec<String>>,
    /// Sequences by their id, as they come in the file.
    sequences: HashMap<&'a str, usize>,
    /// Media, sequences and so on by their id, as they get into `out`.
    sources: HashMap<String, usize>,
    /// Track item ids → number of their link.
    links: HashMap<&'a str, u32>,
    /// The project's, as each release writes a higher one.
    version: &'a str,
    out: Timeline,
}

fn child<'a, 'x>(n: Node<'a, 'x>, name: &str) -> Option<Node<'a, 'x>> {
    n.children().find(|c| c.tag_name().name() == name)
}

/// The child at the end of `names`.
fn at<'a, 'x>(n: Node<'a, 'x>, names: &[&str]) -> Option<Node<'a, 'x>> {
    names.iter().try_fold(n, |n, name| child(n, name))
}

fn text<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(n, name)?.text().map(str::trim)
}

fn flag(n: Node<'_, '_>, name: &str) -> bool {
    text(n, name) == Some("true")
}

fn number(n: Node<'_, '_>, name: &str) -> Option<f64> {
    text(n, name)?.parse().ok().filter(|v: &f64| v.is_finite())
}

pub(crate) fn time(ticks: &str) -> Option<Time> {
    let ticks: i64 = ticks.trim().parse().ok()?;
    let half = TICKS_PER_FLICK / 2;
    Some(Time(ticks.saturating_add(half).div_euclid(TICKS_PER_FLICK)))
}

fn time_of(n: Node<'_, '_>, name: &str) -> Option<Time> {
    time(text(n, name)?)
}

/// `FrameRate` holds a frame's length.
fn rate(n: Node<'_, '_>) -> Option<FrameRate> {
    let ticks: i64 = text(n, "FrameRate")?.parse().ok()?;
    let per_second = TICKS_PER_FLICK * Time::FLICKS_PER_SECOND;
    (ticks > 0).then(|| FrameRate::from_fps(per_second as f64 / ticks as f64))
}

/// `0,0,1920,1080`: left, top, right, bottom.
fn size(n: Node<'_, '_>) -> Option<(u32, u32)> {
    let mut v = text(n, "FrameRect")?
        .split(',')
        .map(|v| v.trim().parse::<i64>().ok());
    let [l, t, r, b] = [v.next()??, v.next()??, v.next()??, v.next()??];
    let side = |a: i64, b: i64| u32::try_from(b.checked_sub(a)?).ok().filter(|v| *v > 0);
    Some((side(l, r)?, side(t, b)?))
}

/// `768,702`: a fraction.
fn aspect(n: Node<'_, '_>) -> Option<f64> {
    let (a, b) = text(n, "PixelAspectRatio")?.split_once(',')?;
    let v = a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

impl<'a, 'x> Reader<'a, 'x> {
    fn new(root: Node<'a, 'x>) -> Self {
        let mut objects = HashMap::new();
        let mut binaries = HashMap::new();
        let mut sequences = HashMap::new();
        for n in root.children().filter(Node::is_element) {
            let id = n.attribute("ObjectID").or_else(|| n.attribute("ObjectUID"));
            let Some(id) = id else { continue };
            objects.insert(id, n);
            if n.tag_name().name() == "Sequence" {
                let next = sequences.len();
                sequences.insert(id, next);
            }
        }
        let version = root
            .children()
            .find(|n| n.has_tag_name("Project") && n.has_attribute("Version"));
        let version = version.and_then(|n| n.attribute("Version"));
        for n in root.descendants() {
            if let Some(hash) = n.attribute("BinaryHash")
                && let Some(t) = n.text().filter(|t| !t.trim().is_empty())
            {
                binaries.insert(hash, t);
            }
        }
        Reader {
            objects,
            binaries,
            bins: HashMap::new(),
            sequences,
            sources: HashMap::new(),
            links: HashMap::new(),
            version: version.unwrap_or_default(),
            out: Timeline::default(),
        }
    }

    /// The objects of the file that `of` are and are made of, word for word:
    ///
    /// ```xml
    /// <raw version="45" of="12 13">
    /// <VideoFilterComponent ObjectID="12" …>…</VideoFilterComponent> …
    /// <binary hash="…">…</binary>
    /// </raw>
    /// ```
    ///
    /// `version`: the project's; `of`: the objects it is about. Footage, sequences
    /// and items of the project they name are not in it, other than what
    /// Premiere made itself. Long values are in the file once, where they come
    /// first, and by their hash everywhere else: those are at the end.
    fn raw(&self, of: &[Node<'a, 'x>]) -> Option<String> {
        let id = |n: Node<'a, 'x>| n.attribute("ObjectID").or_else(|| n.attribute("ObjectUID"));
        let mut open: Vec<Node<'a, 'x>> = of.to_vec();
        let mut seen: HashSet<&str> = of.iter().filter_map(|n| id(*n)).collect();
        let names: Vec<&str> = of.iter().filter_map(|n| id(*n)).collect();
        if names.is_empty() {
            return None;
        }
        let mut hashes: Vec<&str> = Vec::new();
        let mut out = format!(
            "<raw version=\"{}\" of=\"{}\">\n",
            self.version,
            names.join(" ")
        );
        let mut next = 0;
        while let Some(object) = open.get(next).copied() {
            next += 1;
            out += &object.document().input_text()[object.range()];
            out.push('\n');
            for n in object.descendants().filter(Node::is_element) {
                let bare = n.text().is_none_or(|t| t.trim().is_empty());
                hashes.extend(n.attribute("BinaryHash").filter(|_| bare));
                let to = self.object(n).filter(|to| {
                    // (By their UID things of the whole project are named.)
                    n.has_attribute("ObjectRef") || to.tag_name().name() == "Media"
                });
                if let Some(to) = to
                    && id(to).is_some_and(|id| seen.insert(id))
                {
                    open.push(to);
                }
            }
        }
        hashes.sort_unstable();
        hashes.dedup();
        for hash in hashes {
            if let Some(data) = self.binaries.get(hash) {
                out += &format!("<binary hash=\"{hash}\">{}</binary>\n", data.trim());
            }
        }
        out += "</raw>\n";
        Some(out)
    }

    /// The object `n` refers to.
    fn object(&self, n: Node<'a, 'x>) -> Option<Node<'a, 'x>> {
        let id = n
            .attribute("ObjectRef")
            .or_else(|| n.attribute("ObjectURef"))?;
        self.objects.get(id).copied()
    }

    /// The object the element at the end of `names` refers to.
    fn to(&self, n: Node<'a, 'x>, names: &[&str]) -> Option<Node<'a, 'x>> {
        self.object(at(n, names)?)
    }

    /// The objects a list refers to, by `Index`.
    fn list(&self, list: Option<Node<'a, 'x>>) -> Vec<Node<'a, 'x>> {
        let mut found: Vec<(usize, Node<'a, 'x>)> = list
            .into_iter()
            .flat_map(|l| l.children().filter(Node::is_element))
            .filter_map(|n| {
                let index = n.attribute("Index")?.parse().ok()?;
                Some((index, self.object(n)?))
            })
            .collect();
        found.sort_by_key(|(i, _)| *i);
        found.into_iter().map(|(_, n)| n).collect()
    }

    fn binary(&self, n: Node<'a, 'x>) -> Option<Vec<u8>> {
        let own = n.text().filter(|t| !t.trim().is_empty());
        let named = || self.binaries.get(n.attribute("BinaryHash")?).copied();
        base64(own.or_else(named)?)
    }

    fn project(&mut self, root: Node<'a, 'x>) {
        let items = |n: Node<'a, 'x>| at(n, &["ProjectItemContainer", "Items"]);
        // The bins, from the top one down.
        let mut seen = HashSet::new();
        let mut open: Vec<(Node<'a, 'x>, Vec<String>)> = root
            .children()
            .filter(|n| n.tag_name().name() == "RootProjectItem" && n.has_attribute("ObjectUID"))
            .map(|n| (n, Vec::new()))
            .collect();
        while let Some((bin, path)) = open.pop() {
            for item in self.list(items(bin)) {
                if !seen.insert(item.id()) {
                    continue;
                }
                if let Some(clip) = child(item, "MasterClip")
                    && let Some(id) = clip.attribute("ObjectURef")
                {
                    self.bins.entry(id).or_insert_with(|| path.clone());
                }
                if items(item).is_some() {
                    let mut path = path.clone();
                    let name = at(item, &["ProjectItem", "Name"]).and_then(|n| n.text());
                    path.push(name.unwrap_or_default().to_owned());
                    open.push((item, path));
                }
            }
        }
        let sequences: Vec<_> = root
            .children()
            .filter(|n| n.tag_name().name() == "Sequence" && n.has_attribute("ObjectUID"))
            .collect();
        for n in sequences {
            let s = self.sequence(n);
            self.out.sequences.push(s);
        }
        // A sequence's own bin is its master clip's.
        for n in root
            .children()
            .filter(|n| n.tag_name().name() == "MasterClip")
        {
            let Some(bins) = n.attribute("ObjectUID").and_then(|id| self.bins.get(id)) else {
                continue;
            };
            for clip in self.list(child(n, "Clips")) {
                let source = self.to(clip, &["Clip", "Source"]);
                let sequence = source.and_then(|s| at(s, &["SequenceSource", "Sequence"]));
                let id = sequence.and_then(|s| s.attribute("ObjectURef"));
                if let Some(i) = id.and_then(|id| self.sequences.get(id))
                    && let Some(s) = self.out.sequences.get_mut(*i)
                {
                    s.bins = bins.clone();
                    let multicam = child(clip, "Clip").is_some_and(|c| flag(c, "IsMulticam"));
                    s.multicam |= multicam;
                }
            }
        }
    }

    fn sequence(&mut self, n: Node<'a, 'x>) -> Sequence {
        let property = |name: &str| {
            let p = at(n, &["Node", "Properties"])?;
            time(p.children().find(|c| c.tag_name().name() == name)?.text()?)
        };
        let mut s = Sequence {
            name: text(n, "Name").unwrap_or_default().to_owned(),
            start_timecode: property("MZ.ZeroPoint").unwrap_or(Time::ZERO),
            // (Without one it is far before the beginning.)
            mark_in: property("MZ.InPoint").filter(|t| *t >= Time::ZERO),
            mark_out: property("MZ.OutPoint").filter(|t| *t >= Time::ZERO),
            work_in: property("MZ.WorkInPoint"),
            work_out: property("MZ.WorkOutPoint"),
            ..Sequence::default()
        };
        self.links.clear();
        let links = at(n, &["PersistentGroupContainer", "LinkContainer", "Links"]);
        for (number, link) in self.list(links).into_iter().enumerate() {
            let items = at(link, &["TrackItemGroup", "TrackItems"]);
            for item in items.into_iter().flat_map(|i| i.children()) {
                if let Some(id) = item.attribute("ObjectRef") {
                    self.links.insert(id, number as u32);
                }
            }
        }
        if let Some(m) = self.to(n, &["MarkerOwner", "Markers"]) {
            s.markers = self.markers(m);
        }
        let groups: Vec<_> = child(n, "TrackGroups")
            .into_iter()
            .flat_map(|g| g.children())
            .filter_map(|g| self.to(g, &["Second"]))
            .collect();
        for group in groups {
            let tracks = self.list(at(group, &["TrackGroup", "Tracks"]));
            match group.tag_name().name() {
                "VideoTrackGroup" => {
                    s.size = size(group).unwrap_or(s.size);
                    s.pixel_aspect = aspect(group).unwrap_or(1.0);
                    let r = child(group, "TrackGroup").and_then(rate);
                    s.frame_rate = r.unwrap_or(s.frame_rate);
                    if let Some(chain) = self.to(group, &["ComponentOwner", "Components"])
                        && !self.components(chain).is_empty()
                    {
                        s.raw = self.raw(&self.components(chain));
                        s.notes.push(Note::new(
                            "effects of the sequence itself",
                            "BAE has nothing for them: not shown",
                        ));
                    }
                    s.video = tracks.into_iter().map(|t| self.track(t, false)).collect();
                }
                "AudioTrackGroup" => {
                    // The ticks a sample lasts.
                    let sample = child(group, "TrackGroup").and_then(|g| number(g, "FrameRate"));
                    s.audio_rate = sample
                        .filter(|t| *t > 0.0)
                        .map(|t| (TICKS_PER_SECOND / t).round() as u32);
                    s.audio = tracks.into_iter().map(|t| self.track(t, true)).collect();
                }
                // Captions.
                _ => {
                    s.captions = tracks.into_iter().map(|t| self.captions(t)).collect();
                    if s.captions.iter().any(|t| !t.clips.is_empty()) {
                        s.notes.push(Note::new("captions", "not shown yet"));
                    }
                }
            }
        }
        s
    }

    /// A track of captions: when each is there.
    fn captions(&self, n: Node<'a, 'x>) -> Track {
        let own = at(n, &["DataClipTrack", "ClipTrack"]).or_else(|| child(n, "ClipTrack"));
        let items = own.and_then(|c| at(c, &["ClipItems", "TrackItems"]));
        let items = items.into_iter().flat_map(|l| l.children());
        let clip = |item| {
            let n = self.object(item)?;
            let item = at(n, &["DataClipTrackItem", "ClipTrackItem"]);
            let place = child(item.or_else(|| child(n, "ClipTrackItem"))?, "TrackItem")?;
            Some(Clip {
                start: time_of(place, "Start").unwrap_or(Time::ZERO),
                end: time_of(place, "End")?,
                ..Clip::default()
            })
        };
        let mut clips: Vec<Clip> = items.filter_map(clip).collect();
        clips.sort_by_key(|c| c.start);
        let track = own.and_then(|c| child(c, "Track"));
        Track {
            name: track
                .and_then(|t| text(t, "Name"))
                .unwrap_or_default()
                .to_owned(),
            enabled: !track.is_some_and(|t| flag(t, "IsMuted")),
            locked: track.is_some_and(|t| flag(t, "IsLocked")),
            raw: self.raw(&[n]).filter(|_| !clips.is_empty()),
            clips,
            ..Track::default()
        }
    }

    fn track(&mut self, n: Node<'a, 'x>, audio: bool) -> Track {
        let clip_track = child(n, "ClipTrack");
        let own = clip_track.and_then(|c| child(c, "Track"));
        let mut track = Track {
            name: own
                .and_then(|t| text(t, "Name").or_else(|| text(t, "CustomName")))
                .unwrap_or_default()
                .to_owned(),
            enabled: !own.is_some_and(|t| flag(t, "IsMuted")),
            locked: own.is_some_and(|t| flag(t, "IsLocked")),
            sync_lock: own.and_then(|t| text(t, "IsSyncLocked")) != Some("false"),
            ..Track::default()
        };
        if audio {
            self.fader(n, &mut track);
        }
        let items = |kind: &str| {
            let list = clip_track.and_then(|c| at(c, &[kind, "TrackItems"]));
            list.into_iter().flat_map(|l| l.children())
        };
        for item in items("ClipItems") {
            let link = item
                .attribute("ObjectRef")
                .and_then(|id| self.links.get(id));
            let link = link.copied();
            if let Some(n) = self.object(item)
                && let Some(clip) = self.clip(n, audio)
            {
                track.clips.push(Clip { link, ..clip });
            }
        }
        track.clips.sort_by_key(|c| c.start);
        for item in items("TransitionItems") {
            if let Some(n) = self.object(item)
                && let Some(t) = self.transition(n)
            {
                track.transitions.push(t);
            }
        }
        track.transitions.sort_by_key(|t| t.start);
        track
    }

    /// An audio track's own volume and effects.
    fn fader(&self, n: Node<'a, 'x>, track: &mut Track) {
        let Some(chain) = self.to(n, &["AudioTrack", "ComponentOwner", "Components"]) else {
            return;
        };
        let mut unknown = Vec::new();
        for c in self.components(chain) {
            match c.tag_name().name() {
                "AudioFader" => {
                    let params = self.params(c);
                    // (Its volume is an amplitude; a clip's is one of the most
                    // it can be.)
                    let level = params.into_iter().find(|p| p.name != "Mute");
                    if let Some(p) = level.filter(|p| !p.param.is_default()) {
                        track.level = decibels(p.param, 1.0).unless(0.0);
                    }
                }
                "AudioMeter" => {}
                _ => {
                    unknown.push(c);
                    track.notes.push(Note::new(
                        component_name(c),
                        "an effect on the whole track: not heard yet",
                    ));
                }
            }
        }
        track.raw = self.raw(&unknown);
    }

    fn transition(&self, n: Node<'a, 'x>) -> Option<Transition> {
        let t = child(n, "TransitionTrackItem")?;
        let place = child(t, "TrackItem")?;
        let match_name = text(t, "MatchName").unwrap_or_default();
        let kind = match match_name {
            "AE.ADBE Cross Dissolve New" | "ADBE Cross Dissolve" | "AE.AE_Impact_Dissolve" => {
                TransitionKind::CrossDissolve
            }
            "ADBE Additive Dissolve"
            | "ADBE Film Dissolve"
            | "AE.ADBE Film Dissolve"
            | "ADBE Non-Additive Dissolve"
            | "AE.ADBE MorphCut" => TransitionKind::OtherDissolve,
            "ADBE Dip To Black" | "AE.AE_Impact_Dip_To_Black" => TransitionKind::DipToBlack,
            "ADBE Dip To White" | "AE.AE_Impact_Dip_To_White" => TransitionKind::DipToWhite,
            "Constant Gain" => TransitionKind::ConstantGain,
            "Constant Power" => TransitionKind::ConstantPower,
            "Exponential Fade" => TransitionKind::ExponentialFade,
            _ => TransitionKind::Other,
        };
        let filter = self.to(n, &["VideoFilterComponent"]);
        let mut params = filter.map_or_else(Vec::new, |f| self.params(f));
        let of = |id: u32| params.iter().find(|p| p.id == Some(id))?.param.number();
        let mut ease = (0.0, 0.0);
        if match_name == "AE.AE_Impact_Dissolve" {
            let part = |id: u32| of(id).map_or(0.0, |v| v / 100.0);
            ease = (part(16), part(17));
        }
        // Those of Premiere 26 have it among their parameters, the older ones beside
        // their name and as a part of one.
        let newer = match_name.trim_start_matches("AE.");
        let percent = if newer.starts_with("AE_Impact_") || newer.starts_with("Impact_") {
            // (Where they are not the second and the third, those are something else: a wipe's
            // angle.)
            let [start, end] = match newer {
                "AE_Impact_Light_Sweep" | "AE_Impact_PanelWipe" => [3, 4],
                _ if params.iter().any(|p| p.id == Some(8122)) => [8122, 8123],
                _ => [2, 3],
            };
            let percent = (of(start), of(end));
            params.retain(|p| p.id != Some(start) && p.id != Some(end));
            percent
        } else {
            let of = |name: &str| number(t, name).map(|v| v * 100.0);
            (of("StartPercent"), of("EndPercent"))
        };
        let mut made = Transition {
            start: time_of(place, "Start").unwrap_or(Time::ZERO),
            end: time_of(place, "End")?,
            kind,
            name: text(t, "DisplayName").unwrap_or(match_name).to_owned(),
            outgoing: flag(t, "HasOutgoingClip"),
            incoming: flag(t, "HasIncomingClip"),
            ease,
            percent: (percent.0.unwrap_or(0.0), percent.1.unwrap_or(100.0)),
            reverse: flag(t, "Reverse"),
            direction: number(t, "Direction").map_or(0, |v| v as u32),
            border: number(t, "BorderWidth").unwrap_or(0.0),
            match_name: match_name.to_owned(),
            params,
            raw: None,
        };
        let all = match transitions::known(match_name) {
            Some(known) => known.not_drawn(&made).is_empty(),
            None => !matches!(kind, TransitionKind::OtherDissolve | TransitionKind::Other),
        };
        if !all {
            made.raw = self.raw(&[n]);
        }
        Some(made)
    }

    fn clip(&mut self, n: Node<'a, 'x>, audio: bool) -> Option<Clip> {
        let item = child(n, "ClipTrackItem")?;
        let place = child(item, "TrackItem")?;
        let start = time_of(place, "Start").unwrap_or(Time::ZERO);
        let end = time_of(place, "End")?;
        if end <= start {
            return None;
        }
        let sub = self.to(item, &["SubClip"]);
        let shown = sub.and_then(|s| self.to(s, &["Clip"]));
        let clip = shown.and_then(|c| child(c, "Clip"));
        let speed = clip
            .and_then(|c| number(c, "PlaybackSpeed"))
            .filter(|s| *s > 0.0)
            .unwrap_or(1.0);
        let source_in = clip.and_then(|c| time_of(c, "InPoint")).unwrap_or_default();
        let long = Time(((end - start).0 as f64 * speed).round() as i64);
        let mut out = Clip {
            name: sub
                .and_then(|s| text(s, "Name"))
                .unwrap_or_default()
                .to_owned(),
            start,
            end,
            source_in,
            source_out: clip
                .and_then(|c| time_of(c, "OutPoint"))
                .unwrap_or(source_in + long),
            speed,
            reverse: clip.is_some_and(|c| flag(c, "PlayBackwards")),
            enabled: !flag(item, "IsMuted"),
            ..Clip::default()
        };
        if let Some(clip) = clip {
            if let Some(source) = self.to(clip, &["Source"]) {
                let master = sub.and_then(|s| child(s, "MasterClip"));
                let master = master.and_then(|m| m.attribute("ObjectURef"));
                out.source = self.source(source, master);
            }
            if let Some(m) = self.to(clip, &["MarkerOwner", "Markers"]) {
                out.markers = self.markers(m);
            }
            if flag(clip, "IsMulticam") {
                out.camera = text(clip, "SelectedTrackIndex").and_then(|i| i.parse().ok());
            }
            if let Some(remap) = self.to(clip, &["TimeRemapping"])
                && let Some(keys) = self.to(remap, &["Keyframes"])
            {
                out.remap = remap_keys(text(keys, "Keyframes").unwrap_or_default());
            }
        }
        if let Some(shown) = shown {
            out.frame_blending = match text(shown, "TimeInterpolationType") {
                Some("1") => FrameBlending::Blend,
                Some("2") => FrameBlending::OpticalFlow,
                _ => FrameBlending::Off,
            };
            out.scale_to_frame = text(shown, "ScaleToFramePolicy").is_some_and(|p| p != "0");
            if flag(shown, "AdjustmentLayer") {
                self.adjustment(&out);
            }
        }
        if let Some(chain) = self.to(item, &["ComponentOwner", "Components"]) {
            if audio {
                self.sound(chain, &mut out);
            } else {
                self.picture(chain, &mut out);
            }
        }
        if let Some(shown) = shown.filter(|_| audio) {
            out.gain = number(shown, "Gain").map_or(0.0, to_decibels);
            out.channels = self.channels(shown);
        }
        Some(out)
    }

    /// Which channels of its source a sound clip plays.
    fn channels(&self, n: Node<'a, 'x>) -> Vec<u32> {
        let items = self.list(child(n, "SecondaryContents"));
        // (One that is not there has the largest number there is.)
        let number = |n| text(n, "ChannelIndex")?.parse().ok();
        items.into_iter().filter_map(number).collect()
    }

    /// The clip shows an adjustment layer: its source is one.
    fn adjustment(&mut self, clip: &Clip) {
        if let Some(s) = clip.source.and_then(|i| self.out.sources.get_mut(i)) {
            s.kind = SourceKind::Adjustment;
        }
    }

    /// The components of a chain.
    fn components(&self, chain: Node<'a, 'x>) -> Vec<Node<'a, 'x>> {
        self.list(at(chain, &["ComponentChain", "Components"]))
    }

    /// Motion, Opacity and the effects of a picture clip.
    fn picture(&self, chain: Node<'a, 'x>, clip: &mut Clip) {
        // The last one of the chain applies first.
        for c in self.components(chain).into_iter().rev() {
            let match_name = text(c, "MatchName").unwrap_or_default();
            let intrinsic = component(c).is_some_and(|c| flag(c, "Intrinsic"));
            match match_name {
                "AE.ADBE Motion" if intrinsic => clip.motion = motion(self.params(c)),
                "AE.ADBE Opacity" if intrinsic => {
                    for p in self.params(c) {
                        match p.id.unwrap_or(p.index as u32 + 1) {
                            1 => clip.opacity = p.param.unless(100.0),
                            2 => {
                                let mode = p.param.value.and_then(|v| v.number());
                                clip.blend_mode = mode.and_then(blend_mode).unwrap_or_default();
                            }
                            _ => {}
                        }
                    }
                    clip.masks = self.masks(c);
                }
                _ => clip.effects.push(self.effect(c, match_name)),
            }
        }
    }

    fn effect(&self, c: Node<'a, 'x>, match_name: &str) -> Effect {
        Effect {
            match_name: match_name.to_owned(),
            name: component_name(c),
            enabled: !component(c).is_some_and(|c| flag(c, "Bypass")),
            params: self.params(c),
            masks: self.masks(c),
            raw: if self.understood(c) {
                None
            } else {
                self.raw(&[c])
            },
        }
    }

    /// All an effect has is among what [`Self::params`] reads, and it is one of
    /// After Effects': its masks are not, nor the data some keep.
    fn understood(&self, c: Node<'a, 'x>) -> bool {
        let known = text(c, "MatchName").is_some_and(|n| n.starts_with("AE."));
        let params = component(c).and_then(|c| child(c, "Params"));
        known
            && self.list(child(c, "SubComponents")).is_empty()
            && self.list(params).iter().all(|p| {
                p.tag_name().name() != "ArbVideoComponentParam" || !self.param(*p).is_default()
            })
    }

    fn masks(&self, c: Node<'a, 'x>) -> Vec<Mask> {
        let mut out = Vec::new();
        for m in self.list(child(c, "SubComponents")) {
            let mut mask = Mask {
                name: component(m)
                    .and_then(|c| text(c, "InstanceName"))
                    .unwrap_or_default()
                    .to_owned(),
                ..Mask::default()
            };
            let newer = text(m, "MatchName") == Some("AE.ADBE AEMask2");
            let params = self.params(m);
            let moved = newer.then(|| moved_mask(&params)).flatten();
            for p in params {
                let on = p.param.value.as_ref().and_then(Value::number) == Some(1.0);
                match (p.id, newer) {
                    (Some(7), true) | (Some(6), false) => mask.path = p.param,
                    (Some(14), true) | (Some(7), false) => mask.feather = p.param,
                    (Some(15), true) | (Some(8), false) => mask.opacity = p.param.unless(100.0),
                    (Some(16), true) | (Some(9), false) => mask.expansion = p.param,
                    (Some(17), true) | (Some(10), false) => mask.inverted = on,
                    _ => {}
                }
            }
            if let Some(to) = moved {
                mask.path = mask.path.map(1.0, |v| match v {
                    Value::Path(p) => Value::Path(to.path(p)),
                    v => v.clone(),
                });
            }
            out.push(mask);
        }
        out
    }

    /// Volume, Channel Volume and the effects of a sound clip.
    fn sound(&self, chain: Node<'a, 'x>, clip: &mut Clip) {
        for c in self.components(chain).into_iter().rev() {
            let name = text(c, "FilterMatchName").unwrap_or_default();
            let params = self.params(c);
            let level = |i: usize| {
                let p = params.iter().filter(|p| p.index > 0).nth(i)?;
                let p = Some(p.param.clone()).filter(|p| !p.is_default())?;
                Some(decibels(p, MOST).unless(0.0))
            };
            if name.starts_with("Internal Volume") {
                clip.level = level(0).unwrap_or_default();
            } else if name.starts_with("Internal Channel Volume") {
                let left = level(0).unwrap_or_default();
                let mono = params.len() < 3;
                let right = if mono { Some(left.clone()) } else { level(1) };
                clip.channel_levels = [left, right.unwrap_or_default()];
            } else {
                clip.effects.push(Effect {
                    match_name: name.to_owned(),
                    name: component_name(c),
                    enabled: !component(c).is_some_and(|c| flag(c, "Bypass")),
                    params,
                    masks: Vec::new(),
                    raw: self.raw(&[c]),
                });
            }
        }
    }

    fn params(&self, c: Node<'a, 'x>) -> Vec<EffectParam> {
        let Some(list) = component(c).and_then(|c| child(c, "Params")) else {
            return Vec::new();
        };
        self.list(Some(list))
            .into_iter()
            .enumerate()
            .map(|(index, p)| EffectParam {
                index,
                id: text(p, "ParameterID").and_then(|i| i.parse().ok()),
                name: text(p, "Name").unwrap_or_default().to_owned(),
                param: self.param(p),
            })
            .collect()
    }

    fn param(&self, n: Node<'a, 'x>) -> Param {
        let class = n.attribute("ClassID").unwrap_or_default();
        match n.tag_name().name() {
            "PointComponentParam" => keyed(n, point_key),
            "ArbVideoComponentParam" => {
                let value = child(n, "StartKeyframeValue").and_then(|n| self.binary(n));
                // `time,base64;`
                let keys = text(n, "Keyframes").unwrap_or_default().split(';');
                let keys = keys.filter_map(|k| {
                    let (at, data) = k.split_once(',')?;
                    let shape = path(&base64(data)?)?;
                    Some(Key::linear(time(at)?, Value::Path(shape)))
                });
                Param {
                    value: value.and_then(|v| path(&v)).map(Value::Path),
                    keys: keys.collect(),
                }
            }
            _ => keyed(n, |f| number_key(f, class)),
        }
    }

    fn markers(&self, n: Node<'a, 'x>) -> Vec<Marker> {
        let list = child(n, "Markers");
        let mut out: Vec<Marker> = list
            .into_iter()
            .flat_map(|l| l.children())
            .filter_map(|m| marker(text(self.to(m, &["Second"])?, "DVAMarker")?))
            .collect();
        out.sort_by_key(|m| m.time);
        out
    }

    /// What a clip shows, into the list of sources.
    fn source(&mut self, n: Node<'a, 'x>, master: Option<&'a str>) -> Option<usize> {
        let master_clip = master.and_then(|m| self.objects.get(m)).copied();
        let bins = master.and_then(|m| self.bins.get(m)).cloned();
        let name = master_clip
            .and_then(|m| text(m, "Name"))
            .unwrap_or_default();
        let base = Source {
            name: name.to_owned(),
            bins: bins.unwrap_or_default(),
            ..Source::default()
        };
        if let Some(s) = at(n, &["SequenceSource", "Sequence"]) {
            let id = s.attribute("ObjectURef")?;
            let kind = SourceKind::Sequence(*self.sequences.get(id)?);
            return Some(self.keep(id, || Source {
                kind,
                has_video: true,
                has_audio: true,
                ..base
            }));
        }
        let reference = at(n, &["MediaSource", "Media"])?;
        let id = reference.attribute("ObjectURef")?;
        let media = self.object(reference)?;
        let duration = time_of(n, "OriginalDuration");
        // One file can be in the project twice, and be interpreted in two ways.
        let key = format!("{id} {}", master.unwrap_or_default());
        if let Some(i) = self.sources.get(&key) {
            return Some(*i);
        }
        let mut made = self.media(media, base, duration);
        if matches!(made.kind, SourceKind::Generated(_)) {
            made.raw = self.raw(&[n]);
        }
        Some(self.keep(&key, || made))
    }

    fn keep(&mut self, key: &str, make: impl FnOnce() -> Source) -> usize {
        if let Some(i) = self.sources.get(key) {
            return *i;
        }
        let i = self.out.sources.len();
        self.out.sources.push(make());
        self.sources.insert(key.to_owned(), i);
        i
    }

    fn media(&self, n: Node<'a, 'x>, mut out: Source, duration: Option<Time>) -> Source {
        let picture = self.to(n, &["VideoStream"]);
        let sound = self.to(n, &["AudioStream"]);
        let title = text(n, "Title").unwrap_or_default();
        if out.name.is_empty() {
            out.name = title.to_owned();
        }
        out.has_video = picture.is_some();
        out.has_audio = sound.is_some();
        let endless = flag(n, "Infinite");
        let own = picture.or(sound).and_then(|s| time_of(s, "Duration"));
        out.duration = own.or(duration).filter(|_| !endless);
        if flag(n, "UseAlternateStart") {
            out.start_timecode = time_of(n, "AlternateStart").unwrap_or(Time::ZERO);
        }
        let mut still = false;
        if let Some(p) = picture {
            out.size = size(p);
            out.pixel_aspect = aspect(p);
            out.frame_rate = rate(p);
            still = flag(p, "IsStill");
            // 3: the file has none.
            out.alpha = match text(p, "AlphaType") {
                _ if flag(p, "IgnoreAlpha") => Some(false),
                Some("3") => Some(false),
                Some("1" | "2") => Some(true),
                _ => None,
            };
        }
        if still || endless {
            out.kind = SourceKind::Still;
        }
        let relative = text(n, "RelativePath").filter(|p| !p.is_empty());
        let places = ["FilePath", "ActualMediaFilePath"].map(|p| text(n, p));
        let mut places = places.into_iter().flatten().filter(|p| !p.is_empty());
        let path = places.next().or(relative).unwrap_or_default();
        // What Premiere makes itself has a four letter code for a path.
        if let Ok(code) = path.parse::<u32>() {
            out.kind = match &code.to_be_bytes() {
                b"COLR" => {
                    let prefs = child(n, "ImporterPrefs").and_then(|p| self.binary(p));
                    let c = prefs.filter(|p| p.len() >= 3).unwrap_or(vec![0; 3]);
                    out.alpha = Some(false);
                    SourceKind::Color([0, 1, 2].map(|i| f64::from(c[i]) / 255.0))
                }
                b"BLCK" => {
                    out.alpha = Some(false);
                    SourceKind::Color([0.0; 3])
                }
                b"TRSP" | b"TRNV" | b"TRAV" => SourceKind::Transparent,
                _ => SourceKind::Generated(title.to_owned()),
            };
            return out;
        }
        out.path = Some(path.to_owned()).filter(|p| !p.is_empty());
        out.relative = relative.map(str::to_owned);
        let ext = path.rsplit('.').next().unwrap_or_default();
        if ext.eq_ignore_ascii_case("aep") || ext.eq_ignore_ascii_case("aepx") {
            let prefs = child(n, "ImporterPrefs").and_then(|p| self.binary(p));
            let comp = title.rsplit_once('/').map_or(title, |(comp, _)| comp);
            out.kind = SourceKind::AeComp {
                comp: comp.to_owned(),
                id: prefs.and_then(|p| comp_id(&p)).unwrap_or(0),
            };
        } else if out.path.is_none() {
            out.kind = SourceKind::Generated(title.to_owned());
        } else if ext.eq_ignore_ascii_case("prgraphic") || ext.eq_ignore_ascii_case("mogrt") {
            out.kind = SourceKind::Generated(out.name.clone());
        }
        out
    }
}

/// Dynamic Link names the comp by its item id, in the first part of a GUID
/// written as text (UTF-16).
fn comp_id(prefs: &[u8]) -> Option<u32> {
    let digits: String = prefs
        .iter()
        .step_by(2)
        .map(|c| char::from(*c))
        .take(8)
        .collect();
    u32::from_str_radix(&digits, 16).ok().filter(|id| *id > 0)
}

/// The `Component` of an effect (a sound's is one level down).
fn component<'a, 'x>(n: Node<'a, 'x>) -> Option<Node<'a, 'x>> {
    child(n, "Component").or_else(|| at(n, &["AudioComponent", "Component"]))
}

fn component_name(n: Node<'_, '_>) -> String {
    let shown = component(n).and_then(|c| text(c, "DisplayName"));
    let known = || text(n, "MatchName").or_else(|| text(n, "FilterMatchName"));
    shown
        .or_else(known)
        .unwrap_or_else(|| n.tag_name().name())
        .to_owned()
}

fn motion(params: Vec<EffectParam>) -> Motion {
    let mut m = Motion::default();
    let mut uniform = true;
    let mut width = Param::default();
    let centered = |p: Param| {
        let center = |v: &Value| {
            let p = v.point();
            p.is_some_and(|p| (p[0] - 0.5).abs() + (p[1] - 0.5).abs() < 1e-9)
        };
        let still = p.keys.is_empty() && p.value.as_ref().is_none_or(center);
        if still { Param::default() } else { p }
    };
    for p in params {
        let v = p.param;
        match p.id.unwrap_or(p.index as u32 + 1) {
            1 => m.position = centered(v),
            2 => m.scale = v,
            3 => width = v,
            4 => uniform = v.value.and_then(|v| v.number()) != Some(0.0),
            5 => m.rotation = v.unless(0.0),
            6 => m.anchor = centered(v),
            7 => m.anti_flicker = v.unless(0.0),
            i @ 8..=11 => m.crop[i as usize - 8] = v.unless(0.0),
            _ => {}
        }
    }
    if uniform {
        m.scale = m.scale.unless(100.0);
    } else {
        m.scale_width = Some(width);
    }
    m
}

/// A parameter's value and keys: `time,value,…` and the keys the same, `;`
/// after each.
fn keyed(n: Node<'_, '_>, key: impl Fn(&str) -> Option<Key>) -> Param {
    let value = text(n, "StartKeyframe").and_then(&key).map(|k| k.value);
    let keys = text(n, "Keyframes").unwrap_or_default();
    let keys: Vec<Key> = keys.split(';').filter_map(key).collect();
    Param {
        value: keys.first().map(|k| k.value.clone()).or(value),
        keys: settled(keys),
    }
}

/// One type is written for both sides of a key: which one the side before it
/// has shows in how fast it arrives.
fn settled(mut keys: Vec<Key>) -> Vec<Key> {
    for i in 1..keys.len() {
        let (before, k) = (&keys[i - 1], &keys[i]);
        if k.interp_out != Interp::Hold {
            continue;
        }
        let seconds = (k.time - before.time).as_seconds();
        let even = match (before.value.number(), k.value.number()) {
            (Some(a), Some(b)) => (b - a) / seconds,
            _ => continue,
        };
        let sixth = (k.ease_in.influence - 1.0 / 6.0).abs() < 1e-3;
        if !(sixth && (k.ease_in.speed - even).abs() < 1e-3 * even.abs().max(1.0)) {
            keys[i].interp_in = Interp::Bezier;
        }
    }
    keys
}

/// `time,value,type,?,speed in,influence in,speed out,influence out`.
fn number_key(text: &str, class: &str) -> Option<Key> {
    let mut fields = text.split(',').map(str::trim);
    let at = time(fields.next()?)?;
    let value = fields.next()?;
    let value = match value {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => match class {
            CHOICE => Value::Choice(value.parse().ok()?),
            COLOR => Value::Color(color(value.parse().ok()?)),
            _ => Value::Number(value.parse().ok().filter(|v: &f64| v.is_finite())?),
        },
    };
    Some(eased(at, value, &mut fields))
}

/// The class ids of the parameters whose values would read as numbers.
/// A clip's volume of 1 is the most Premiere goes to, +15 dB.
const MOST: f64 = 5.623_413_251_903_491;

const CHOICE: &str = "6e02e8bb-2569-46b2-8ab1-4ab11c43e9c8";
const COLOR: &str = "0fde4e9f-f895-4ba3-b0fe-9a6feafda583";

/// Alpha, red, green, blue, 16 bits each; a channel at its most is 0xff00.
fn color(v: u64) -> [f64; 4] {
    let channel = |shift: u32| f64::from((v >> shift & 0xffff) as u16) / 65280.0;
    [channel(32), channel(16), channel(0), channel(48)].map(|c| c.min(1.0))
}

fn eased<'t>(time: Time, value: Value, fields: &mut impl Iterator<Item = &'t str>) -> Key {
    let mut next = || {
        let v = fields.next().and_then(|f| f.parse::<f64>().ok());
        v.filter(|v| v.is_finite()).unwrap_or(0.0)
    };
    let interp = match next() as i64 {
        0 => Interp::Linear,
        4 => Interp::Hold,
        _ => Interp::Bezier,
    };
    let _ = next();
    let mut ease = || Ease {
        speed: next(),
        influence: next().clamp(0.0, 1.0),
    };
    Key {
        time,
        value,
        interp_in: match interp {
            Interp::Bezier => Interp::Bezier,
            _ => Interp::Linear,
        },
        interp_out: interp,
        ease_in: ease(),
        ease_out: ease(),
        spatial_in: [0.0; 2],
        spatial_out: [0.0; 2],
        added: false,
    }
}

/// As [`number_key`] with `x:y` for a value, then two more types and the
/// tangents of its path.
fn point_key(text: &str) -> Option<Key> {
    let mut fields = text.split(',').map(str::trim);
    let at = time(fields.next()?)?;
    let (x, y) = fields.next()?.split_once(':')?;
    let coordinate = |v: &str| v.parse().ok().filter(|v: &f64| v.is_finite());
    let value = Value::Point([coordinate(x)?, coordinate(y)?]);
    let mut key = eased(at, value, &mut fields);
    let mut rest = fields.skip(2).map(|f| coordinate(f).unwrap_or(0.0));
    let mut pair = || [rest.next().unwrap_or(0.0), rest.next().unwrap_or(0.0)];
    key.spatial_in = pair();
    key.spatial_out = pair();
    Some(key)
}

/// `time,source seconds,type,…`; 7 starts a change of speed that 8 ends.
fn remap_keys(text: &str) -> Vec<RemapKey> {
    let key = |k: &str| {
        let mut f = k.split(',').map(str::trim);
        let at = time(f.next()?)?;
        let source: f64 = f.next()?.parse().ok()?;
        Some(RemapKey {
            time: at,
            source: Time::from_seconds(Some(source).filter(|s| s.is_finite())?),
            ramp: f.next() == Some("7"),
        })
    };
    text.split(';').filter_map(key).collect()
}

/// Opacity's Blend Mode menu, in Premiere's order.
const BLEND_MODES: [&str; 27] = [
    "color",
    "color_burn",
    "color_dodge",
    "darken",
    "darker_color",
    "difference",
    "dissolve",
    "exclusion",
    "hard_light",
    "hard_mix",
    "hue",
    "lighten",
    "lighter_color",
    "linear_burn",
    "linear_dodge",
    "linear_light",
    "luminosity",
    "multiply",
    "",
    "overlay",
    "pin_light",
    "saturation",
    "screen",
    "soft_light",
    "vivid_light",
    "subtract",
    "divide",
];

/// BAE's modes that have an entry there: Add is its Linear Dodge (Add).
pub const MODES: &[&str] = &{
    let mut all = ["add"; BLEND_MODES.len() + 1];
    let mut i = 0;
    while i < BLEND_MODES.len() {
        all[i] = BLEND_MODES[i];
        i += 1;
    }
    all
};

fn blend_mode(entry: f64) -> Option<&'static str> {
    BLEND_MODES.get(entry as usize).copied()
}

/// A mask's path: a version, how many paths, five bytes, 2, the number of
/// vertices, and each as a type and three points (vertex, in, out) in
/// fractions of the picture, then whether it is closed.
fn path(bytes: &[u8]) -> Option<Path> {
    let word = |i: usize| -> Option<[u8; 4]> { bytes.get(i..i + 4)?.try_into().ok() };
    if u32::from_le_bytes(word(4)?) == 0 {
        return None;
    }
    let count = u32::from_le_bytes(word(17)?) as usize;
    let first = 21;
    const VERTEX: usize = 28;
    if count > bytes.len() / VERTEX {
        return None;
    }
    let mut points = Vec::with_capacity(count);
    for v in 0..count {
        let at = first + v * VERTEX + 4;
        let mut c = [0.0; 6];
        for (i, c) in c.iter_mut().enumerate() {
            *c = f64::from(f32::from_le_bytes(word(at + i * 4)?));
        }
        let [x, y, ix, iy, ox, oy] = c;
        points.push([[x, y], [ix - x, iy - y], [ox - x, oy - y]]);
    }
    let closed = bytes.get(first + count * VERTEX).is_none_or(|c| *c != 0);
    Some(Path { closed, points })
}

/// Where a mask was moved, scaled and turned to about its anchor point.
struct Moved {
    anchor: [f64; 2],
    position: [f64; 2],
    scale: [f64; 2],
    turn: f64,
}

/// (Its keys, a tracked mask's, are not followed: the first one counts.)
fn moved_mask(params: &[EffectParam]) -> Option<Moved> {
    let value = |id: u32| {
        params
            .iter()
            .find(|p| p.id == Some(id))?
            .param
            .value
            .as_ref()
    };
    let number = |id: u32, usual: f64| value(id).and_then(Value::number).unwrap_or(usual);
    let (position, anchor) = (value(9)?.point()?, value(10)?.point()?);
    let high = number(26, 100.0) / 100.0;
    let uniform = number(28, 0.0) == 1.0;
    let wide = if uniform {
        high
    } else {
        number(27, 100.0) / 100.0
    };
    let m = Moved {
        anchor,
        position,
        scale: [wide, high],
        turn: number(12, 0.0).to_radians(),
    };
    let still = m.anchor == m.position && m.scale == [1.0; 2] && m.turn == 0.0;
    (!still).then_some(m)
}

impl Moved {
    fn path(&self, p: &Path) -> Path {
        // (Turned as if the picture were square: its size is not known here.)
        let (sin, cos) = self.turn.sin_cos();
        let turned = |[x, y]: [f64; 2]| {
            let (x, y) = (x * self.scale[0], y * self.scale[1]);
            [x * cos - y * sin, x * sin + y * cos]
        };
        let point = |[v, i, o]: &[[f64; 2]; 3]| {
            let at = turned([v[0] - self.anchor[0], v[1] - self.anchor[1]]);
            let v = [at[0] + self.position[0], at[1] + self.position[1]];
            [v, turned(*i), turned(*o)]
        };
        Path {
            closed: p.closed,
            points: p.points.iter().map(point).collect(),
        }
    }
}

/// `{"DVAMarker":{…}}`.
fn marker(json: &str) -> Option<Marker> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let m = v.get("DVAMarker")?;
    let ticks = |name: &str| {
        let t = m.get(name)?.get("ticks")?;
        let t = t.as_i64().or_else(|| t.as_str()?.parse().ok())?;
        Some(Time(t / TICKS_PER_FLICK))
    };
    let text = |name: &str| {
        let t = m.get(name).and_then(|t| t.as_str());
        t.unwrap_or_default().to_owned()
    };
    // `{"color":4281740498}`: alpha, blue, green, red.
    let cue = m.get("mCuePointList").and_then(|l| l.as_array());
    let color = cue.into_iter().flatten().find_map(|c| {
        let c: serde_json::Value = serde_json::from_str(c.get("mValue")?.as_str()?).ok()?;
        let [_, b, g, r] = u32::try_from(c.get("color")?.as_u64()?).ok()?.to_be_bytes();
        Some([r, g, b])
    });
    Some(Marker {
        time: ticks("mStartTime").unwrap_or(Time::ZERO),
        duration: ticks("mDuration").unwrap_or(Time::ZERO),
        name: text("mName"),
        comment: text("mComment"),
        chapter: m.get("mType").and_then(|t| t.as_str()) == Some("Chapter"),
        url: text("mLocation"),
        color,
    })
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut held) = (0u32, 0);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        bits = bits << 6 | u32::from(v);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    Some(out)
}
