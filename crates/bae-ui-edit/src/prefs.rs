//! What the user set in Preferences, as far as the program goes by it. It is kept with the
//! settings of all programs, in a part of its own; what is as it was at first is not written.

use std::sync::Arc;

use bae_app::Resources;
use bae_edit::query;
use bae_model::{FrameRate, PrimPath, Stage, Time};
use bae_prefs::PrefsStore;
use bae_ui::PanelContext;
use bae_ui_panels::table::{Value, Values};
use serde_json::{Map, Value as Json, json};

pub(crate) const WINDOW: &str = "pr.preferences";
pub(crate) const OPEN: &str = "edit.preferences";
pub(crate) const SET: &str = "edit.set_preferences";
/// Whose settings they are.
const PACK: &str = "pr";

/// Every page the menu has, in their order.
pub(crate) const PAGES: [&str; 17] = [
    "general",
    "appearance",
    "audio",
    "audio_hardware",
    "auto_save",
    "color",
    "control_surface",
    "graphics",
    "labels",
    "media",
    "media_analysis_and_transcription",
    "media_cache",
    "memory",
    "playback",
    "plugins",
    "timeline",
    "trim",
];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Prefs {
    values: Values,
    /// The version of the settings they are of.
    version: Option<u64>,
}

/// What there is at first (PR-PREFERENCES-113, 115 and 116). A wheel goes through the time on
/// Windows; on a Mac two fingers go both ways, and a wheel up and down.
fn usual() -> Values {
    let text = |v: &str| Value::Text(v.to_owned());
    let wheel = match cfg!(target_os = "macos") {
        true => "vertical",
        false => "horizontal",
    };
    Values::from([
        ("large_step", Value::Number(6.0)),
        ("preroll", Value::Number(3.0)),
        ("postroll", Value::Number(2.0)),
        ("many", Value::Number(5.0)),
        ("video_transition", Value::Number(25.0)),
        ("video_transition_in", text("frames")),
        ("audio_transition", Value::Number(1.0)),
        ("still_duration", Value::Number(5.0)),
        ("still_in", text("seconds")),
        ("auto_scroll", text("page")),
        ("wheel", text(wheel)),
        ("at_end", Value::On(true)),
        ("large_frames", Value::Number(5.0)),
    ])
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            values: usual(),
            version: None,
        }
    }
}

fn read(value: &Json) -> Option<Value> {
    Some(match value {
        Json::Number(n) => Value::Number(n.as_f64()?),
        Json::Bool(on) => Value::On(*on),
        Json::String(text) => Value::Text(text.clone()),
        _ => return None,
    })
}

impl Prefs {
    /// Takes over what was changed since.
    pub fn follow(&mut self, resources: &Resources) {
        let Some(store) = resources.get::<Arc<PrefsStore>>() else {
            return;
        };
        let version = store.generation();
        if self.version == Some(version) {
            return;
        }
        self.version = Some(version);
        self.values = usual();
        if let Some(all) = store.current().pack(PACK) {
            self.take(all);
        }
    }

    fn take(&mut self, all: &Map<String, Json>) {
        for (id, own) in &mut self.values {
            let new = all.get(*id).and_then(read);
            // (One of another kind is of another version of the program.)
            let same = |v: &Value| std::mem::discriminant(v) == std::mem::discriminant(own);
            if let Some(new) = new.filter(same) {
                *own = new;
            }
        }
    }

    /// Those that do something.
    pub fn has(id: &str) -> bool {
        usual().contains_key(id)
    }

    pub fn all(&self) -> &Values {
        &self.values
    }

    pub fn number(&self, id: &str) -> f64 {
        self.values.get(id).and_then(Value::number).unwrap_or(0.0)
    }

    pub fn text(&self, id: &str) -> &str {
        self.values
            .get(id)
            .and_then(Value::text)
            .unwrap_or_default()
    }

    pub fn on(&self, id: &str) -> bool {
        self.values.get(id) == Some(&Value::On(true))
    }

    pub fn seconds(&self, id: &str) -> Time {
        Time::from_seconds(self.number(id).max(0.0))
    }

    /// A length that is said in frames or in seconds.
    fn long(&self, id: &str, unit: &str, rate: FrameRate) -> Time {
        match self.text(unit) {
            "frames" => rate.frame_to_time(self.number(id).max(1.0) as i64),
            _ => self.seconds(id).max(rate.frame_duration()),
        }
    }

    /// How long a transition is that nobody said a length for.
    pub fn fade(&self, sound: bool, rate: FrameRate) -> Time {
        match sound {
            true => self.seconds("audio_transition").max(rate.frame_duration()),
            false => self.long("video_transition", "video_transition_in", rate),
        }
    }

    /// The in and the out point of an item for a new clip: what has no length gets the one of
    /// stills.
    pub fn ends(
        &self,
        stage: &Stage,
        item: &PrimPath,
        (from, to): (Option<Time>, Option<Time>),
        rate: FrameRate,
    ) -> (Option<Time>, Option<Time>) {
        let still = query::source(stage, item).is_some_and(|s| s.duration.is_none());
        if to.is_some() || !still {
            return (from, to);
        }
        let begins = from.unwrap_or(Time::ZERO);
        let long = self.long("still_duration", "still_in", rate);
        (from, Some(begins + long))
    }
}

/// Opens the window at a page.
pub(crate) fn open(asks: &mut Option<f64>, cx: &mut PanelContext<'_>, params: &Json) {
    let page = params["page"].as_str().unwrap_or_default();
    let page = PAGES.iter().position(|p| *p == page).unwrap_or(0);
    *asks = Some(page as f64);
    cx.invoke(WINDOW);
}

/// What the window says, but for what does nothing yet.
pub(crate) fn said(values: &Map<String, Json>) -> Json {
    let own = values.iter().filter(|(id, _)| Prefs::has(id));
    let own: Map<String, Json> = own.map(|(id, v)| (id.clone(), v.clone())).collect();
    json!({ "values": own })
}

/// Keeps what the window said.
pub(crate) fn set(cx: &mut PanelContext<'_>, params: &Json) {
    let (Some(store), Some(new)) = (
        cx.resources.get::<Arc<PrefsStore>>().cloned(),
        params["values"].as_object(),
    ) else {
        return;
    };
    let usual = usual();
    let mut all = (*store.current()).clone();
    for (id, value) in new {
        let first = usual.get(id.as_str());
        let as_first = first.is_some_and(|first| read(value).as_ref() == Some(first));
        all.set_pack(PACK, id, (!as_first).then(|| value.clone()));
    }
    if let Err(why) = store.set(all) {
        cx.notice(why.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_set_is_kept() {
        let mut resources = Resources::default();
        let store = Arc::new(PrefsStore::new(Default::default()));
        resources.insert(store.clone());
        let mut prefs = Prefs::default();
        prefs.follow(&resources);
        let rate = FrameRate::FPS_25;
        assert_eq!(prefs.fade(false, rate), Time::ONE_SECOND);
        assert_eq!(prefs.number("many"), 5.0);

        let mut all = (*store.current()).clone();
        for (id, value) in [
            ("video_transition", json!(12)),
            ("audio_transition", json!(0.5)),
            ("many", json!(10)),
            // (Not what it is at all.)
            ("at_end", json!("never")),
            ("of_tomorrow", json!(1)),
        ] {
            all.set_pack(PACK, id, Some(value));
        }
        store.set(all).unwrap();
        prefs.follow(&resources);
        assert_eq!(prefs.fade(false, rate), rate.frame_to_time(12));
        assert_eq!(prefs.fade(true, rate), Time::from_seconds(0.5));
        assert!(prefs.number("many") == 10.0 && prefs.on("at_end"));
        // As at first again: nothing of it is kept.
        let mut all = (*store.current()).clone();
        all.set_pack(PACK, "many", None);
        assert!(all.pack(PACK).unwrap().get("many").is_none());
        store.set(all).unwrap();
        prefs.follow(&resources);
        assert_eq!(prefs.number("many"), 5.0);
    }
}
