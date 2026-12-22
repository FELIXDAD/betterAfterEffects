use bae_model::{PrimPath, Stage};
use bae_motion::query;
use std::collections::HashSet;

/// A scene can stay in use for edits outside its entire dependency graph.
/// Time-specific decisions still belong to the frame cache. Built on the
/// evaluator thread, shared between consecutive ordinary value edits.
#[derive(Default)]
pub(super) struct Reads {
    comps: HashSet<PrimPath>,
    disabled: HashSet<PrimPath>,
    pub(super) dynamic: bool,
}

impl Reads {
    pub(super) fn collect(stage: &Stage, root: &PrimPath) -> Self {
        let mut r = Self::default();
        let mut todo = vec![root.clone()];
        while let Some(comp) = todo.pop() {
            if r.comps.insert(comp.clone()) {
                todo.extend(query::child_comps(stage, &comp));
            }
        }
        r.dynamic = stage.attached_projects().next().is_some();
        // A disabled layer can still be a parent, matte, light source or
        // effect input, including for a layer that only shows later.
        let mut referenced = HashSet::new();
        for l in stage.sublayers() {
            for p in l.paths() {
                let Some(spec) = l.spec(p) else {
                    continue;
                };
                if !r.comps.iter().any(|c| c.is_prefix_of(p)) {
                    continue;
                }
                if dynamic_spec(spec) || !spec.references.is_empty() {
                    r.dynamic = true;
                }
                if spec.attrs.contains_key("enabled")
                    && query::is_layer(stage, p)
                    && query::attr_spec(stage, p, "enabled").is_some_and(|a| {
                        !a.is_animated()
                            && a.expression.is_none()
                            && a.value == Some(bae_model::Value::Bool(false))
                    })
                {
                    r.disabled.insert(p.clone());
                }
                for a in spec.attrs.values() {
                    for v in a.value.iter().chain(a.keyframes.values().map(|k| &k.value)) {
                        if let Some(p) = v.as_prim_ref() {
                            referenced.insert(p.clone());
                        }
                    }
                }
            }
        }
        for p in referenced {
            if let Some(layer) = query::owning_layer(stage, &p) {
                r.disabled.remove(&layer);
            }
            if query::owning_comp(stage, &p).is_some_and(|c| !r.comps.contains(&c)) {
                r.dynamic = true;
            }
        }
        r
    }

    pub(super) fn unrelated(&self, stage: &Stage, c: &bae_model::Change) -> bool {
        if self.dynamic {
            return false;
        }
        let outside = |p| query::owning_comp(stage, p).is_some_and(|c| !self.comps.contains(&c));
        if let bae_model::Change::PrimMoved { from, to } = c {
            return outside(from) && outside(to);
        }
        if outside(c.path()) {
            return true;
        }
        let bae_model::Change::AttrChanged { path, attr, .. } = c else {
            return false;
        };
        !bae_render::Dependency::SWITCHES.contains(&attr.as_str())
            && !self.disabled.is_empty()
            && query::owning_layer(stage, path).is_some_and(|l| self.disabled.contains(&l))
    }

    /// Structural changes, links, switches and new expressions can change
    /// the graph. A numeric drag cannot.
    pub(super) fn stable(&self, stage: &Stage, events: &[bae_model::StageEvent]) -> bool {
        !self.dynamic
            && events.iter().flat_map(|e| &e.changes).all(|c| {
                let bae_model::Change::AttrChanged { path, attr, .. } = c else {
                    return false;
                };
                let Some(a) = bae_motion::query::attr_spec(stage, path, attr) else {
                    return false;
                };
                !matches!(attr.as_str(), "kind" | "source" | "enabled")
                    && a.expression
                        .as_ref()
                        .is_none_or(|e| !e.enabled || time_arithmetic(&e.source))
                    && (a.value.is_some() || !a.keyframes.is_empty())
                    && a.value
                        .iter()
                        .chain(a.keyframes.values().map(|k| &k.value))
                        .all(|v| {
                            matches!(
                                v,
                                bae_model::Value::Float(_)
                                    | bae_model::Value::Int(_)
                                    | bae_model::Value::Vec2(_)
                                    | bae_model::Value::Vec3(_)
                                    | bae_model::Value::Color(_)
                            )
                        })
            })
    }
}

/// A deliberately small grammar. Accept only pure numeric Math members,
/// time and arithmetic. Never match substrings in property names, strings,
/// dynamic lookups, Math.random or arbitrary JS calls.
fn time_arithmetic(mut source: &str) -> bool {
    while !source.is_empty() {
        let ch = source.as_bytes()[0];
        if ch.is_ascii_digit() || ch.is_ascii_whitespace() || b"+-*/%().,;".contains(&ch) {
            source = &source[1..];
            continue;
        }
        let math = source.starts_with("Math.");
        if math {
            source = &source[5..];
        }
        let n = source
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        let (word, rest) = source.split_at(n);
        if !(if math {
            matches!(
                word,
                "sin"
                    | "cos"
                    | "tan"
                    | "asin"
                    | "acos"
                    | "atan"
                    | "atan2"
                    | "abs"
                    | "floor"
                    | "ceil"
                    | "round"
                    | "min"
                    | "max"
                    | "pow"
                    | "sqrt"
                    | "exp"
                    | "log"
                    | "sign"
                    | "trunc"
                    | "hypot"
                    | "PI"
                    | "E"
            )
        } else {
            word == "time"
        }) {
            return false;
        }
        source = rest;
    }
    true
}

fn dynamic_spec(spec: &bae_model::PrimSpec) -> bool {
    spec.attrs.values().any(|a| {
        a.expression
            .as_ref()
            .is_some_and(|e| e.enabled && !time_arithmetic(&e.source))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn pure_math_has_no_hidden_project_reads() {
        for source in [
            "Math.sin(time)",
            "50 + 20 * Math.cos(2 * Math.PI * time);",
            "Math.max(1, Math.abs(time))",
            "time*1000",
        ] {
            assert!(super::time_arithmetic(source), "{source}");
        }
        for source in [
            "Math.random()",
            "Math.sin(thisComp.time)",
            "comp('B').layer(1)",
            "valueAtTime(time-1)",
            "Math['sin'](time)",
            "sampleImage([0,0])",
        ] {
            assert!(!super::time_arithmetic(source), "{source}");
        }
    }
}
