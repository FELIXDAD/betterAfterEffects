//! The controls plug-ins draw themselves, between Effect Controls, which shows
//! them, and the thread that asks the plug-ins ([`super::dialog::run`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

pub use bae_aex_host::ui::{
    Align, DrawCmd, HANDLES, Info, Interface, Modifiers, Over, PathEl, Rgba, UiAnswer, UiEvent,
    UiEventKind, Window,
};
use bae_model::PrimPath;
use parking_lot::Mutex;

use super::AexEffect;

impl AexEffect {
    /// The size the plug-in wants for the control it draws itself for parameter
    /// `id`, in points; `None`: that one is a usual one.
    pub fn own_control(&self, id: u32) -> Option<[f32; 2]> {
        let param = self.params.iter().find(|p| p.disk_id.0 == id)?;
        let (width, height) = param.custom_ui_size.filter(|_| self.caps.custom_ui)?;
        (height > 0).then(|| [width, height].map(f32::from))
    }

    /// The plug-in may draw handles over the picture ([`HANDLES`]).
    pub fn may_draw_handles(&self) -> bool {
        self.caps.custom_ui
    }
}

/// A control: its effect, its parameter's disk id (or [`HANDLES`]) and the
/// panel it is in.
type Control = (PrimPath, u32, u64);

/// What a plug-in answered last. An error: it did not draw it.
pub type Answer = Result<Arc<UiAnswer>, String>;

/// The last answer about each control, and its number.
static ANSWERS: Mutex<Option<HashMap<Control, (u64, Answer)>>> = Mutex::new(None);

/// A plug-in answered an event on the control `param` of `effect` in `panel`.
pub fn answered(effect: PrimPath, param: u32, panel: u64, answer: Result<UiAnswer, String>) {
    static NUMBER: AtomicU64 = AtomicU64::new(1);
    let mut answers = ANSWERS.lock();
    let answers = answers.get_or_insert_default();
    // Of effects that are not shown any more.
    if answers.len() > 100 {
        answers.clear();
    }
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    answers.insert((effect, param, panel), (number, answer.map(Arc::new)));
}

/// The last answer, unless its number is `seen`, which it then is.
pub fn new_answer(effect: &PrimPath, param: u32, panel: u64, seen: &mut u64) -> Option<Answer> {
    let answers = ANSWERS.lock();
    let (number, answer) = answers.as_ref()?.get(&(effect.clone(), param, panel))?;
    (std::mem::replace(seen, *number) != *number).then(|| answer.clone())
}

/// A colour a plug-in waits for.
struct Picking {
    title: String,
    from: Rgba,
    answer: Sender<Option<Rgba>>,
    /// When the panel last showed it.
    shown: Instant,
    number: u64,
}

static PICKING: Mutex<Option<Picking>> = Mutex::new(None);

/// How long the panel may be away before the plug-in's question is over: it is
/// closed, or shows nothing.
const AWAY: Duration = Duration::from_secs(3);

/// Waits until the user picked a colour for a plug-in; `None`: they did not.
pub(super) fn pick(title: &str, from: Rgba) -> Option<Rgba> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let (answer, picked) = channel();
    *PICKING.lock() = Some(Picking {
        title: title.to_owned(),
        from,
        answer,
        shown: Instant::now(),
        number: NUMBER.fetch_add(1, Ordering::Relaxed),
    });
    loop {
        match picked.recv_timeout(Duration::from_millis(200)) {
            Ok(color) => return color,
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {
                let mut picking = PICKING.lock();
                if picking.as_ref().is_some_and(|p| p.shown.elapsed() > AWAY) {
                    *picking = None;
                    return None;
                }
            }
        }
    }
}

/// The colour a plug-in waits for: which question it is, its title and the
/// colour to start from. For the panel, in every frame.
pub fn picking() -> Option<(u64, String, Rgba)> {
    let mut picking = PICKING.lock();
    let picking = picking.as_mut()?;
    picking.shown = Instant::now();
    Some((picking.number, picking.title.clone(), picking.from))
}

/// The user picked it, or cancelled.
pub fn picked(color: Option<Rgba>) {
    if let Some(picking) = PICKING.lock().take() {
        let _ = picking.answer.send(color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_gets_its_last_answer_once() {
        let effect = PrimPath::new("/Comp/Layer/fx_answers").unwrap();
        let mut seen = 0;
        assert!(new_answer(&effect, 3, 1, &mut seen).is_none());
        let drag = |drag| {
            Ok(UiAnswer {
                drag,
                ..UiAnswer::default()
            })
        };
        answered(effect.clone(), 3, 1, drag(false));
        answered(effect.clone(), 3, 1, drag(true));
        // Another panel shows the same effect at another size.
        answered(effect.clone(), 3, 2, drag(false));
        assert!(new_answer(&effect, 3, 1, &mut seen).unwrap().unwrap().drag);
        assert!(new_answer(&effect, 3, 1, &mut seen).is_none());
        answered(effect.clone(), 3, 1, Err("gone".into()));
        assert!(new_answer(&effect, 3, 1, &mut seen).unwrap().is_err());
    }

    #[test]
    fn a_plug_in_gets_the_colour_the_user_picks() {
        let asked = std::thread::spawn(|| pick("Stop", [0.1, 0.2, 0.3, 1.0]));
        let (_, title, from) = loop {
            if let Some(asked) = picking() {
                break asked;
            }
            std::thread::yield_now();
        };
        assert_eq!((title.as_str(), from), ("Stop", [0.1, 0.2, 0.3, 1.0]));
        picked(Some([1.0; 4]));
        assert_eq!(asked.join().unwrap(), Some([1.0; 4]));
        assert!(picking().is_none());
    }
}
