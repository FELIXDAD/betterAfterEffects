//! Make Subclip and Edit Subclip: what they say, and what of it goes into the command. How they
//! open is PR-SUBCLIP-101 and PR-EDIT-SUBCLIP-101.

use std::collections::HashSet;

use bae_edit::Timeline;
use bae_model::{FrameRate, PrimPath, PrimType, Stage, Time};
use bae_ui::tr;
use bae_ui_panels::table::{Value, Values, Window};
use serde_json::{Value as Json, json};

use super::Said;
use crate::subclips::{Asked, EDIT_WINDOW, MAKE_WINDOW};
use crate::timecode::{timecode, typed};

pub(super) fn is(window: &Window) -> bool {
    matches!(window.id, MAKE_WINDOW | EDIT_WINDOW)
}

/// What the window is about while it is open.
#[derive(Default)]
pub(super) struct About {
    asked: Option<Asked>,
    rate: Option<FrameRate>,
    /// The number of the source's first frame.
    zero: Time,
    /// Where the subclip begins and ends as it is typed.
    now: (Time, Time),
}

/// `Clip.Subclip001`, or the next number that is free.
fn free_name(stage: &Stage, item: &PrimPath) -> String {
    let all = stage.prims_of(&PrimType::ASSET);
    let all = all.iter();
    let known: HashSet<String> = all.map(|p| crate::name_of(stage, p)).collect();
    let own = format!("{}{}", crate::name_of(stage, item), tr(".Subclip"));
    let mut names = (1..).map(|n| format!("{own}{n:03}"));
    names.find(|n| !known.contains(n)).unwrap_or(own)
}

impl About {
    fn rate(&self) -> FrameRate {
        self.rate.unwrap_or(FrameRate::FPS_25)
    }

    pub fn opens(
        &mut self,
        stage: &Stage,
        asked: Option<Asked>,
        window: &str,
        values: &mut Values,
    ) {
        // (Nobody asked again: it says what it said at first.)
        if asked.is_some() {
            self.asked = asked;
        }
        let Some(Asked { item, ends }) = self.asked.clone() else {
            return;
        };
        self.now = ends;
        let source = bae_edit::query::source(stage, &item);
        let all = Timeline::read(stage, &item).map(|t| t.sequence);
        self.rate = all.as_ref().map(|s| s.frame_rate);
        self.zero = all.map_or(Time::ZERO, |s| s.start_timecode);
        if window == MAKE_WINDOW {
            values.insert("name", Value::Text(free_name(stage, &item)));
            values.insert("restrict", Value::On(true));
            return;
        }
        let long = source.as_ref().and_then(|s| s.duration).unwrap_or(ends.1);
        let bound = source.is_some_and(|s| s.bound);
        let rate = self.rate();
        let said = |line: &str, t: Time| Value::Text(tr(line).replace("{}", &timecode(rate, t)));
        let last = self.zero + long - rate.frame_duration();
        values.extend([
            ("all_start", said("{}", self.zero)),
            ("all_end", said("End: {}", last)),
            ("all_long", said("Duration: {}", long)),
            ("restrict", Value::On(bound)),
            ("to_source", Value::On(false)),
        ]);
        self.says(values);
    }

    /// The times as they are now: the end is the last frame that is seen.
    fn says(&self, values: &mut Values) {
        let (rate, (from, to)) = (self.rate(), self.now);
        let first = self.asked.as_ref().map_or(self.now, |a| a.ends);
        let said = |t: Time| Value::Text(timecode(rate, t));
        let long = tr("Duration: {}").replace("{}", &timecode(rate, to - from));
        values.extend([
            ("start", said(from + self.zero)),
            ("end", said(to + self.zero - rate.frame_duration())),
            ("start_by", said(from - first.0)),
            ("end_by", said(to - first.1)),
            ("long", Value::Text(long)),
        ]);
    }

    /// A time was typed: the others follow. One that is none is what it was again.
    pub fn changed(&mut self, control: &str, values: &mut Values) {
        let text = values.get(control).and_then(Value::text);
        let text = text.unwrap_or_default().to_owned();
        let (rate, frame) = (self.rate(), self.rate().frame_duration());
        let first = self.asked.as_ref().map_or(self.now, |a| a.ends);
        let at = |now: Time| typed(rate, &text, now, self.zero);
        let by = |now: Time| typed(rate, &text, now, Time::ZERO);
        match control {
            "start" => self.now.0 = at(self.now.0).unwrap_or(self.now.0),
            "end" => {
                let last = self.now.1 - frame;
                self.now.1 = at(last).unwrap_or(last) + frame;
            }
            // (How far it is from where it was, a sign or not.)
            "start_by" => {
                let by = by(Time::ZERO).unwrap_or(self.now.0 - first.0);
                self.now.0 = first.0 + by;
            }
            "end_by" => {
                let by = by(Time::ZERO).unwrap_or(self.now.1 - first.1);
                self.now.1 = first.1 + by;
            }
            _ => return,
        }
        self.now.0 = self.now.0.max(Time::ZERO);
        self.says(values);
    }

    pub fn runs(&self, window: &str, said: &Said<'_>) -> Option<Json> {
        let item = &self.asked.as_ref()?.item;
        let (from, to) = self.now;
        if from >= to {
            return None;
        }
        let restrict = said.on("restrict");
        if window == MAKE_WINDOW {
            let name = said.text("name").trim();
            return (!name.is_empty()).then(|| {
                json!({"source": item, "from": from, "to": to, "name": name, "restrict": restrict})
            });
        }
        Some(json!({
            "item": item, "from": from, "to": to, "restrict": restrict,
            "to_source": said.on("to_source"),
        }))
    }
}
