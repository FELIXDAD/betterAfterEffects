//! Automate to Sequence: items one behind the other, or each at a marker, with transitions over
//! their cuts. How its window opens is in the reference; what comes of it was not measured.

use bae_model::{Command, CommandError, PrimPath, Time, Transaction};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::commands::{Edited, End, Part, TrimEnd, edit};
use crate::edits::{Guest, Put, Way};
use crate::query::{self, TrackKind};
use crate::transitions::{AddTransition, AddTransitionParams, Align, WhenShort};

pub struct Automate;

#[derive(Deserialize, JsonSchema)]
pub struct AutomateParams {
    pub sequence: PrimPath,
    pub items: Vec<Part>,
    /// Where the first one begins.
    pub at: Time,
    /// Each of them begins at one of these instead, and ends at the next one at the latest.
    #[serde(default)]
    pub times: Vec<Time>,
    /// The tracks their pictures and their sounds go on; without one they are left out.
    pub video: Option<PrimPath>,
    pub audio: Option<PrimPath>,
    #[serde(default)]
    pub mode: Way,
    /// How long stills are; five seconds when left out.
    pub still: Option<Time>,
    /// Two that follow each other have so much of the footage of both for a transition over their
    /// cut.
    #[serde(default)]
    pub overlap: Time,
    /// The names of the transitions over the cuts; none when left out.
    pub video_transition: Option<String>,
    pub audio_transition: Option<String>,
}

impl Command for Automate {
    type Params = AutomateParams;
    type Output = Edited;
    const ID: &'static str = "clip.automate";
    const TITLE: &'static str = "Automate to Sequence";
    const DESCRIPTION: &'static str = "Put items on a sequence's tracks one behind the other, or each at one of `times`, with transitions over the cuts between them.";

    fn run(&self, tx: &mut Transaction<'_>, p: AutomateParams) -> Result<Edited, CommandError> {
        let stage = tx.stage();
        let mut guests = Vec::new();
        for part in &p.items {
            let still = query::source(stage, &part.source).is_some_and(|s| s.duration.is_none());
            let ends = match (still, p.still) {
                (true, Some(long)) => (None, Some(long)),
                _ => (part.source_in, part.source_out),
            };
            let guest = Guest::of(stage, &p.sequence, &part.source, ends);
            let Some(guest) = guest else {
                let why = format!("{} cannot be a clip here", part.source);
                return Err(CommandError::Failed(why));
            };
            guests.push((guest, still));
        }
        let at_times = !p.times.is_empty();
        if at_times {
            guests.truncate(p.times.len());
        }
        if p.overlap > Time::ZERO && !at_times {
            // Half of it is kept back at every cut: the transition shows that.
            let half = Time(p.overlap.0 / 2);
            let last = guests.len().saturating_sub(1);
            for (i, (g, still)) in guests.iter_mut().enumerate() {
                let (head, tail) = (i > 0, i < last);
                let less = Time(half.0 * (i64::from(head) + i64::from(tail)));
                if *still || g.duration <= less + half {
                    continue;
                }
                if head {
                    g.source_in += half;
                }
                g.duration = g.duration - less;
            }
        }
        let made = edit(tx, &p.sequence, |draft| {
            let mut made = Vec::new();
            let mut at = p.at;
            for (i, (g, _)) in guests.iter().enumerate() {
                let start = p.times.get(i).copied().unwrap_or(at);
                let room = p.times.get(i + 1).map(|next| *next - start);
                let long = room.map_or(g.duration, |room| g.duration.min(room));
                let put = Put {
                    source: &g.source,
                    at: start,
                    source_in: g.source_in,
                    duration: long,
                    speed: g.speed,
                    video: p.video.as_ref().filter(|_| g.picture),
                    audio: p.audio.as_ref().filter(|_| g.sound),
                };
                if put.video.is_none() && put.audio.is_none() {
                    continue;
                }
                made.push(draft.put_source(&put, p.mode, true)?);
                at = start + long;
            }
            Ok(made)
        })?;
        for clip in made.iter().skip(1).flatten() {
            let Some(track) = clip.parent() else { continue };
            let all = query::clips(tx.stage(), &track);
            let own = all.iter().find(|c| c.path == *clip);
            let before = own.is_some_and(|own| {
                let start = own.place.start();
                all.iter().any(|c| c.place.end() == start)
            });
            let kind = query::tracks(tx.stage(), &p.sequence).into_iter();
            let kind = { kind }.find(|t| t.path == track).map(|t| t.kind);
            let name = match kind {
                Some(TrackKind::Audio) => p.audio_transition.clone(),
                _ => p.video_transition.clone(),
            };
            let Some(match_name) = name.filter(|_| before) else {
                continue;
            };
            let one = AddTransitionParams {
                ends: vec![TrimEnd {
                    clip: clip.clone(),
                    edge: End::In,
                }],
                match_name,
                duration: match p.overlap > Time::ZERO {
                    true => p.overlap,
                    false => Time::ONE_SECOND,
                },
                align: Align::Center,
                when_short: WhenShort::Repeat,
                own: false,
                values: Default::default(),
            };
            AddTransition.run(tx, one)?;
        }
        Ok(Edited {
            clips: made.into_iter().flatten().collect(),
            by: None,
        })
    }
}
