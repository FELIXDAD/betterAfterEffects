//! A timeline as a Premiere project, with the objects After Effects writes
//! when it exports one (`docs/interop/pr-prproj.md`): Premiere opens those,
//! though it writes many more itself.

use std::fmt::Write as _;
use std::io::Write as _;

use bae_model::{FrameRate, Time};

use super::{BLEND_MODES, CHOICE, COLOR, MOST, TICKS_PER_FLICK};
use crate::timeline::{
    Clip, FrameBlending, Interp, Key, Marker, Motion, Param, Sequence, Source, SourceKind,
    Timeline, Track, Value,
};

/// The timeline's sequences and what they show, gzipped.
pub fn write(t: &Timeline) -> Vec<u8> {
    let mut own = t.clone();
    own.turn_backwards();
    let text = xml(&own);
    let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let written = out.write_all(text.as_bytes()).and_then(|()| out.finish());
    written.expect("writing to memory")
}

const FLICKER: &str = "Anti-flicker Filter";
const VIDEO: &str = "228cda18-3625-4d2d-951e-348879e4ed93";
const AUDIO: &str = "80b8e3d5-6dca-4195-aefb-cb5f407ab009";
const DATA: &str = "d8143ffe-eec4-4d2a-a909-d5f7bf094dc5";
/// The time a parameter has its value at when it has no keys.
const ALWAYS: &str = "-91445760000000000";
const STEREO: &str =
    "<AudioChannelLayout>[{\"channellabel\":100},{\"channellabel\":101}]</AudioChannelLayout>";
/// A sample of 48 kHz sound.
const SAMPLE: i64 = 5_292_000;
const REC709: &str =
    "{\"baseColorProfile\":{\"colorProfileName\":\"BT.709 RGB Full\"},\"baseProfileType\":1}";
/// A still is there for twelve hours.
const ENDLESS: i64 = 43_200 * TICKS_PER_FLICK * Time::FLICKS_PER_SECOND;

fn xml(t: &Timeline) -> String {
    let mut w = Writer {
        t,
        out: String::new(),
        // 1 is the project.
        last: 1,
        seed: seed(t),
        uids: 0,
        items: Vec::new(),
        masters: vec![None; t.sources.len()],
        media: vec![None; t.sources.len()],
        sequences: Vec::new(),
    };
    w.sequences = t
        .sequences
        .iter()
        .map(|_| w_uid(w.seed, &mut w.uids))
        .collect();
    let settings = w.settings();
    for i in 0..t.sources.len() {
        w.master(i);
    }
    for i in 0..t.sequences.len() {
        w.sequence(i);
    }
    let root = w.uid();
    let items = list("Items", "Item", &w.items, true);
    let body = w.out;
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n<PremiereData Version=\"3\">\n\
         \t<Project ObjectRef=\"1\"/>\n\
         \t<Project ObjectID=\"1\" ClassID=\"62ad66dd-0dcd-42da-a660-6d8fbde94876\" Version=\"45\">\n\
         <Node Version=\"1\"><Properties Version=\"1\">\
         <MZ.Project.ApplicationID>Pro</MZ.Project.ApplicationID></Properties></Node>\n\
         <RootProjectItem ObjectURef=\"{root}\"/>\n{settings}<NextID>1000000</NextID>\n\t</Project>\n\
         \t<RootProjectItem ObjectUID=\"{root}\" ClassID=\"1c307a89-9318-47d7-a583-bf2553736543\" Version=\"1\">\n\
         <ProjectItem Version=\"1\"><Name>Root Bin</Name></ProjectItem>\
         <ProjectItemContainer Version=\"1\">{items}</ProjectItemContainer>\n\t</RootProjectItem>\n\
         {body}</PremiereData>\n"
    )
}

/// Two projects' objects must not have the same ids when both are imported
/// into a third.
fn seed(t: &Timeline) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |text: &str| {
        for b in text.bytes().chain([0]) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    add(&t.name);
    for s in &t.sources {
        add(&s.name);
        add(s.path.as_deref().unwrap_or_default());
    }
    for s in &t.sequences {
        add(&s.name);
        add(&s.duration().0.to_string());
    }
    h
}

fn w_uid(seed: u64, last: &mut u32) -> String {
    *last += 1;
    let (a, b, c) = (seed >> 32, seed >> 16 & 0xffff, seed & 0xfff);
    format!("{a:08x}-{b:04x}-4{c:03x}-8000-{last:012x}")
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if u32::from(c) < 32 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// A path of Windows with its own separators: Premiere's projects have those.
fn native(path: &str) -> String {
    let drive = path.as_bytes().get(1) == Some(&b':');
    if drive || path.starts_with("//") {
        path.replace('/', "\\")
    } else {
        path.to_owned()
    }
}

/// A list of references, numbered.
fn list(name: &str, item: &str, ids: &[String], unique: bool) -> String {
    let kind = if unique { "ObjectURef" } else { "ObjectRef" };
    let mut out = format!("<{name} Version=\"1\">");
    for (i, id) in ids.iter().enumerate() {
        write!(out, "<{item} Index=\"{i}\" {kind}=\"{id}\"/>").expect("a string");
    }
    write!(out, "</{name}>").expect("a string");
    out
}

fn ticks(t: Time) -> i64 {
    t.0.saturating_mul(TICKS_PER_FLICK)
}

fn frame_ticks(rate: FrameRate) -> i64 {
    ticks(rate.frame_duration())
}

/// How Premiere shows times of footage at `rate`.
fn time_display(rate: FrameRate) -> u32 {
    // (Of 29.97 and 59.94 frames: the timecode that leaves numbers out.)
    match (rate.num.div_ceil(rate.den.max(1)), rate.den) {
        (24, 1) => 100,
        (24, _) => 110,
        (25, _) => 101,
        (30, 1) => 104,
        (30, _) => 102,
        (50, _) => 105,
        (60, 1) => 108,
        (60, _) => 106,
        // Frames.
        _ => 109,
    }
}

/// A pixel aspect ratio as Premiere's fractions.
fn aspect(a: f64) -> String {
    let known = [
        (1.0, "1,1"),
        (10.0 / 11.0, "10,11"),
        (40.0 / 33.0, "40,33"),
        (768.0 / 702.0, "768,702"),
        (1024.0 / 702.0, "1024,702"),
        (4.0 / 3.0, "4,3"),
        (1.5, "3,2"),
        (2.0, "2,1"),
    ];
    let near = known.iter().find(|(k, _)| (k - a).abs() < 1e-3);
    near.map_or_else(
        || format!("{},10000", (a * 10_000.0).round()),
        |k| k.1.to_owned(),
    )
}

/// (Square pixels go without saying, as in the applications' own files.)
fn unless_square(a: f64) -> String {
    match aspect(a).as_str() {
        "1,1" => String::new(),
        a => format!("<PixelAspectRatio>{a}</PixelAspectRatio>"),
    }
}

struct Writer<'t> {
    t: &'t Timeline,
    /// The objects after the project.
    out: String,
    last: u32,
    seed: u64,
    uids: u32,
    /// The project panel's.
    items: Vec<String>,
    /// Of each source: its master clip, and its picture's and sound's source.
    masters: Vec<Option<String>>,
    media: Vec<Option<[Option<String>; 2]>>,
    /// The sequences' ids.
    sequences: Vec<String>,
}

impl Writer<'_> {
    fn uid(&mut self) -> String {
        w_uid(self.seed, &mut self.uids)
    }

    fn id(&mut self) -> String {
        self.last += 1;
        self.last.to_string()
    }

    /// An object with a number of its own.
    fn object(&mut self, name: &str, class: &str, version: u32, body: &str) -> String {
        let id = self.id();
        self.numbered(&id, name, class, version, body);
        id
    }

    fn numbered(&mut self, id: &str, name: &str, class: &str, version: u32, body: &str) {
        writeln!(
            self.out,
            "\t<{name} ObjectID=\"{id}\" ClassID=\"{class}\" Version=\"{version}\">\n{body}\n\t</{name}>"
        )
        .expect("a string");
    }

    /// One that others name by a GUID.
    fn unique(&mut self, uid: &str, name: &str, class: &str, version: u32, body: &str) {
        writeln!(
            self.out,
            "\t<{name} ObjectUID=\"{uid}\" ClassID=\"{class}\" Version=\"{version}\">\n{body}\n\t</{name}>"
        )
        .expect("a string");
    }

    fn picture_settings(&mut self) -> String {
        let s = self.t.sequences.last();
        let ((w, h), rate) = s.map_or(((1920, 1080), FrameRate::FPS_25), |s| {
            (s.size, s.frame_rate)
        });
        let par = aspect(s.map_or(1.0, |s| s.pixel_aspect));
        let body = format!(
            "<FrameRate>{}</FrameRate><FrameSize>0,0,{w},{h}</FrameSize><PixelAspectRatio>{par}</PixelAspectRatio>",
            frame_ticks(rate)
        );
        self.object(
            "VideoSettings",
            "58474264-30c4-43a2-bba5-dc0812df8a3a",
            10,
            &body,
        )
    }

    fn sound_settings(&mut self) -> String {
        self.object(
            "AudioSettings",
            "6baf5521-b132-4634-840e-13cec5bc86a4",
            8,
            "",
        )
    }

    /// The settings every project has; the elements of the project that name
    /// them.
    fn settings(&mut self) -> String {
        let compile_picture = |w: &mut Self| {
            let of = w.picture_settings();
            let body = format!(
                "<VideoSettings ObjectRef=\"{of}\"/><Compressor>1685480224</Compressor>\
                 <VideoCompilerClassIDFourCC>1061109567</VideoCompilerClassIDFourCC>\
                 <VideoFileTypeFourCC>1299148630</VideoFileTypeFourCC><Depth>24</Depth>\
                 <RenderDepth>0</RenderDepth><Aspect43>false</Aspect43><Quality>100</Quality>\
                 <UseDataRate>false</UseDataRate><DataRate>3500</DataRate>\
                 <ForceRecompress>true</ForceRecompress><ForceRecompressValue>2</ForceRecompressValue>\
                 <Deinterlace>false</Deinterlace><IgnoreVideoFilters>false</IgnoreVideoFilters>\
                 <OptimizeStills>false</OptimizeStills><FramesAtMarkers>false</FramesAtMarkers>\
                 <RealTimePreview>true</RealTimePreview><VideoFieldType>0</VideoFieldType>\
                 <DoKeyframeEveryNFrames>false</DoKeyframeEveryNFrames>\
                 <DoKeyframeEveryNFramesValue>0</DoKeyframeEveryNFramesValue>\
                 <AddKeyframesAtMarkers>false</AddKeyframesAtMarkers>\
                 <AddKeyframesAtEdits>false</AddKeyframesAtEdits><RelativeFrameSize>1</RelativeFrameSize>"
            );
            w.object(
                "VideoCompileSettings",
                "db372db5-7de2-4d3c-98ae-f42659d77b22",
                9,
                &body,
            )
        };
        let compile_sound = |w: &mut Self| {
            let of = w.sound_settings();
            let body = format!(
                "<AudioSettings ObjectRef=\"{of}\"/><SampleType>3</SampleType>\
                 <Compressor>1380013856</Compressor><Interleave>1</Interleave>"
            );
            w.object(
                "AudioCompileSettings",
                "34b10007-ab6d-49a7-bac5-7b60d919e387",
                6,
                &body,
            )
        };
        let (picture, sound) = (self.picture_settings(), self.sound_settings());
        let (pictures, sounds) = (compile_picture(self), compile_sound(self));
        let capture = self.object(
            "DummyCaptureSettings",
            "328c2aa2-47f9-4211-805b-b6a6dbd4ca29",
            1,
            "",
        );
        let tracks = self.object(
            "DefaultSequenceSettings",
            "567bdf53-d6d9-4d61-b2f1-f4834bebea9b",
            2,
            "<TotalVideoTracks>1</TotalVideoTracks>\
             <DefaultAudioStandardMonoTracks>0</DefaultAudioStandardMonoTracks>\
             <DefaultAudioStandardStereoTracks>1</DefaultAudioStandardStereoTracks>\
             <DefaultAudioStandard51Tracks>0</DefaultAudioStandard51Tracks>\
             <DefaultAudioSubmixMonoTracks>0</DefaultAudioSubmixMonoTracks>\
             <DefaultAudioSubmixStereoTracks>0</DefaultAudioSubmixStereoTracks>\
             <DefaultAudioSubmix51Tracks>0</DefaultAudioSubmix51Tracks>",
        );
        let body = format!(
            "<VideoSettings ObjectRef=\"{picture}\"/><AudioSettings ObjectRef=\"{sound}\"/>\
             <VideoCompileSettings ObjectRef=\"{pictures}\"/><AudioCompileSettings ObjectRef=\"{sounds}\"/>\
             <CaptureSettings ObjectRef=\"{capture}\"/><DefaultSequenceSettings ObjectRef=\"{tracks}\"/>\
             <VideoTimeDisplay>101</VideoTimeDisplay><AudioTimeDisplay>200</AudioTimeDisplay>\
             <VideoTimeDisplayInitial>999</VideoTimeDisplayInitial>\
             <ActionSafeWidth>10</ActionSafeWidth><ActionSafeHeight>10</ActionSafeHeight>\
             <TitleSafeWidth>20</TitleSafeWidth><TitleSafeHeight>20</TitleSafeHeight>\
             <ShouldScaleMedia>false</ShouldScaleMedia>\
             <EditingModeID>5125b1eb-7925-433f-beea-f5d884227812</EditingModeID>\
             <PreviewFileFormatID>00000000-0000-0000-0000-000000000000</PreviewFileFormatID>\
             <UsePreviewCache>false</UsePreviewCache>"
        );
        let project = self.object(
            "ProjectSettings",
            "50c16708-a1a1-4d2f-98d5-4e283ae28353",
            21,
            &body,
        );
        let mut out = format!("<ProjectSettings ObjectRef=\"{project}\"/>\n");
        for name in ["Movie", "Still", "Audio", "Custom", "VideoPreview"] {
            let (pictures, sounds) = (compile_picture(self), compile_sound(self));
            let codes = if name == "VideoPreview" {
                ("1061109567", "1299148630")
            } else {
                ("0", "0")
            };
            let body = format!(
                "<VideoCompileSettings ObjectRef=\"{pictures}\"/><AudioCompileSettings ObjectRef=\"{sounds}\"/>\
                 <CompilerClassIDFourCC>{}</CompilerClassIDFourCC><CompilerFourCC>{}</CompilerFourCC>\
                 <ExportVideo>true</ExportVideo><ExportAudio>true</ExportAudio>\
                 <AddToProjectWhenFinished>true</AddToProjectWhenFinished>\
                 <BeepWhenFinished>false</BeepWhenFinished><ExportWorkAreaOnly>false</ExportWorkAreaOnly>\
                 <EmbedProjectLink>false</EmbedProjectLink>",
                codes.0, codes.1
            );
            let id = self.object(
                "CompileSettings",
                "18a35d66-597e-4157-b783-938b5bec3547",
                4,
                &body,
            );
            writeln!(out, "<{name}CompileSettings ObjectRef=\"{id}\"/>").expect("a string");
        }
        let mut places = String::new();
        for name in [
            "AudioPreview",
            "VideoPreview",
            "CapturedVideo",
            "AutoSave",
            "CCLibraries",
            "CapsuleMedia",
            "DVDEncoding",
            "TransferMedia",
        ] {
            write!(places, "<{name}Location0>SameAsProject</{name}Location0>").expect("a string");
        }
        let more = [
            (
                "ScratchDiskSettings",
                "ScratchDiskSettings",
                "4c6ed82b-a81c-4df1-8bd0-750504c4b560",
                4,
                &*places,
            ),
            (
                "IngestSettings",
                "IngestSettings",
                "2db8f76b-2c37-48ee-925d-9a4f7278152d",
                2,
                "<Enabled>false</Enabled><Action>copy</Action>",
            ),
            (
                "ProjectWorkspace",
                "WorkspaceSettings",
                "c4372273-e1aa-4683-98aa-a2ceadf3066c",
                1,
                "",
            ),
        ];
        for (name, object, class, version, body) in more {
            let id = self.object(object, class, version, body);
            writeln!(out, "<{name} ObjectRef=\"{id}\"/>").expect("a string");
        }
        out
    }

    /// The project panel's item of a source: its master clip, streams and
    /// file.
    fn master(&mut self, i: usize) {
        let t = self.t;
        let s = &t.sources[i];
        let (picture, sound) = match s.kind {
            SourceKind::Sequence(of) => self.nested_source(of),
            _ => self.media_source(s),
        };
        let mut clips = Vec::new();
        for (source, kind) in [(&picture, "Video"), (&sound, "Audio")] {
            let Some(source) = source else { continue };
            let inner = format!(
                "<Clip Version=\"18\"><Source ObjectRef=\"{source}\"/><ClipID>{}</ClipID><InUse>false</InUse></Clip>",
                self.uid()
            );
            clips.push(self.clip_object(kind, source, &inner, ""));
        }
        // (Without a picture, its frames are samples.)
        let (display, rate) = match s.frame_rate.filter(|_| s.has_video) {
            Some(r) => (time_display(r), frame_ticks(r)),
            None => (200, SAMPLE),
        };
        let mut rate = format!("<MediaFrameRate>{rate}</MediaFrameRate>");
        if let Some(long) = s.duration {
            let long = ticks(long);
            rate.insert_str(
                0,
                &format!("<MediaInPoint>0</MediaInPoint><MediaOutPoint>{long}</MediaOutPoint>"),
            );
        }
        let of_file = format!("<TimecodeFormat>{display}</TimecodeFormat>{rate}");
        let of_file = match s.kind {
            SourceKind::Sequence(_) => String::new(),
            _ => of_file,
        };
        let name = escaped(&s.name);
        let logging = self.object(
            "ClipLoggingInfo",
            "77ab7fdd-dcdf-465d-9906-7a330ca1e738",
            10,
            &format!("<ClipName>{name}</ClipName>{of_file}"),
        );
        let mut chains = String::new();
        let mut channels = String::new();
        if sound.is_some() {
            let chain = self.sound_chain(None, 1);
            let of = list(
                "AudioComponentChains",
                "AudioComponentChain",
                &[chain],
                false,
            );
            chains.push_str(&of);
            let both = [0, 1].map(|c| {
                let body = format!(
                    "<SourceClipIndex>0</SourceClipIndex><mSourceChannelIndex>{c}</mSourceChannelIndex>"
                );
                self.object("ClipChannelSerializer", "5c89aa7a-89a6-4483-becd-f2b1def42316", 1, &body)
            });
            let body = list("ClipChannels", "ClipChannelItem", &both, false);
            let body = format!("{body}<ChannelType>1</ChannelType>");
            let group = self.object(
                "ClipChannelVectorSerializer",
                "333d203b-3a53-4195-8894-fc7523ff3dc7",
                1,
                &body,
            );
            channels = list(
                "ClipChannelVectors",
                "ClipChannelVectorItem",
                &[group],
                false,
            );
        }
        let groups = self.object(
            "ClipChannelGroupVectorSerializer",
            "a3127a8c-95d4-456e-a7f5-171b3f922426",
            1,
            &channels,
        );
        let body = format!(
            "<LoggingInfo ObjectRef=\"{logging}\"/>{chains}{}\
             <AudioClipChannelGroups ObjectRef=\"{groups}\"/><Name>{name}</Name>\
             <MasterClipChangeVersion>0</MasterClipChangeVersion>",
            list("Clips", "Clip", &clips, false)
        );
        let master = self.uid();
        self.unique(
            &master,
            "MasterClip",
            "fb11c33a-b0a9-4465-aa94-b6d5db2628cf",
            12,
            &body,
        );
        let item = self.uid();
        let body = format!(
            "<ProjectItem Version=\"1\"><Name>{name}</Name></ProjectItem><MasterClip ObjectURef=\"{master}\"/>"
        );
        self.unique(
            &item,
            "ClipProjectItem",
            "cb4e0ed7-aca1-4171-8525-e3658dec06dd",
            1,
            &body,
        );
        self.items.push(item);
        self.masters[i] = Some(master);
        self.media[i] = Some([picture, sound]);
    }

    /// `VideoClip` or `AudioClip` around `inner`.
    fn clip_object(&mut self, kind: &str, source: &str, inner: &str, more: &str) -> String {
        if kind == "Video" {
            let body = format!("{inner}{more}");
            return self.object(
                "VideoClip",
                "9308dbef-2440-4acb-9ab2-953b9a4e82ec",
                11,
                &body,
            );
        }
        let channels = [0, 1].map(|c| {
            let body = format!("<Content ObjectRef=\"{source}\"/><ChannelIndex>{c}</ChannelIndex>");
            self.object(
                "SecondaryContent",
                "f9d004b5-cb04-4e2f-af6f-64fadc2c4be9",
                1,
                &body,
            )
        });
        let channels = list(
            "SecondaryContents",
            "SecondaryContentItem",
            &channels,
            false,
        );
        let body = format!("{inner}{channels}{STEREO}");
        self.object(
            "AudioClip",
            "b8830d03-de02-41ee-84ec-fe566dc70cd9",
            8,
            &body,
        )
    }

    fn nested_source(&mut self, of: usize) -> (Option<String>, Option<String>) {
        let long = self.t.sequences.get(of).map_or(0, |s| ticks(s.duration()));
        let Some(uid) = self.sequences.get(of).cloned() else {
            return (None, None);
        };
        let body = format!(
            "<SequenceSource Version=\"4\"><Content Version=\"10\"></Content>\
             <Sequence ObjectURef=\"{uid}\"/></SequenceSource><OriginalDuration>{long}</OriginalDuration>"
        );
        (
            Some(self.object(
                "VideoSequenceSource",
                "4752dfa9-7a7e-4a3b-a25b-cafde1a8d036",
                3,
                &body,
            )),
            Some(self.object(
                "AudioSequenceSource",
                "e8d4cc83-38cb-491f-9d94-e5f7e3b205ee",
                7,
                &body,
            )),
        )
    }

    fn media_source(&mut self, s: &Source) -> (Option<String>, Option<String>) {
        let still = s.duration.is_none();
        let long = s.duration.map_or(ENDLESS, ticks);
        let picture = s.has_video.then(|| {
            let (w, h) = s.size.unwrap_or((1920, 1080));
            let rate = frame_ticks(s.frame_rate.unwrap_or(FrameRate::FPS_25));
            let mark = if still { "<IsStill>true</IsStill>" } else { "" };
            let alpha = match s.alpha {
                Some(true) => "<AlphaType>1</AlphaType>",
                Some(false) => "<AlphaType>3</AlphaType>",
                None => "",
            };
            let body = format!(
                "<FrameRate>{rate}</FrameRate><Duration>{long}</Duration>\
                 <CodecType>1061109567</CodecType>{mark}{alpha}<FrameRect>0,0,{w},{h}</FrameRect>\
                 {}<OriginalColorSpace>{REC709}</OriginalColorSpace>",
                unless_square(s.pixel_aspect.unwrap_or(1.0))
            );
            self.object(
                "VideoStream",
                "a36e4719-3ec6-4a0c-ab11-8b4aab377aa5",
                22,
                &body,
            )
        });
        let sound = s.has_audio.then(|| {
            let body = format!(
                "{STEREO}<FrameRate>{SAMPLE}</FrameRate><Duration>{long}</Duration><SampleType>5</SampleType>"
            );
            self.object("AudioStream", "0b5cf52f-2b85-4863-890b-8844b64ecfe9", 8, &body)
        });
        let stream = |name: &str, id: &Option<String>| {
            id.as_ref()
                .map_or(String::new(), |id| format!("<{name} ObjectRef=\"{id}\"/>"))
        };
        // Colors Premiere makes itself have a code for a path.
        let (path, prefs) = match s.kind {
            SourceKind::Color(c) => {
                let mut bytes = c
                    .map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
                    .to_vec();
                bytes.extend([0, 1, 0, 0, 0]);
                let hash = "00000000-0000-0000-0000-000000000014";
                let data = base64(&bytes);
                (
                    u32::from_be_bytes(*b"COLR").to_string(),
                    format!(
                        "<ImporterPrefs Encoding=\"base64\" BinaryHash=\"{hash}\">{data}</ImporterPrefs>"
                    ),
                )
            }
            _ => (
                escaped(&native(s.path.as_deref().unwrap_or_default())),
                String::new(),
            ),
        };
        let body = format!(
            "{}{}{prefs}<FilePath>{path}</FilePath>\
             <ImplementationID>bf7c0e58-488e-4211-9dad-8a71d808748f</ImplementationID>\
             <Title>{}</Title>{}<OfflineReason>1</OfflineReason>",
            stream("AudioStream", &sound),
            stream("VideoStream", &picture),
            escaped(&s.name),
            if still {
                "<Infinite>true</Infinite>"
            } else {
                ""
            },
        );
        let media = self.uid();
        self.unique(
            &media,
            "Media",
            "7a5c103e-f3ac-4391-b6b4-7cc3d2f9a7ff",
            30,
            &body,
        );
        let body = format!(
            "<MediaSource Version=\"4\"><Content Version=\"10\"></Content>\
             <Media ObjectURef=\"{media}\"/></MediaSource><OriginalDuration>{long}</OriginalDuration>"
        );
        let picture = picture.map(|_| {
            self.object(
                "VideoMediaSource",
                "e64ddf74-8fac-4682-8aa8-0e0ca2248949",
                2,
                &body,
            )
        });
        let sound = sound.map(|_| {
            self.object(
                "AudioMediaSource",
                "f588da05-fc2a-4fbc-9383-74d653b379e3",
                2,
                &body,
            )
        });
        (picture, sound)
    }

    fn markers(&mut self, all: &[Marker]) -> String {
        if all.is_empty() {
            return String::new();
        }
        let mut body = String::from("<Markers Version=\"1\">");
        for (i, m) in all.iter().enumerate() {
            let guid = self.uid();
            let json = serde_json::json!({ "DVAMarker": {
                "mComment": m.comment,
                "mDuration": { "ticks": ticks(m.duration) },
                "mMarkerID": guid,
                "mName": m.name,
                "mStartTime": { "ticks": ticks(m.time) },
                "mType": if m.chapter { "Chapter" } else { "Comment" },
            } });
            let own = format!("<DVAMarker>{}</DVAMarker>", escaped(&json.to_string()));
            let id = self.object("Marker", "a45508e0-3ff7-4d04-90a7-2e0dfff4c910", 3, &own);
            write!(
                body,
                "<Marker Version=\"1\" Index=\"{i}\"><First>{guid}</First><Second ObjectRef=\"{id}\"/></Marker>"
            )
            .expect("a string");
        }
        body.push_str("</Markers><ByGUID>byGUID</ByGUID>");
        let id = self.object("Markers", "bee50706-b524-416c-9f03-b596ce5f6866", 4, &body);
        format!("<MarkerOwner Version=\"1\"><Markers ObjectRef=\"{id}\"/></MarkerOwner>")
    }

    fn sequence(&mut self, i: usize) {
        let t = self.t;
        let s = &t.sequences[i];
        let rate = frame_ticks(s.frame_rate);
        let markers = self.markers(&s.markers);
        let mut links: Vec<(u32, String)> = Vec::new();
        let tracks = |w: &mut Self, all: &[Track], kind: &str, links: &mut Vec<(u32, String)>| {
            let one = [Track::default()];
            // There is always one.
            let all = if all.is_empty() { &one[..] } else { all };
            let ids = all
                .iter()
                .enumerate()
                .map(|(n, k)| w.track(s, n, k, kind, links));
            ids.collect::<Vec<_>>()
        };
        let video = tracks(self, &s.video, "Video", &mut links);
        let audio = tracks(self, &s.audio, "Audio", &mut links);
        let group = |ids: &[String], rate: i64| {
            format!(
                "<TrackGroup Version=\"1\">{}<FrameRate>{rate}</FrameRate><NextTrackID>{}</NextTrackID></TrackGroup>",
                list("Tracks", "Track", ids, true),
                ids.len() + 2
            )
        };
        let chain = self.object(
            "VideoComponentChain",
            "0970e08a-f58f-4108-b29a-1a717b8e12e2",
            3,
            "<ComponentChain Version=\"3\"></ComponentChain>",
        );
        let body = format!(
            "{}<FrameRect>0,0,{},{}</FrameRect>{}\
             <OutputColorSpace>{REC709}</OutputColorSpace>\
             <ComponentOwner Version=\"1\"><Components ObjectRef=\"{chain}\"/></ComponentOwner>",
            group(&video, rate),
            s.size.0,
            s.size.1,
            unless_square(s.pixel_aspect)
        );
        let video = self.object(
            "VideoTrackGroup",
            "9e9abf7a-0918-49c2-91ae-991b5dde77bb",
            13,
            &body,
        );
        let mix = self.mix(&audio);
        let body = format!(
            "{}<MasterTrack ObjectRef=\"{mix}\"/><ID>{}</ID>\
             <AutomationSafeFlags>0</AutomationSafeFlags><NumAdaptiveChannels>2</NumAdaptiveChannels>",
            group(&audio, SAMPLE),
            self.uid()
        );
        let audio = self.object(
            "AudioTrackGroup",
            "9b9238b9-53a8-4cc3-b03f-b36246d052e6",
            6,
            &body,
        );
        let body = format!(
            "<TrackGroup Version=\"1\"><FrameRate>{rate}</FrameRate><NextTrackID>1</NextTrackID></TrackGroup>"
        );
        let data = self.object(
            "DataTrackGroup",
            "b714b71d-6838-48dd-9b77-db19088ced7e",
            1,
            &body,
        );
        let mut groups = String::new();
        for (n, (kind, id)) in [(VIDEO, video), (AUDIO, audio), (DATA, data)]
            .iter()
            .enumerate()
        {
            write!(
                groups,
                "<TrackGroup Version=\"1\" Index=\"{n}\"><First>{kind}</First><Second ObjectRef=\"{id}\"/></TrackGroup>"
            )
            .expect("a string");
        }
        let links = self.links(links);
        let body = format!(
            "<Node Version=\"1\"><Properties Version=\"1\">\
             <MZ.Sequence.VideoTimeDisplayFormat>{}</MZ.Sequence.VideoTimeDisplayFormat>\
             <MZ.ZeroPoint>{}</MZ.ZeroPoint></Properties></Node>{markers}\
             <PersistentGroupContainer Version=\"1\"><LinkContainer Version=\"1\">{links}</LinkContainer>\
             </PersistentGroupContainer><TrackGroups Version=\"1\">{groups}</TrackGroups><Name>{}</Name>",
            time_display(s.frame_rate),
            ticks(s.start_timecode),
            escaped(&s.name)
        );
        let uid = self.sequences[i].clone();
        self.unique(
            &uid,
            "Sequence",
            "6a15d903-8739-11d5-af2d-9b7855ad8974",
            12,
            &body,
        );
        // One that no clip shows has no master clip yet: the project panel
        // needs it.
        let shown = t.sources.iter().any(|s| s.kind == SourceKind::Sequence(i));
        if !shown {
            let source = Source {
                name: s.name.clone(),
                kind: SourceKind::Sequence(i),
                frame_rate: Some(s.frame_rate),
                has_video: true,
                has_audio: true,
                ..Source::default()
            };
            self.sequence_item(&source, i);
        }
    }

    fn sequence_item(&mut self, s: &Source, of: usize) {
        let (picture, sound) = self.nested_source(of);
        let name = escaped(&s.name);
        let mut clips = Vec::new();
        for (source, kind) in [(picture, "Video"), (sound, "Audio")] {
            let Some(source) = source else { continue };
            let inner = format!(
                "<Clip Version=\"18\"><Source ObjectRef=\"{source}\"/><ClipID>{}</ClipID><InUse>false</InUse></Clip>",
                self.uid()
            );
            clips.push(self.clip_object(kind, &source, &inner, ""));
        }
        let logging = self.object(
            "ClipLoggingInfo",
            "77ab7fdd-dcdf-465d-9906-7a330ca1e738",
            10,
            "",
        );
        let groups = self.object(
            "ClipChannelGroupVectorSerializer",
            "a3127a8c-95d4-456e-a7f5-171b3f922426",
            1,
            "",
        );
        let body = format!(
            "<LoggingInfo ObjectRef=\"{logging}\"/>{}<AudioClipChannelGroups ObjectRef=\"{groups}\"/>\
             <Name>{name}</Name><MasterClipChangeVersion>0</MasterClipChangeVersion>",
            list("Clips", "Clip", &clips, false)
        );
        let master = self.uid();
        self.unique(
            &master,
            "MasterClip",
            "fb11c33a-b0a9-4465-aa94-b6d5db2628cf",
            12,
            &body,
        );
        let item = self.uid();
        let body = format!(
            "<ProjectItem Version=\"1\"><Name>{name}</Name></ProjectItem><MasterClip ObjectURef=\"{master}\"/>"
        );
        self.unique(
            &item,
            "ClipProjectItem",
            "cb4e0ed7-aca1-4171-8525-e3658dec06dd",
            1,
            &body,
        );
        self.items.insert(0, item);
    }

    fn links(&mut self, all: Vec<(u32, String)>) -> String {
        let mut numbers: Vec<u32> = all.iter().map(|l| l.0).collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut ids = Vec::new();
        for n in numbers {
            let items: Vec<String> = all
                .iter()
                .filter(|l| l.0 == n)
                .map(|l| l.1.clone())
                .collect();
            if items.len() > 1 {
                let items = list("TrackItems", "TrackItem", &items, false);
                let body = format!("<TrackItemGroup Version=\"1\">{items}</TrackItemGroup>");
                ids.push(self.object("Link", "149d4ea5-a7d4-4b34-9bb7-16d783904bf2", 1, &body));
            }
        }
        if ids.is_empty() {
            return String::new();
        }
        list("Links", "Link", &ids, false)
    }

    /// The sound's way out, that all its tracks go to.
    fn mix(&mut self, tracks: &[String]) -> String {
        let sources = list("Sources", "Source", tracks, true);
        let inlet = self.object(
            "AudioTrackInlet",
            "be3af080-e8c6-11d5-abc4-a1c6d5dee670",
            4,
            &format!("{sources}{STEREO}"),
        );
        let chain = self.fader_chain(&Param::default());
        let inner = sound_component(4_294_967_280, "", 0, false);
        let body = format!(
            "<PanProcessor Version=\"3\">{inner}</PanProcessor>\
             <DefaultPannerInputChannelType>1</DefaultPannerInputChannelType>\
             <DefaultPannerOutputChannelType>1</DefaultPannerOutputChannelType>"
        );
        let panner = self.object(
            "DefaultPanProcessor",
            "33a94282-ee2c-11d5-abc4-c1cd7f9e3c10",
            2,
            &body,
        );
        let body = format!(
            "<AudioTrack Version=\"12\"><ComponentOwner Version=\"1\"><Components ObjectRef=\"{chain}\"/></ComponentOwner>\
             <Panner ObjectRef=\"{panner}\"/><ID>{}</ID><SubType>3</SubType><Assign>0</Assign>\
             <NextPannerID>4294967279</NextPannerID></AudioTrack>\
             <Track Version=\"4\"><ID>1</ID><MediaType>{AUDIO}</MediaType><Index>0</Index></Track>\
             <Inlet ObjectRef=\"{inlet}\"/>",
            self.uid()
        );
        self.object(
            "AudioMixTrack",
            "4b1d8400-e89e-11d5-abc4-a1a13b1e80a0",
            4,
            &body,
        )
    }

    fn fader_chain(&mut self, level: &Param) -> String {
        // (The other way round than a clip's: what is second here turns it off.)
        let level = self.sound_level("Volume", level, 1.0);
        let mute = self.switch("Mute");
        let params = list("Params", "Param", &[level, mute], false);
        let fader = self.object(
            "AudioFader",
            "1a38c583-ed5c-11d5-abc4-c1cbf61ec590",
            3,
            &sound_component(1, &params, 1, false),
        );
        let meter = self.object(
            "AudioMeter",
            "72ea4700-f615-11d5-abc4-c186585e63e0",
            2,
            &sound_component(2, "", 2, false),
        );
        let components = list("Components", "Component", &[fader, meter], false);
        let body = format!(
            "<ComponentChain Version=\"3\">{components}</ComponentChain>{STEREO}<ChannelType>1</ChannelType>"
        );
        self.object(
            "AudioComponentChain",
            "3cb131d1-d3c0-47ae-a19a-bdf75ea11674",
            4,
            &body,
        )
    }

    /// A clip's volume; `None`: as it is.
    fn sound_chain(&mut self, level: Option<&Param>, first: u32) -> String {
        let mut components = String::new();
        if let Some(level) = level {
            let mute = self.switch("Mute");
            let level = self.sound_level("Level", level, MOST);
            let params = list("Params", "Param", &[mute, level], false);
            let body = format!(
                "{}<FilterPreset>0</FilterPreset><FilterMatchName>Internal Volume</FilterMatchName>\
                 <FilterIndex>-1</FilterIndex>",
                sound_component(3, &params, 0, true)
            );
            let id = self.object(
                "AudioFilterComponent",
                "d77a90a0-6c9e-44bf-9b20-de8c21168fe1",
                4,
                &body,
            );
            components = list("Components", "Component", &[id], false);
        }
        let body = format!(
            "<DefaultVol>true</DefaultVol><DefaultVolumeComponentID>{first}</DefaultVolumeComponentID>\
             <DefaultChannelVolumeComponentID>2</DefaultChannelVolumeComponentID>\
             <ComponentChain Version=\"3\">{components}</ComponentChain>{STEREO}<ChannelType>1</ChannelType>"
        );
        self.object(
            "AudioComponentChain",
            "3cb131d1-d3c0-47ae-a19a-bdf75ea11674",
            4,
            &body,
        )
    }

    fn switch(&mut self, name: &str) -> String {
        let body = format!(
            "<Name>{name}</Name><IsTimeVarying>false</IsTimeVarying><RangeLocked>false</RangeLocked>"
        );
        self.object(
            "AudioComponentParam",
            "32657501-3aa4-445f-a49b-d09ecb9fa1ae",
            10,
            &body,
        )
    }

    /// dB as Premiere keeps them: parts of `most`.
    fn sound_level(&mut self, name: &str, p: &Param, most: f64) -> String {
        let p = crate::decibels::amplitudes(p, Time(SAMPLE / TICKS_PER_FLICK));
        let part = |v: &Value| Value::Number(v.number().unwrap_or(1.0) / most);
        let p = p.map(1.0 / most, part);
        let usual = Value::Number(1.0 / most);
        let first = p.value.as_ref().unwrap_or(&usual);
        let body = format!(
            "<Name>{name}</Name><StartKeyframe>{}</StartKeyframe>{}<CurrentValue>{}</CurrentValue>\
             <UnitsString>dB</UnitsString><RangeLocked>false</RangeLocked>",
            key_text(ALWAYS, first, None, Rates::default()),
            keys_text(&p),
            first.number().unwrap_or(0.0)
        );
        self.object(
            "AudioComponentParam",
            "a714635e-a628-4b27-9d59-77eba47dbc1a",
            10,
            &body,
        )
    }

    fn track(
        &mut self,
        s: &Sequence,
        number: usize,
        k: &Track,
        kind: &str,
        links: &mut Vec<(u32, String)>,
    ) -> String {
        let video = kind == "Video";
        let clips: Vec<String> = k
            .clips
            .iter()
            .filter_map(|c| {
                let id = self.clip(s, c, video)?;
                links.extend(c.link.map(|l| (l, id.clone())));
                Some(id)
            })
            .collect();
        let media = if video { VIDEO } else { AUDIO };
        let mut own = format!(
            "<ID>{}</ID><MediaType>{media}</MediaType><Index>{number}</Index>",
            number + if video { 1 } else { 2 }
        );
        if !k.enabled {
            own.push_str("<IsMuted>true</IsMuted>");
        }
        if k.locked {
            own.push_str("<IsLocked>true</IsLocked>");
        }
        let items = if clips.is_empty() {
            String::new()
        } else {
            list("TrackItems", "TrackItem", &clips, false)
        };
        let place = format!("<MediaType>{media}</MediaType><Index>{number}</Index>");
        let track = format!(
            "<ClipTrack Version=\"2\"><Track Version=\"4\">{own}</Track>\
             <ClipItems Version=\"3\">{items}{place}</ClipItems>\
             <TransitionItems Version=\"3\">{place}</TransitionItems></ClipTrack>"
        );
        let uid = self.uid();
        if video {
            self.unique(
                &uid,
                "VideoClipTrack",
                "f68dcd81-8805-11d5-af2d-9bfa89d4ddd4",
                1,
                &track,
            );
            return uid;
        }
        let chain = self.fader_chain(&k.level);
        let body = format!(
            "<Name>Balance</Name><StartKeyframe>{ALWAYS},0.5,0,0,0,0,0,0</StartKeyframe>\
             <CurrentValue>0.5</CurrentValue><IsInverted>true</IsInverted>"
        );
        let balance = self.object(
            "AudioComponentParam",
            "a714635e-a628-4b27-9d59-77eba47dbc1a",
            10,
            &body,
        );
        let params = list("Params", "Param", &[balance], false);
        let inner = sound_component(4_294_967_280, &params, 0, false);
        let panner = self.object(
            "StereoToStereoPanProcessor",
            "7bf86a01-efbe-11d5-abc4-c1ce2b1e9090",
            1,
            &format!("<PanProcessor Version=\"3\">{inner}</PanProcessor>"),
        );
        let body = format!(
            "{track}<AudioTrack Version=\"12\"><ComponentOwner Version=\"1\"><Components ObjectRef=\"{chain}\"/>\
             </ComponentOwner><Panner ObjectRef=\"{panner}\"/><ID>{}</ID>\
             <NextPannerID>4294967279</NextPannerID></AudioTrack>",
            self.uid()
        );
        self.unique(
            &uid,
            "AudioClipTrack",
            "097f6203-99ae-11d5-84f2-8cf14bde7040",
            7,
            &body,
        );
        uid
    }

    fn clip(&mut self, s: &Sequence, c: &Clip, video: bool) -> Option<String> {
        let i = c.source?;
        let source = self.media.get(i)?.as_ref()?[usize::from(!video)].clone()?;
        let master = self.masters.get(i)?.clone()?;
        let markers = self.markers(&c.markers);
        let long = Time(((c.end - c.start).0 as f64 * c.speed).round() as i64);
        let mut inner = format!(
            "<Clip Version=\"18\">{markers}<Source ObjectRef=\"{source}\"/><ClipID>{}</ClipID>",
            self.uid()
        );
        if c.speed != 1.0 {
            write!(inner, "<PlaybackSpeed>{}</PlaybackSpeed>", c.speed).expect("a string");
        }
        if c.reverse {
            inner.push_str("<PlayBackwards>true</PlayBackwards>");
        }
        write!(
            inner,
            "<InPoint>{}</InPoint><OutPoint>{}</OutPoint></Clip>",
            ticks(c.source_in),
            ticks(c.source_in + long)
        )
        .expect("a string");
        let blend = match c.frame_blending {
            FrameBlending::Off => "",
            FrameBlending::Blend => "<TimeInterpolationType>1</TimeInterpolationType>",
            FrameBlending::OpticalFlow => "<TimeInterpolationType>2</TimeInterpolationType>",
        };
        let kind = if video { "Video" } else { "Audio" };
        let blend = if video { blend } else { "" };
        let shown = self.clip_object(kind, &source, &inner, blend);
        let body = format!(
            "<Clip ObjectRef=\"{shown}\"/><MasterClip ObjectURef=\"{master}\"/>\
             <OrigChGrp>0</OrigChGrp><Name>{}</Name>",
            escaped(&c.name)
        );
        let sub = self.object("SubClip", "e0c58dc9-dbdd-4166-aef7-5db7e3f22e84", 6, &body);
        let chain = if video {
            self.picture_chain(c)
        } else {
            let level = c.loudness();
            self.sound_chain(Some(&level).filter(|l| !l.is_default()), 1)
        };
        let off = if c.enabled {
            ""
        } else {
            "<IsMuted>true</IsMuted>"
        };
        let item = format!(
            "<ClipTrackItem Version=\"8\"><ComponentOwner Version=\"1\"><Components ObjectRef=\"{chain}\"/>\
             </ComponentOwner><TrackItem Version=\"4\"><Start>{}</Start><End>{}</End></TrackItem>\
             <SubClip ObjectRef=\"{sub}\"/>{off}</ClipTrackItem>",
            ticks(c.start),
            ticks(c.end)
        );
        Some(if video {
            let body = format!(
                "{item}<FrameRect>0,0,{},{}</FrameRect><PixelAspectRatio>{}</PixelAspectRatio>\
                 <ToneMapSettings>{{\"peak\":-1,\"version\":3}}</ToneMapSettings>",
                s.size.0,
                s.size.1,
                aspect(s.pixel_aspect)
            );
            self.object(
                "VideoClipTrackItem",
                "368b0406-29e3-4923-9fcd-094fbf9a1089",
                8,
                &body,
            )
        } else {
            let body = format!("{item}<ID>{}</ID>", self.uid());
            self.object(
                "AudioClipTrackItem",
                "064ec682-9ba6-11d5-af2d-9ca32c7d6164",
                11,
                &body,
            )
        })
    }

    /// Opacity and Motion; one that is as usual is only said to be.
    fn picture_chain(&mut self, c: &Clip) -> String {
        let mut components = Vec::new();
        let mut usual = String::new();
        if c.opacity.is_default() && c.blend_mode.is_empty() {
            usual.push_str(
                "<DefaultOpacity>true</DefaultOpacity><DefaultOpacityComponentID>1</DefaultOpacityComponentID>",
            );
        } else {
            let mode = BLEND_MODES.iter().position(|m| *m == c.blend_mode);
            // (Add is Linear Dodge, everything else Normal.)
            let mode = mode.unwrap_or(if c.blend_mode == "add" { 14 } else { 18 });
            let choice = |v: i64| Param::of(Value::Choice(v));
            let params = [
                self.param("Opacity", &or(&c.opacity, Value::Number(100.0))),
                self.param("Blend Mode", &choice(mode as i64)),
                self.param("Blend Mode", &choice(0)),
            ];
            components.push(self.intrinsic("AE.ADBE Opacity", 1, &params));
        }
        if c.motion == Motion::default() {
            usual.push_str(
                "<DefaultMotion>true</DefaultMotion><DefaultMotionComponentID>2</DefaultMotionComponentID>",
            );
        } else {
            let m = &c.motion;
            let middle = Value::Point([0.5; 2]);
            let zero = Value::Number(0.0);
            let high = or(&m.scale, Value::Number(100.0));
            let wide = m.scale_width.as_ref().map(|w| or(w, Value::Number(100.0)));
            let uniform = Param::of(Value::Bool(wide.is_none()));
            let mut params = vec![
                self.param("Position", &or(&m.position, middle.clone())),
                self.param("Scale", &high),
                self.param("Scale Width", wide.as_ref().unwrap_or(&high)),
                self.param(" ", &uniform),
                self.param("Rotation", &or(&m.rotation, zero.clone())),
                self.param("Anchor Point", &or(&m.anchor, middle)),
                self.param(FLICKER, &or(&m.anti_flicker, zero.clone())),
            ];
            let sides = ["Crop Left", "Crop Top", "Crop Right", "Crop Bottom"];
            for (name, side) in sides.iter().zip(&m.crop) {
                params.push(self.param(name, &or(side, zero.clone())));
            }
            components.push(self.intrinsic("AE.ADBE Motion", 2, &params));
        }
        let components = if components.is_empty() {
            String::new()
        } else {
            list("Components", "Component", &components, false)
        };
        let body = format!("{usual}<ComponentChain Version=\"3\">{components}</ComponentChain>");
        self.object(
            "VideoComponentChain",
            "0970e08a-f58f-4108-b29a-1a717b8e12e2",
            3,
            &body,
        )
    }

    fn intrinsic(&mut self, match_name: &str, id: u32, params: &[String]) -> String {
        let name = match_name.trim_start_matches("AE.ADBE ");
        let body = format!(
            "<Component Version=\"7\">{}<ID>{id}</ID><DisplayName>{name}</DisplayName>\
             <Intrinsic>true</Intrinsic></Component><MatchName>{match_name}</MatchName>\
             <VideoFilterType>2</VideoFilterType>",
            list("Params", "Param", params, false)
        );
        self.object(
            "VideoFilterComponent",
            "d10da199-beea-4dd1-b941-ed3a78766d50",
            9,
            &body,
        )
    }

    /// (Its id is its place among the component's.)
    fn param(&mut self, name: &str, p: &Param) -> String {
        const NUMBER: &str = "fe47129e-6c94-4fc0-95d5-c056a517aaf3";
        const SWITCH: &str = "cc12343e-f113-4d3b-ae05-b287db77d461";
        const POINT: &str = "ca81d347-309b-44d2-acc7-1c572efb973c";
        const SLIDER: &str = "a4ff2d6e-7ac2-44f8-9d52-17d9ca50e542";
        let usual = Value::Number(0.0);
        let first = p
            .value
            .as_ref()
            .or(p.keys.first().map(|k| &k.value))
            .unwrap_or(&usual);
        let (element, class, version) = match first {
            Value::Point(_) => ("PointComponentParam", POINT, 4),
            Value::Bool(_) => ("VideoComponentParam", SWITCH, 10),
            Value::Choice(_) => ("VideoComponentParam", CHOICE, 10),
            Value::Color(_) => ("VideoComponentParam", COLOR, 10),
            _ if name == FLICKER => ("VideoComponentParam", SLIDER, 10),
            _ => ("VideoComponentParam", NUMBER, 10),
        };
        let varying = if p.keys.is_empty() {
            ""
        } else {
            "<IsTimeVarying>true</IsTimeVarying>"
        };
        let body = format!(
            "<Name>{name}</Name>{varying}<ParameterControlType>17</ParameterControlType>\
             <ParameterID>-1</ParameterID>\
             <StartKeyframe>{}</StartKeyframe>{}",
            key_text(ALWAYS, first, None, Rates::default()),
            keys_text(p)
        );
        self.object(element, class, version, &body)
    }
}

fn or(p: &Param, usual: Value) -> Param {
    if p.is_default() {
        Param::of(usual)
    } else {
        p.clone()
    }
}

/// `AudioComponent` around a component.
fn sound_component(id: u32, params: &str, kind: u32, intrinsic: bool) -> String {
    let own = if intrinsic {
        "<Intrinsic>true</Intrinsic>"
    } else {
        ""
    };
    format!(
        "<AudioComponent Version=\"3\"><Component Version=\"7\">{params}<ID>{id}</ID>{own}</Component>\
         {STEREO}<ChannelType>1</ChannelType><FrameRate>{SAMPLE}</FrameRate>\
         <AudioComponentType>{kind}</AudioComponentType></AudioComponent>"
    )
}

/// How fast a value arrives at a key and leaves it, and how far that reaches.
#[derive(Clone, Copy, Default)]
struct Rates {
    arrives: (f64, f64),
    leaves: (f64, f64),
}

fn keys_text(p: &Param) -> String {
    if p.keys.len() < 2 {
        return String::new();
    }
    let mut out = String::from("<Keyframes>");
    for (i, k) in p.keys.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| even(&p.keys[i], k));
        let after = p.keys.get(i + 1).map(|n| even(k, n));
        const SIXTH: f64 = 1.0 / 6.0;
        let arrives = match k.interp_in {
            Interp::Bezier => (k.ease_in.speed, k.ease_in.influence),
            _ => (before.unwrap_or(0.0), SIXTH),
        };
        let leaves = match k.interp_out {
            Interp::Bezier => (k.ease_out.speed, k.ease_out.influence),
            Interp::Hold => (0.0, 1.0 / 3.0),
            Interp::Linear => (after.unwrap_or(0.0), SIXTH),
        };
        let rates = Rates { arrives, leaves };
        out.push_str(&key_text(
            &ticks(k.time).to_string(),
            &k.value,
            Some(k),
            rates,
        ));
        out.push(';');
    }
    out + "</Keyframes>"
}

/// The speed that gets evenly from one key to the next.
fn even(a: &Key, b: &Key) -> f64 {
    let seconds = (b.time - a.time).as_seconds();
    if seconds <= 0.0 {
        return 0.0;
    }
    match (&a.value, &b.value) {
        (Value::Point(p), Value::Point(q)) => {
            // Along the path between them.
            let at = |u: f64| {
                let v = 1.0 - u;
                [0, 1].map(|i| {
                    let (c, d) = (p[i] + a.spatial_out[i], q[i] + b.spatial_in[i]);
                    v * v * v * p[i] + 3.0 * v * v * u * c + 3.0 * v * u * u * d + u * u * u * q[i]
                })
            };
            const STEPS: u32 = 64;
            let points: Vec<[f64; 2]> = (0..=STEPS)
                .map(|i| at(f64::from(i) / f64::from(STEPS)))
                .collect();
            let long = points
                .windows(2)
                .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
            long.sum::<f64>() / seconds
        }
        (a, b) => match (a.number(), b.number()) {
            (Some(a), Some(b)) => (b - a) / seconds,
            _ => 0.0,
        },
    }
}

/// `time,value,type,0,speed in,influence in,speed out,influence out`, and of a
/// point two more types and its tangents.
fn key_text(time: &str, v: &Value, k: Option<&Key>, r: Rates) -> String {
    let kind = k.map_or(0, |k| match (k.interp_in, k.interp_out) {
        (_, Interp::Hold) => 4,
        (Interp::Bezier, _) | (_, Interp::Bezier) => 5,
        _ => 0,
    });
    let value = match v {
        Value::Number(n) => decimal(*n),
        Value::Choice(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Point([x, y]) => format!("{}:{}", decimal(*x), decimal(*y)),
        Value::Color([r, g, b, a]) => {
            let word = |c: &f64| (c.clamp(0.0, 1.0) * 65_280.0).round() as u64;
            (word(a) << 48 | word(r) << 32 | word(g) << 16 | word(b)).to_string()
        }
        Value::Path(_) | Value::Text(_) => "0".to_owned(),
    };
    let ((a, b), (c, d)) = (r.arrives, r.leaves);
    let mut out = format!("{time},{value},{kind},0,{a},{b},{c},{d}");
    if matches!(v, Value::Point(_)) {
        let [i, o] = k.map_or([[0.0; 2]; 2], |k| [k.spatial_in, k.spatial_out]);
        let bent = i != [0.0; 2] || o != [0.0; 2];
        // (The types of its path: 5 and 2 are a bend, 0 and 2 a corner.)
        let kinds = match k {
            None => "5,4",
            Some(_) if bent => "5,2",
            Some(_) => "0,2",
        };
        write!(out, ",{kinds},{},{},{},{}", i[0], i[1], o[0], o[1]).expect("a string");
    }
    out
}

/// A number, never without its point: `100.`.
fn decimal(n: f64) -> String {
    let text = n.to_string();
    if text.contains('.') { text } else { text + "." }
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
