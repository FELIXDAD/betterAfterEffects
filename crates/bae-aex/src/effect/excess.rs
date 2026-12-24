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

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{Keyframe, PrimPath, Time};
    use bae_render::RenderEffect;
    use bae_render::effect::ParameterKey;

    fn keys(id: u32, last: f64, expression: Option<&str>) -> ParameterKeys {
        let key = |second: f64, value: f64| ParameterKey {
            time: Time::from_seconds(second),
            keyframe: Keyframe::linear(Value::Float(value)),
        };
        ParameterKeys {
            id,
            keys: vec![key(0.0, 1.0), key(5.0, last)],
            spatial: false,
            expression: expression.map(str::to_owned),
        }
    }

    /// Asks for a frame with parameters 1 and 2 of `values`, the ones of `keys` animated:
    /// whether the plug-in was asked.
    struct Asks(Known);

    impl Asks {
        fn ask(&self, values: [f64; 2], keys: &[ParameterKeys], document: u64, side: i32) -> bool {
            let effect = RenderEffect {
                path: PrimPath::new("/comp/layers/a/effects/fx").unwrap(),
                effect: "TEST".into(),
                enabled: true,
                params: (1..).zip(values.map(Value::Float)).collect(),
            };
            let params = EffectParams {
                parameter_keys: keys,
                document,
                ..EffectParams::new(&effect)
            };
            let mut asked = false;
            let answer = self.0.keep_from(&params, IRect::new(0, 0, side, side), || {
                asked = true;
                Err::<(), _>(RunnerError::TooMuchMemory(12 << 30).to_string())
            });
            assert!(RunnerError::memory_taken(&answer.unwrap_err()) == Some("12.0 GB"));
            asked
        }
    }

    /// The same settings are not tried again, at other times and in other pictures of that
    /// size neither; others are, and a much smaller picture.
    #[test]
    fn what_took_too_much_memory_is_not_tried_again() {
        let asks = Asks(Known::default());
        assert!(asks.ask([1.0, 2.0], &[], 7, 100));
        assert!(!asks.ask([1.0, 2.0], &[], 8, 100));
        assert!(!asks.ask([1.0, 2.0], &[], 7, 200));
        assert!(!asks.ask([1.0, 2.0], &[], 7, 80));
        assert!(asks.ask([1.0, 2.0], &[], 7, 50));
        // (As little is too much now.)
        assert!(!asks.ask([1.0, 2.0], &[], 7, 50));
        assert!(asks.ask([1.0, 3.0], &[], 7, 100));

        // Animated: another value at another time, the same settings.
        let animated = [keys(2, 9.0, None)];
        assert!(asks.ask([1.0, 4.0], &animated, 7, 100));
        assert!(!asks.ask([1.0, 5.0], &animated, 7, 100));
        assert!(asks.ask([1.0, 5.0], &[keys(2, 8.0, None)], 7, 100));
        // An expression reads what it likes of the project.
        let driven = [keys(2, 9.0, Some("thisComp.layer(1).opacity"))];
        assert!(asks.ask([1.0, 4.0], &driven, 7, 100));
        assert!(!asks.ask([1.0, 6.0], &driven, 7, 100));
        assert!(asks.ask([1.0, 6.0], &driven, 8, 100));
    }

    /// What fails for another reason is asked for again.
    #[test]
    fn other_errors_are_no_excess() {
        let known = Known::default();
        let effect = RenderEffect {
            path: PrimPath::new("/comp/layers/a/effects/fx").unwrap(),
            effect: "TEST".into(),
            enabled: true,
            params: Vec::new(),
        };
        let params = EffectParams::new(&effect);
        let mut asked = 0;
        for _ in 0..2 {
            let _ = known.keep_from(&params, IRect::new(0, 0, 9, 9), || {
                asked += 1;
                Err::<(), _>("the plug-in crashed (SIGSEGV)".to_owned())
            });
        }
        assert_eq!(asked, 2);
    }
}
