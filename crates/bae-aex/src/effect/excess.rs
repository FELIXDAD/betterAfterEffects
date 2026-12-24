//! What a plug-in took too much memory for ([`bae_aex_host::memory`]): BAE does not ask
//! it for the same again, which would take as much once more, for every frame.

use bae_aex_host::ipc::RunnerError;
use bae_model::Value;
use bae_render::effect::ParameterKeys;
use bae_render::{EffectParams, IRect};
use parking_lot::Mutex;

/// So many are known at most.
const MOST: usize = 64;

/// The settings a plug-in took too much memory with.
#[derive(Default)]
pub(super) struct Known {
    settings: Mutex<Vec<Excess>>,
    /// It did when it was asked about its controls: it is not asked any more.
    pub controls: std::sync::atomic::AtomicBool,
}

struct Excess {
    /// The parameters without keyframes or expression.
    values: Vec<(u32, Value)>,
    keys: Vec<ParameterKeys>,
    /// The project's state, where an expression may read anything of it.
    document: Option<u64>,
    /// How large the picture was.
    pixels: u64,
    /// The error.
    why: String,
}

impl Known {
    /// `ask`s the plug-in for something of a picture that covers `rect`, but not with
    /// settings it took too much memory with before: at no time, as others of the same
    /// settings are no better, and only for a picture less than half as large.
    pub(super) fn keep_from<T>(
        &self,
        params: &EffectParams<'_>,
        rect: IRect,
        ask: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let pixels = u64::from(rect.width()) * u64::from(rect.height());
        let same = |e: &&Excess| pixels.saturating_mul(2) > e.pixels && e.is_of(params);
        if let Some(known) = self.settings.lock().iter().find(same) {
            return Err(known.why.clone());
        }
        let answer = ask();
        if let Err(why) = &answer
            && RunnerError::memory_taken(why).is_some()
        {
            let mut known = self.settings.lock();
            // (Asked while it drew, it is known already.)
            known.retain(|e| !e.is_of(params));
            if known.len() == MOST {
                known.remove(0);
            }
            known.push(Excess::new(params, pixels, why.clone()));
        }
        answer
    }
}

impl Excess {
    fn new(params: &EffectParams<'_>, pixels: u64, why: String) -> Self {
        Excess {
            values: still(params).cloned().collect(),
            keys: params.parameter_keys.to_vec(),
            document: document(params),
            pixels,
            why,
        }
    }

    fn is_of(&self, params: &EffectParams<'_>) -> bool {
        self.document == document(params)
            && self.keys == params.parameter_keys
            && self.values.iter().eq(still(params))
    }
}

/// The values that are the same at every time.
fn still<'a>(params: &'a EffectParams<'_>) -> impl Iterator<Item = &'a (u32, Value)> {
    let moves = |id: u32| params.parameter_keys.iter().any(|k| k.id == id);
    let values = params.effect.params.iter();
    values.filter(move |(id, _)| !moves(*id))
}

fn document(params: &EffectParams<'_>) -> Option<u64> {
    let expression = params.parameter_keys.iter().any(|k| k.expression.is_some());
    expression.then_some(params.document)
}
