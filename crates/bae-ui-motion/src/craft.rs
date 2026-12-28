//! What the shell asks of the motion workspaces ([`bae_ui::Craft`]): the session's
//! selection, open compositions, playheads and preview.

use std::time::{Duration, Instant};

use bae_model::{PrimPath, PrimType, Stage, StageEvent, Time};
use bae_motion::query;
use bae_ui::Invocation;
use bae_ui::craft::{At, Craft, Opened, Part, Playback, Selection};
use bae_ui::pointers::PointerAt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::session::{SharedSession, WeakSession};

/// Which compositions were open when the project was saved, so opening it shows them
/// again (AE reopens the compositions whose Timeline panels were open, at their current
/// times). A project without a record (or whose recorded comps are gone) opens its first
/// composition.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct View {
    /// Open compositions (Timeline tabs) in tab order, with their current times.
    #[serde(default)]
    comps: Vec<OpenComp>,
    /// The composition shown in the viewer and the Timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<PrimPath>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct OpenComp {
    path: PrimPath,
    /// Current time (comp time, flicks).
    #[serde(default)]
    time: Time,
}

/// Weak: the registry is not what keeps the session, which owns the audio output.
struct MotionCraft(WeakSession);

impl SharedSession {
    /// This session for the shell; the module registers it.
    pub fn craft(&self) -> std::sync::Arc<dyn Craft> {
        std::sync::Arc::new(MotionCraft(self.downgrade()))
    }
}

impl MotionCraft {
    fn session(&self) -> Option<SharedSession> {
        self.0.upgrade()
    }

    fn ask<R: Default>(&self, f: impl FnOnce(&crate::Session) -> R) -> R {
        self.session().map(|s| f(&s.lock())).unwrap_or_default()
    }
}

impl Craft for MotionCraft {
    fn workspace(&self) -> &str {
        crate::menus::WORKSPACE
    }

    fn selection(&self) -> Selection {
        self.ask(|s| {
            let layers = s.selected_layers.iter().cloned().map(Part::Layer);
            let props = s.selected_props.iter().cloned();
            let keys = s.selected_keys.iter();
            let effects = s.selected_effects.iter().cloned().map(Part::Effect);
            let items = s.selected_items.iter().cloned().map(Part::Item);
            Selection {
                open: s.active_comp.clone(),
                time: s.active_comp.as_ref().map(|c| s.time(c)),
                parts: layers
                    .chain(props.map(|(path, attr)| Part::Property(path, attr)))
                    .chain(keys.map(|k| Part::Keyframe(k.path.clone(), k.attr.clone(), k.time)))
                    .chain(effects)
                    .chain(items)
                    .collect(),
            }
        })
    }

    fn open(&self) -> Vec<PrimPath> {
        self.ask(|s| s.open_comps.clone())
    }

    fn pointer(&self) -> Option<PointerAt> {
        self.ask(crate::Session::my_pointer)
    }

    fn changing(&self, within: Duration) -> Vec<(PrimPath, String)> {
        self.ask(|s| s.editing_props(within))
    }

    fn dragging(&self) -> Vec<Value> {
        self.ask(crate::Session::drag_samples)
            .iter()
            .filter_map(|sample| serde_json::to_value(sample).ok())
            .collect()
    }

    fn time_of(&self, stage: &Stage, prim: &PrimPath) -> Option<At> {
        let comp = query::owning_comp(stage, prim)?;
        let time = self.session()?.lock().time(&comp);
        Some(At {
            time,
            own: query::to_key_time(stage, prim, time),
        })
    }

    fn playback(&self) -> Playback {
        self.ask(|s| Playback {
            playing: s.is_playing(),
            next: s.playback_deadline(),
            every_picture: s.ordered_preview(),
            full_screen: s.fullscreen_preview(),
        })
    }

    fn set_refresh(&self, millihertz: Option<u32>) {
        if let Some(session) = self.session() {
            session.lock().set_preview_refresh(millihertz);
        }
    }

    fn frame_presented(&self, at: Instant) {
        if let Some(session) = self.session() {
            session.lock().frame_presented(at);
        }
    }

    fn show(&self, stage: &Stage, what: &PrimPath, time: Option<Time>) -> bool {
        let comp = stage
            .prim(what)
            .is_some_and(|p| p.is_a(&PrimType::COMP))
            .then(|| what.clone())
            .or_else(|| query::owning_comp(stage, what));
        let (Some(info), Some(session)) = (
            comp.and_then(|comp| query::comp_info(stage, &comp)),
            self.session(),
        ) else {
            return false;
        };
        let mut s = session.lock();
        s.open_comp(&info.path);
        if let Some(time) = time {
            s.set_time(&info, time);
        }
        if let Some(layer) = query::owning_layer(stage, what) {
            s.selected_layers = vec![layer];
            s.selected_props.clear();
            s.selected_keys.clear();
            s.selected_effects.clear();
        }
        true
    }

    fn stop(&self) {
        if let Some(session) = self.session() {
            session.lock().stop();
        }
    }

    fn prepare(&self, command: &mut Invocation) {
        let sets = matches!(command.id.as_str(), "attr.set_at" | "attr.set_many");
        if sets && self.ask(|s| s.auto_key) {
            command.params["auto_key"] = true.into();
        }
    }

    fn in_front(&self, front: bool) {
        // (The panels draw nothing while they are not shown, nor cache frames.)
        if !front && let Some(session) = self.session() {
            session.lock().stop();
        }
    }

    fn project_opened(&self, project: &Opened<'_>) {
        let Some(session) = self.session() else {
            return;
        };
        let (stage, view) = (project.stage, project.view.clone());
        if let Some(dialogs) = project.resources.get::<crate::SharedDialogs>() {
            let prefs = project
                .resources
                .get::<std::sync::Arc<bae_prefs::PrefsStore>>();
            let quiet =
                prefs.is_some_and(|prefs| prefs.current().bool("type.do_not_warn_missing_fonts"));
            let read = project.place.is_some() || project.from.is_some() || project.recovered;
            dialogs.check_project_fonts(stage, read && !quiet);
            // (What an After Effects project misses is in its own report.)
            let own = |place: &std::path::Path| {
                let extension = place.extension();
                !extension.is_some_and(|e| e.eq_ignore_ascii_case(bae_interop_ae::AEP_EXTENSION))
            };
            let own = project.place.is_some_and(own) || project.recovered;
            dialogs.check_project_footage(own);
        }
        crate::tracker::project_opened(project.resources);
        let saved = serde_json::from_value::<View>(Value::Object(view)).unwrap_or_default();
        session.replace_project();
        let mut s = session.lock();
        s.footage_project_dir = project
            .from
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_owned);
        let mut opened = false;
        for comp in &saved.comps {
            if let Some(info) = query::comp_info(stage, &comp.path) {
                s.open_comp(&comp.path);
                s.set_time(&info, comp.time);
                opened = true;
            }
        }
        match saved.active {
            Some(active) if opened && s.open_comps.contains(&active) => s.open_comp(&active),
            _ if opened => {}
            _ => {
                if let Some(first) = query::comps(stage).into_iter().next() {
                    s.open_comp(&first);
                }
            }
        }
    }

    fn save_view(&self, view: &mut Map<String, Value>) {
        let own = self.ask(|s| View {
            comps: s
                .open_comps
                .iter()
                .map(|c| OpenComp {
                    path: c.clone(),
                    time: s.time(c),
                })
                .collect(),
            active: s.active_comp.clone(),
        });
        view.remove("active");
        if let Ok(Value::Object(own)) = serde_json::to_value(own) {
            view.extend(own);
        }
    }

    fn tick(&self, stage: &Stage, now: Instant) -> Option<Duration> {
        let session = self.session()?;
        let mut s = session.lock();
        s.sync_playback(stage);
        s.tick(now);
        s.animate_peers(stage, now)
    }

    fn others_edited(&self, stage: &Stage, events: &[StageEvent], now: Instant) {
        if let Some(session) = self.session() {
            session.lock().peer_edits(stage, events, now);
        }
    }

    fn others_drag(&self, stage: &Stage, drags: &[Value], now: Instant) {
        let samples = drags
            .iter()
            .filter_map(|v| serde_json::from_value::<crate::DragSample>(v.clone()).ok());
        if let Some(session) = self.session() {
            session.lock().peer_drags(stage, samples, now);
        }
    }

    fn place_of(&self, stage: &Stage, who: &bae_ui::presence::Collaborator) -> Option<String> {
        Some(crate::presence::location(stage, who))
    }

    fn picture(&self) -> Option<u64> {
        self.ask(crate::Session::preview_pictures)
    }

    fn name_of(&self, stage: &Stage, prim: &PrimPath, attr: &str) -> Option<(String, String)> {
        let owner = query::owning_layer(stage, prim).unwrap_or_else(|| prim.clone());
        Some((
            query::display_name_of(stage, &owner),
            crate::attr_display_name(stage, prim, attr),
        ))
    }
}

#[cfg(test)]
mod tests {
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    use super::*;

    /// The playhead is that of the composition something is in, open in front or not, and in
    /// the time of its keyframes; what is in no composition has none.
    #[test]
    fn the_playhead_is_where_something_is() {
        let mut commands = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut commands);
        let mut stage = Stage::new();
        let user = AuthorId::new("user:test").unwrap();
        for (path, prim_type) in [
            ("/A", "Comp"),
            ("/A/layers", "Scope"),
            ("/A/layers/L", "Layer"),
            ("/A/layers/L/effects", "Scope"),
            ("/A/layers/L/effects/E", "Effect"),
            ("/B", "Comp"),
            ("/clip", "Clip"),
            ("/clip/E", "Effect"),
        ] {
            let new = json!({"path": path, "prim_type": prim_type});
            commands
                .execute(&mut stage, &user, "prim.create", new)
                .unwrap();
        }
        let late = bae_model::Value::Time(Time::from_seconds(1.0));
        let late = json!({"path": "/A/layers/L", "attr": "start_time", "value": late});
        commands
            .execute(&mut stage, &user, "attr.set", late)
            .unwrap();
        let path = |p: &str| PrimPath::new(p).unwrap();
        let session = SharedSession::default();
        let craft = session.craft();
        let effect = path("/A/layers/L/effects/E");
        assert_eq!(craft.time_of(&stage, &effect).unwrap().time, Time::ZERO);
        for (comp, at) in [("/A", 3.0), ("/B", 5.0)] {
            let info = query::comp_info(&stage, &path(comp)).unwrap();
            let mut s = session.lock();
            s.open_comp(&info.path);
            s.set_time(&info, Time::from_seconds(at));
        }
        let at = craft.time_of(&stage, &effect).unwrap();
        assert_eq!(
            (at.time, at.own),
            (Time::from_seconds(3.0), Time::from_seconds(2.0))
        );
        assert_eq!(craft.time_of(&stage, &path("/clip/E")), None);
    }
}
