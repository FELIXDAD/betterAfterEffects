//! What makes a recording clearer: less noise, softer s sounds, less echo. BAE's own; After
//! Effects has none of them, so only clips get them ([`crate::premiere::repairs`]).
use super::*;

pub(crate) fn all() -> [Builtin; 3] {
    let one = |match_name: &str, name: &str, slug: &str, zh: &str| {
        let all = [0.0, 100.0];
        let builder = DefBuilder::new(match_name, name, "Audio")
            .slider(1, "Amount", "数量", 50.0, all, all, 0, "percent");
        audio_control(slug, zh, builder, &[])
    };
    [
        one("BAE DeNoise", "DeNoise", "denoise", "降噪"),
        one("BAE DeEsser", "DeEsser", "deesser", "消除齿音"),
        one("BAE DeReverb", "DeReverb", "dereverb", "减少混响"),
    ]
}
