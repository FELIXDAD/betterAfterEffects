//! Small Premiere projects, written the way Premiere does: an element for
//! each object, that refer to each other by number.

#![allow(dead_code)]

use std::fmt::Write as _;
use std::sync::Arc;

use bae_interop_ae::{ImportOptions, ImportReport};
use bae_interop_edit::{Choice, plan, read_bytes};
use bae_model::{AuthorId, Op, PrimPath, PrimTree, Stage, Time};

pub fn seconds(s: f64) -> Time {
    Time::from_seconds(s)
}

const TICKS: f64 = 254_016_000_000.0;

fn ticks(seconds: f64) -> i64 {
    (seconds * TICKS).round() as i64
}

/// A clip or a transition of a track.
#[derive(Clone, Default)]
pub struct Item {
    source: usize,
    start: f64,
    end: f64,
    from: f64,
    speed: f64,
    settings: String,
    shown: String,
    item: String,
    remap: Vec<(f64, f64, u8)>,
    components: Vec<String>,
    masks: Vec<(usize, String)>,
    transition: Option<(String, String, bool, bool)>,
}

impl Item {
    /// What it shows, its start and end, and the source's time at its start.
    pub fn clip(source: usize, start: f64, end: f64, from: f64) -> Self {
        Item {
            source,
            start,
            end,
            from,
            speed: 1.0,
            ..Item::default()
        }
    }

    pub fn transition(
        match_name: &str,
        name: &str,
        start: f64,
        end: f64,
        outgoing: bool,
        incoming: bool,
    ) -> Self {
        Item {
            start,
            end,
            transition: Some((match_name.into(), name.into(), outgoing, incoming)),
            ..Item::default()
        }
    }

    pub fn speed(mut self, speed: f64) -> Self {
        self.speed = speed;
        self
    }

    pub fn reversed(self) -> Self {
        self.setting("<PlayBackwards>true</PlayBackwards>")
    }

    /// Clip time, source seconds, Premiere's type of key.
    pub fn remap(mut self, keys: &[(f64, f64, u8)]) -> Self {
        self.remap = keys.to_vec();
        self
    }

    /// An element of the clip.
    pub fn setting(mut self, xml: &str) -> Self {
        self.settings.push_str(xml);
        self
    }

    /// An element next to the clip.
    pub fn shown(mut self, xml: &str) -> Self {
        self.shown.push_str(xml);
        self
    }

    pub fn scaled_to_frame(self) -> Self {
        self.shown("<ScaleToFramePolicy>1</ScaleToFramePolicy>")
    }

    pub fn muted(mut self) -> Self {
        self.item.push_str("<IsMuted>true</IsMuted>");
        self
    }

    /// Motion or Opacity (`AE.ADBE Motion`): the number of each parameter,
    /// its element and what is in it.
    pub fn intrinsic(self, match_name: &str, params: &[(u32, &str, &str)]) -> Self {
        self.component(match_name, params, "<Intrinsic>true</Intrinsic>")
    }

    pub fn effect(self, match_name: &str, params: &[(u32, &str, &str)]) -> Self {
        self.component(match_name, params, "<DisplayName>An Effect</DisplayName>")
    }

    /// A mask of the last component.
    pub fn mask(mut self, params: &[(u32, &str, &str)]) -> Self {
        let mut c = String::from("AE.ADBE AEMask2\n<InstanceName>01</InstanceName>");
        for (id, element, xml) in params {
            write!(c, "\n{id}\t{element}\t{xml}").unwrap();
        }
        self.masks.push((self.components.len() - 1, c));
        self
    }

    fn component(mut self, match_name: &str, params: &[(u32, &str, &str)], more: &str) -> Self {
        let mut c = format!("{match_name}\n{more}");
        for (id, element, xml) in params {
            write!(c, "\n{id}\t{element}\t{xml}").unwrap();
        }
        self.components.push(c);
        self
    }
}

/// A number parameter: its value, or its keys as Premiere writes them.
pub fn number(value: f64) -> String {
    format!("<StartKeyframe>-91445760000000000,{value},0,0,0,0,0,0</StartKeyframe>")
}

/// Linear keys: seconds and values.
pub fn linear(keys: &[(f64, f64)]) -> String {
    let mut out = String::from("<Keyframes>");
    for (i, (t, v)) in keys.iter().enumerate() {
        let speed = |a: Option<&(f64, f64)>, b: Option<&(f64, f64)>| match (a, b) {
            (Some(a), Some(b)) => (b.1 - a.1) / (b.0 - a.0),
            _ => 0.0,
        };
        let before = speed(i.checked_sub(1).and_then(|i| keys.get(i)), keys.get(i));
        let after = speed(keys.get(i), keys.get(i + 1));
        let sixth = 1.0 / 6.0;
        write!(
            out,
            "{},{v},0,0,{before},{sixth},{after},{sixth};",
            ticks(*t)
        )
        .unwrap();
    }
    out + "</Keyframes>"
}

/// A mask's path as Premiere writes it, corners only.
pub fn mask_path(points: &[[f32; 2]]) -> String {
    let mut b = vec![2, 0, 0, 0, 1, 0, 0, 0, 0x56, 0x79, 0, 0, 0, 2, 0, 0, 0];
    b.extend((points.len() as u32).to_le_bytes());
    for p in points {
        b.extend(0u32.to_le_bytes());
        for v in [p, p, p].into_iter().flatten() {
            b.extend(v.to_le_bytes());
        }
    }
    b.push(1);
    base64(&b)
}

pub struct Project {
    objects: String,
    next: usize,
    /// The sources' ids, whether each is a sequence, and what they are.
    sources: Vec<(String, &'static str)>,
    video: Vec<String>,
    audio: Vec<String>,
    pub sequence_settings: String,
}

const SEQUENCE: &str = "11111111-1111-1111-1111-111111111111";

/// A project of one sequence, 1920 × 1080 at 30 frames a second.
pub fn project(make: impl FnOnce(&mut Project)) -> String {
    let mut p = Project {
        objects: String::new(),
        next: 100,
        sources: Vec::new(),
        video: Vec::new(),
        audio: Vec::new(),
        sequence_settings: String::new(),
    };
    make(&mut p);
    let list = |tracks: &[String]| {
        let mut out = String::new();
        for (i, id) in tracks.iter().enumerate() {
            write!(out, "<Track Index=\"{i}\" ObjectURef=\"{id}\"/>").unwrap();
        }
        out
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n<PremiereData Version=\"3\">\n\
         <Project ObjectRef=\"1\"/>\n\
         <Sequence ObjectUID=\"{SEQUENCE}\" Version=\"12\"><Name>Edit</Name>{}\
         <TrackGroups Version=\"1\">\
         <TrackGroup Version=\"1\" Index=\"0\"><Second ObjectRef=\"2\"/></TrackGroup>\
         <TrackGroup Version=\"1\" Index=\"1\"><Second ObjectRef=\"3\"/></TrackGroup>\
         </TrackGroups></Sequence>\n\
         <VideoTrackGroup ObjectID=\"2\"><TrackGroup><Tracks>{}</Tracks>\
         <FrameRate>8467200000</FrameRate></TrackGroup>\
         <FrameRect>0,0,1920,1080</FrameRect></VideoTrackGroup>\n\
         <AudioTrackGroup ObjectID=\"3\"><TrackGroup><Tracks>{}</Tracks>\
         <FrameRate>5292000</FrameRate></TrackGroup></AudioTrackGroup>\n{}</PremiereData>",
        p.sequence_settings,
        list(&p.video),
        list(&p.audio),
        p.objects
    )
}

impl Project {
    fn id(&mut self) -> usize {
        self.next += 1;
        self.next
    }

    /// Footage, 1920 × 1080 at 30 frames a second without transparency.
    pub fn media(&mut self, name: &str, seconds: f64) -> usize {
        self.media_of(
            name,
            &format!("/footage/{name}"),
            (1920, 1080),
            Some(seconds),
            "",
        )
    }

    /// Footage of another size, or (no `seconds`) a still.
    pub fn media_of(
        &mut self,
        name: &str,
        path: &str,
        (w, h): (u32, u32),
        seconds: Option<f64>,
        more: &str,
    ) -> usize {
        let (stream, sound, source) = (self.id(), self.id(), self.id());
        let still = if seconds.is_none() {
            "<IsStill>true</IsStill>"
        } else {
            "<AlphaType>3</AlphaType>"
        };
        let endless = if seconds.is_none() {
            "<Infinite>true</Infinite>"
        } else {
            ""
        };
        let long = ticks(seconds.unwrap_or(43200.0));
        write!(
            self.objects,
            "<VideoStream ObjectID=\"{stream}\"><FrameRate>8467200000</FrameRate>\
             <Duration>{long}</Duration>{still}<FrameRect>0,0,{w},{h}</FrameRect></VideoStream>\n\
             <AudioStream ObjectID=\"{sound}\"><Duration>{long}</Duration></AudioStream>\n\
             <Media ObjectUID=\"media-{source}\"><AudioStream ObjectRef=\"{sound}\"/>\
             <VideoStream ObjectRef=\"{stream}\"/>{endless}{more}\
             <FilePath>{path}</FilePath><Title>{name}</Title></Media>\n\
             <VideoMediaSource ObjectID=\"{source}\"><MediaSource>\
             <Media ObjectURef=\"media-{source}\"/></MediaSource>\
             <OriginalDuration>{long}</OriginalDuration></VideoMediaSource>\n"
        )
        .unwrap();
        self.sources.push((source.to_string(), "media"));
        self.sources.len() - 1
    }

    /// A comp of an After Effects project; Premiere names it by a GUID that
    /// starts with its number, written as UTF-16.
    pub fn ae_comp(&mut self, project: &str, comp: &str, id: u32) -> usize {
        let guid = format!("{id:08X}-0000-0000-0000-000000000000");
        let bytes: Vec<u8> = guid.bytes().flat_map(|b| [b, 0]).collect();
        let prefs = format!(
            "<ImporterPrefs Encoding=\"base64\" BinaryHash=\"h\">{}</ImporterPrefs>",
            base64(&bytes)
        );
        let name = project.rsplit('/').next().unwrap();
        self.media_of(
            &format!("{comp}/{name}"),
            project,
            (1920, 1080),
            Some(10.0),
            &prefs,
        )
    }

    /// The sequence itself, as a source.
    pub fn this_sequence(&mut self) -> usize {
        let source = self.id();
        writeln!(
            self.objects,
            "<VideoSequenceSource ObjectID=\"{source}\"><SequenceSource>\
             <Sequence ObjectURef=\"{SEQUENCE}\"/></SequenceSource></VideoSequenceSource>"
        )
        .unwrap();
        self.sources.push((source.to_string(), "sequence"));
        self.sources.len() - 1
    }

    pub fn video(&mut self, items: &[Item]) {
        let id = self.track("Video", items, "");
        self.video.push(id);
    }

    pub fn audio(&mut self, items: &[Item]) {
        let id = self.track("Audio", items, "");
        self.audio.push(id);
    }

    /// A picture track that is not shown.
    pub fn hidden_video(&mut self, items: &[Item]) {
        let id = self.track("Video", items, "<IsMuted>true</IsMuted>");
        self.video.push(id);
    }

    pub fn muted_audio(&mut self, items: &[Item]) {
        let id = self.track("Audio", items, "<IsMuted>true</IsMuted>");
        self.audio.push(id);
    }

    fn track(&mut self, kind: &str, items: &[Item], settings: &str) -> String {
        let (mut clips, mut transitions) = (String::new(), String::new());
        for item in items {
            let id = self.id();
            let place = format!(
                "<TrackItem Version=\"4\"><Start>{}</Start><End>{}</End></TrackItem>",
                ticks(item.start),
                ticks(item.end)
            );
            if let Some((match_name, name, outgoing, incoming)) = &item.transition {
                let own = item.components.first().map(|c| self.filter(kind, c, ""));
                let own = own.map_or(String::new(), |id| {
                    format!("<{kind}FilterComponent ObjectRef=\"{id}\"/>")
                });
                let more = &item.settings;
                writeln!(
                    self.objects,
                    "<{kind}TransitionTrackItem ObjectID=\"{id}\"><TransitionTrackItem>{place}\
                     <DisplayName>{name}</DisplayName><MatchName>{match_name}</MatchName>\
                     <HasOutgoingClip>{outgoing}</HasOutgoingClip>\
                     <HasIncomingClip>{incoming}</HasIncomingClip>{more}</TransitionTrackItem>{own}\
                     </{kind}TransitionTrackItem>"
                )
                .unwrap();
                write!(transitions, "<TrackItem Index=\"0\" ObjectRef=\"{id}\"/>").unwrap();
                continue;
            }
            self.clip(kind, item, id, &place);
            write!(clips, "<TrackItem Index=\"0\" ObjectRef=\"{id}\"/>").unwrap();
        }
        let id = format!("track-{}", self.id());
        writeln!(
            self.objects,
            "<{kind}ClipTrack ObjectUID=\"{id}\"><ClipTrack><Track><ID>1</ID>{settings}</Track>\
             <ClipItems><TrackItems>{clips}</TrackItems></ClipItems>\
             <TransitionItems><TrackItems>{transitions}</TrackItems></TransitionItems>\
             </ClipTrack></{kind}ClipTrack>"
        )
        .unwrap();
        id
    }

    /// A component from what [`Item`] keeps of it; its number.
    fn filter(&mut self, kind: &str, c: &str, inner: &str) -> usize {
        let component = self.id();
        let mut lines = c.split('\n');
        let (match_name, more) = (lines.next().unwrap(), lines.next().unwrap());
        let mut params = String::new();
        for (n, line) in lines.enumerate() {
            let param = self.id();
            let fields: Vec<&str> = line.split('\t').collect();
            let [number, element, xml] = fields[..] else {
                panic!("{line}");
            };
            let (element, class) = element.split_once(' ').unwrap_or((element, ""));
            writeln!(
                self.objects,
                "<{element} ObjectID=\"{param}\" ClassID=\"{class}\">\
                 <ParameterID>{number}</ParameterID>{xml}</{element}>"
            )
            .unwrap();
            write!(params, "<Param Index=\"{n}\" ObjectRef=\"{param}\"/>").unwrap();
        }
        let (open, close, name) = if kind == "Audio" {
            ("<AudioComponent>", "</AudioComponent>", "FilterMatchName")
        } else {
            ("", "", "MatchName")
        };
        writeln!(
            self.objects,
            "<{kind}FilterComponent ObjectID=\"{component}\">{open}<Component>\
             <Params>{params}</Params>{more}</Component>{close}{inner}<{name}>{match_name}</{name}>\
             </{kind}FilterComponent>"
        )
        .unwrap();
        component
    }

    fn clip(&mut self, kind: &str, item: &Item, id: usize, place: &str) {
        let (sub, clip, chain) = (self.id(), self.id(), self.id());
        let source = self.sources[item.source].0.clone();
        let long = (item.end - item.start) * item.speed;
        let mut settings = item.settings.clone();
        if item.speed != 1.0 {
            write!(settings, "<PlaybackSpeed>{}</PlaybackSpeed>", item.speed).unwrap();
        }
        if !item.remap.is_empty() {
            let (remap, keys) = (self.id(), self.id());
            write!(settings, "<TimeRemapping ObjectRef=\"{remap}\"/>").unwrap();
            let mut all = String::new();
            for (t, v, how) in &item.remap {
                write!(all, "{},{v},{how},0,0,0,0,0;", ticks(*t)).unwrap();
            }
            writeln!(
                self.objects,
                "<TimeRemapping ObjectID=\"{remap}\"><Keyframes ObjectRef=\"{keys}\"/>\
                 </TimeRemapping>\n<TimeComponentParam ObjectID=\"{keys}\"><Name>Speed</Name>\
                 <Keyframes>{all}</Keyframes></TimeComponentParam>"
            )
            .unwrap();
        }
        let mut components = String::new();
        for (i, c) in item.components.iter().enumerate() {
            let masks: Vec<&str> = (item.masks.iter())
                .filter(|m| m.0 == i)
                .map(|m| m.1.as_str())
                .collect();
            let mut inner = String::new();
            for (n, m) in masks.into_iter().enumerate() {
                let id = self.filter(kind, m, "");
                write!(inner, "<SubComponent Index=\"{n}\" ObjectRef=\"{id}\"/>").unwrap();
            }
            let inner = format!("<SubComponents>{inner}</SubComponents>");
            let component = self.filter(kind, c, &inner);
            write!(
                components,
                "<Component Index=\"{i}\" ObjectRef=\"{component}\"/>"
            )
            .unwrap();
        }
        writeln!(
            self.objects,
            "<{kind}ComponentChain ObjectID=\"{chain}\"><ComponentChain>\
             <Components>{components}</Components></ComponentChain></{kind}ComponentChain>\n\
             <{kind}Clip ObjectID=\"{clip}\"><Clip><Source ObjectRef=\"{source}\"/>{settings}\
             <InPoint>{}</InPoint><OutPoint>{}</OutPoint></Clip>{}</{kind}Clip>\n\
             <SubClip ObjectID=\"{sub}\"><Clip ObjectRef=\"{clip}\"/><Name>clip {id}</Name></SubClip>\n\
             <{kind}ClipTrackItem ObjectID=\"{id}\"><ClipTrackItem><ComponentOwner>\
             <Components ObjectRef=\"{chain}\"/></ComponentOwner>{place}\
             <SubClip ObjectRef=\"{sub}\"/>{}</ClipTrackItem></{kind}ClipTrackItem>",
            ticks(item.from),
            ticks(item.from + long),
            item.shown,
            item.item,
        )
        .unwrap();
    }
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let v = c.iter().fold(0u32, |v, b| v << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..4 {
            let digit = DIGITS[(v >> (18 - 6 * i) & 63) as usize];
            out.push(if i <= c.len() { char::from(digit) } else { '=' });
        }
    }
    out
}

/// A project with what an import made.
pub struct Made {
    pub stage: Stage,
    pub report: ImportReport,
}

pub fn import_as(bytes: &[u8], file: &str, choice: Choice) -> Made {
    let timeline = read_bytes(bytes).unwrap();
    let mut stage = Stage::new();
    let effects: bae_interop_ae::Effects = Arc::new(|_| None);
    let options = ImportOptions {
        at_root: true,
        ..ImportOptions::default()
    };
    let made = plan(
        &timeline,
        file.as_ref(),
        &choice,
        &stage,
        &effects,
        &options,
    )
    .unwrap();
    let restore = |tree: PrimTree| Op::RestorePrim {
        path: PrimPath::root().child(&tree.name).unwrap(),
        tree,
        index: None,
    };
    stage
        .transact(&AuthorId::system(), "import", |tx| {
            made.tree
                .children
                .into_iter()
                .try_for_each(|t| tx.apply(restore(t)))
        })
        .unwrap();
    Made {
        stage,
        report: made.report,
    }
}
