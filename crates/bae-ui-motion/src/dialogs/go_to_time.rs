//! Go to Time: AE's View ▸ Go to Time (Alt+Shift+J). The field starts with the
//! active comp's current time, selected; it takes a timecode, frames, AE's
//! shorthand (`2.` = 2 seconds) or an offset (`+10`, `-15` frames). The text
//! beside it shows what was typed as timecode and the timecode base. OK moves
//! the current time (view state, no undo step). A click on a number of the
//! Timeline's In and Out columns asks for that time the same way.

use bae_model::{PrimPath, Stage, Time};
use bae_motion::query::{self, CompInfo};
use bae_ui::Accessible as _;
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use egui::{Id, Ui};

use super::fields;
use crate::session::SharedSession;

/// The comp frame `text` names (a timecode, frames, `2.`, or an offset from
/// `current` such as `+10`), if it parses.
pub(crate) fn target(info: &CompInfo, current: i64, text: &str) -> Option<i64> {
    let fps = info.frame_rate.as_f64();
    let start = info.frame_rate.time_to_frame(info.display_start);
    let t = text.trim();
    let relative = t.starts_with('+') || t.starts_with('-');
    let n = bae_ui::widgets::TimeFormat::timecode(fps).parse(t)?;
    Some(if relative { current + n } else { n - start })
}

/// What takes the time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Of {
    /// The current time.
    Now,
    /// The in point of these layers: they move there.
    In(Vec<PrimPath>),
    /// The out point (their last frame, as the column shows it).
    Out(Vec<PrimPath>),
}

/// The open Go to Time dialog.
#[derive(Clone, Debug)]
pub struct GoToTime {
    of: Of,
    comp: PrimPath,
    /// Current frame when the dialog opened (offsets count from it).
    current: i64,
    pub text: String,
    focused: bool,
    format: Option<bae_ui::widgets::TimeFormat>,
}

impl GoToTime {
    pub(crate) fn new(stage: &Stage, session: &SharedSession) -> Option<Self> {
        let s = session.lock();
        let comp = s.active_comp.clone()?;
        let info = query::comp_info(stage, &comp)?;
        let current = info.frame_rate.time_to_frame(s.time(&comp));
        let style = crate::common::TimeStyle::read(stage);
        let format = style.frames.then(|| {
            style.frame_format(
                info.frame_rate.as_f64(),
                Some(info.frame_rate.time_to_frame(info.display_start)),
            )
        });
        Some(GoToTime {
            of: Of::Now,
            format,
            text: format.map_or_else(|| shown(&info, current), |fmt| fmt.format(current)),
            comp,
            current,
            focused: false,
        })
    }

    /// Layer In Time and Layer Out Time: `current` is where the first one's is.
    pub(crate) fn of_layers(info: &CompInfo, of: Of, current: Time) -> Self {
        let current = info.frame_rate.time_to_frame(current);
        GoToTime {
            of,
            comp: info.path.clone(),
            text: shown(info, current),
            format: None,
            current,
            focused: false,
        }
    }

    fn target(&self, info: &CompInfo) -> Option<i64> {
        if let Some(fmt) = self.format
            && !self.text.trim().starts_with(['+', '-'])
        {
            return fmt.parse(&self.text);
        }
        target(info, self.current, &self.text)
    }

    /// Draw the dialog; returns whether it stays open.
    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
    ) -> bool {
        let Some(info) = query::comp_info(cx.stage, &self.comp) else {
            return false;
        };
        let id = Id::new("bae-ui-motion.go-to-time");
        let title = tr(match self.of {
            Of::Now => "Go to Time",
            Of::In(_) => "Layer In Time",
            Of::Out(_) => "Layer Out Time",
        });
        let shown = dialog::window(ctx, id, title, |ui| self.body(ui, id, &info));
        let outcome = match shown {
            Some(o) => o,
            None if dialog::closed_by_title_bar(ctx, id) => Outcome::Cancel,
            None => Outcome::None,
        };
        match outcome {
            Outcome::None => true,
            Outcome::Cancel => false,
            Outcome::Ok => {
                if let Some(frame) = self.target(&info) {
                    let t: Time = info.frame_rate.frame_to_time(frame);
                    let (Of::In(layers) | Of::Out(layers)) = &self.of else {
                        session.lock().set_time(&info, t);
                        return false;
                    };
                    let id = match self.of {
                        Of::In(_) => crate::actions::ids::MOVE_IN,
                        _ => crate::actions::ids::MOVE_OUT,
                    };
                    let (stage, one) = (cx.stage, info.frame_duration());
                    cx.one_step(|cx| {
                        for l in layers {
                            crate::actions::edge_to_time(cx, stage, l, id, t, one);
                        }
                    });
                }
                false
            }
        }
    }

    fn body(&mut self, ui: &mut Ui, id: Id, info: &CompInfo) -> Outcome {
        fields::rows(ui);
        ui.set_width(334.0);
        let target = self.target(info);
        dialog::frame(ui, |ui| {
            dialog::line(ui, 20.0, |ui| {
                let field = ui
                    .add(fields::time_text(&mut self.text).id(id.with("time")))
                    .labeled(egui::WidgetType::TextEdit, tr("Time Input"));
                // AE opens it with the time selected.
                if !std::mem::replace(&mut self.focused, true) {
                    field.request_focus();
                }
                dialog::select_on_entry(&field, &self.text);
                ui.add_space(4.0);
                let base = bae_ui::widgets::timecode_base(info.frame_rate.as_f64());
                let is = target.map_or_else(String::new, |f| {
                    self.format
                        .map_or_else(|| shown(info, f), |fmt| fmt.format(f))
                });
                ui.label(
                    tr("is {time}  Base {base}")
                        .replace("{time}", &is)
                        .replace("{base}", &base.to_string()),
                );
            });
        });
        fields::buttons(ui, target.is_some())
    }
}

/// `frame` as AE shows it in the comp (its start timecode applied).
fn shown(info: &CompInfo, frame: i64) -> String {
    let start = info.frame_rate.time_to_frame(info.display_start);
    bae_ui::widgets::timecode(frame + start, info.frame_rate.as_f64())
}

/// English strings of Go to Time (i18n completeness test).
#[cfg(test)]
pub(crate) const STRINGS: &[&str] = &[
    "Go to Time",
    "Layer In Time",
    "Layer Out Time",
    "Time Input",
    "is {time}  Base {base}",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_times_read_like_ae() {
        let mut stage = Stage::new();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let out = reg
            .execute(
                &mut stage,
                &author,
                "comp.create",
                serde_json::json!({"width": 64, "height": 64, "frame_rate": 30.0}),
            )
            .unwrap()
            .output;
        let comp = PrimPath::new(out["path"].as_str().unwrap()).unwrap();
        let info = query::comp_info(&stage, &comp).unwrap();
        let mut g = GoToTime {
            of: Of::Now,
            comp,
            current: 30,
            text: String::new(),
            focused: true,
            format: None,
        };
        let mut at = |text: &str| {
            g.text = text.into();
            g.target(&info)
        };
        assert_eq!(at("0:00:02:00"), Some(60));
        assert_eq!(at("215"), Some(75), "digits pair up from the right");
        assert_eq!(at("2."), Some(60), "2 seconds");
        assert_eq!(at("+10"), Some(40), "10 frames after the current time");
        assert_eq!(at("-15"), Some(15));
        assert_eq!(at("x"), None);
    }
}
