//! What AE does to expressions when something they name is renamed: it runs
//! `app.project.autoFixExpressions(old, new)` (measured in AE 26.2.1 on
//! projects built from scratch):
//!
//! - only enabled expressions that fail after the rename change; one that
//!   still works (another comp's layer of the old name) stays;
//! - in those, every string literal that is exactly the old name, in double
//!   or single quotes, comments included, becomes the new name, escaped for
//!   its quotes; a longer name containing it (`"ctrlbox"`) stays;
//! - expressions on locked layers stay (AE stops there with an error).
//!
//! BAE does this in the command that renames (`attr.set` on `name`), so the
//! rename and the expressions it fixes are one undo step.

use std::collections::BTreeSet;

use bae_model::commands::{RenameFollower, set_rename_follower};
use bae_model::{
    Change, CommandError, Expression, Op, PrimPath, PrimView, Stage, Time, Transaction,
};

use crate::Evaluator;

/// The kinds of prim expressions name: layers, comps, effects, masks,
/// shape items, text animators and footage.
const NAMED: &[&str] = &[
    "Layer",
    "Comp",
    "Effect",
    "Mask",
    "ShapeGroup",
    "Path",
    "Rect",
    "Ellipse",
    "Star",
    "Fill",
    "Stroke",
    "GradientFill",
    "GradientStroke",
    "ShapeOperator",
    "TextAnimator",
    "TextSelector",
    "Asset",
];

/// Installs AE's rule for the renames `attr.set` makes (process-wide).
pub fn follow_renames() {
    set_rename_follower(std::sync::Arc::new(Follow));
}

struct Follow;

impl RenameFollower for Follow {
    fn renamed(
        &self,
        tx: &mut Transaction<'_>,
        path: &PrimPath,
        old: &str,
        new: &str,
    ) -> Result<(), CommandError> {
        let named = tx
            .stage()
            .prim(path)
            .and_then(|v| v.prim_type().cloned())
            .is_some_and(|t| NAMED.contains(&t.as_str()));
        if named {
            fix_expressions(tx, old, new);
        }
        Ok(())
    }
}

/// AE's `autoFixExpressions(old, new)` (see the module): the expressions it
/// rewrote, by prim and attribute.
pub fn fix_expressions(tx: &mut Transaction<'_>, old: &str, new: &str) -> Vec<(PrimPath, String)> {
    if old.is_empty() || old == new {
        return Vec::new();
    }
    let mut known = std::mem::take(tx.memo::<WithExpressions>());
    known.follow(tx.stage(), tx.changes());
    let candidates = known.that_say(tx.stage(), old);
    *tx.memo() = known;
    if candidates.is_empty() {
        return Vec::new();
    }
    let mut evaluator = Evaluator::new();
    let broken: Vec<_> = candidates
        .into_iter()
        .filter(|(path, attr, _)| {
            let stage = tx.stage();
            let locked = stage
                .layer_of(path)
                .is_some_and(|l| stage.is_layer_locked(&l));
            !locked
                && evaluator
                    .expression_error(stage, path, attr, Time::ZERO)
                    .is_some()
        })
        .collect();
    let mut fixed = Vec::new();
    for (path, attr, source) in broken {
        let rewritten = replace_literals(&source, old, new);
        if rewritten == source {
            continue;
        }
        let applied = tx.ensure_spec(&path).and_then(|()| {
            tx.apply(Op::SetExpression {
                path: path.clone(),
                attr: attr.clone(),
                expression: Some(Expression {
                    source: rewritten,
                    enabled: true,
                }),
            })
        });
        if applied.is_ok() {
            fixed.push((path, attr));
        }
    }
    fixed
}

fn expression<'a>(view: &PrimView<'a>, attr: &str) -> Option<&'a Expression> {
    view.attr(attr)?.expression.as_ref()
}

/// The prims with an expression, and maybe some that had one: a script that renames 300 layers
/// goes through the project once.
#[derive(Default)]
struct WithExpressions {
    /// As of that many of the transaction's changes (0: not looked for yet).
    seen: usize,
    prims: BTreeSet<PrimPath>,
}

impl WithExpressions {
    fn follow(&mut self, stage: &Stage, changes: &[Change]) {
        // (What a prim refers to shows in it without a change of its own.)
        if self.seen == 0 || stage.may_refer() {
            self.prims.clear();
            self.find(stage, &PrimPath::root());
        } else {
            for change in &changes[self.seen..] {
                if let Change::AttrChanged { path, attr, .. } = change {
                    let view = stage.prim(path);
                    if view.is_some_and(|v| expression(&v, attr).is_some()) {
                        self.prims.insert(path.clone());
                    }
                    continue;
                }
                // (Also where one went: a weaker sublayer may have another there.)
                if let Change::PrimMoved { from, .. } = change {
                    self.find(stage, from);
                }
                self.find(stage, change.path());
            }
        }
        self.seen = changes.len();
    }

    /// Those at and below `path`.
    fn find(&mut self, stage: &Stage, path: &PrimPath) {
        if let Some(view) = stage.prim(path) {
            let mut attrs = view.attr_names().into_iter();
            if attrs.any(|attr| expression(&view, attr).is_some()) {
                self.prims.insert(path.clone());
            }
        }
        for child in stage.children(path) {
            self.find(stage, &child);
        }
    }

    /// Every enabled expression with a literal of `old`: its prim, attribute and source.
    fn that_say(&self, stage: &Stage, old: &str) -> Vec<(PrimPath, String, String)> {
        let literals = ['"', '\''].map(|q| quoted(old, q));
        let mut out = Vec::new();
        for path in &self.prims {
            let Some(view) = stage.prim(path) else {
                continue;
            };
            for attr in view.attr_names() {
                if let Some(e) = expression(&view, attr)
                    && e.enabled
                    && literals.iter().any(|name| e.source.contains(name))
                {
                    out.push((path.clone(), attr.to_owned(), e.source.clone()));
                }
            }
        }
        out
    }
}

/// `name` as a JavaScript string literal in `quote`s.
fn quoted(name: &str, quote: char) -> String {
    let mut s = String::with_capacity(name.len() + 2);
    s.push(quote);
    for c in name.chars() {
        match c {
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            c if c == quote => {
                s.push('\\');
                s.push(c);
            }
            c => s.push(c),
        }
    }
    s.push(quote);
    s
}

/// `source` with every literal of `old` made one of `new`, in its quotes.
fn replace_literals(source: &str, old: &str, new: &str) -> String {
    let mut out = source.to_owned();
    for q in ['"', '\''] {
        out = out.replace(&quoted(old, q), &quoted(new, q));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A literal that is exactly the old name, in either quotes and in
    /// comments, takes the new name escaped for its quotes; a longer name
    /// containing it stays.
    #[test]
    fn literals_are_replaced_whole_in_their_quotes() {
        let src = r#"// thisComp.layer("ctrl")
thisComp.layer('ctrl') + thisComp.layer("ctrlbox")"#;
        assert_eq!(
            replace_literals(src, "ctrl", r#"q"uote"#),
            r#"// thisComp.layer("q\"uote")
thisComp.layer('q"uote') + thisComp.layer("ctrlbox")"#
        );
        assert_eq!(quoted(r"a\b", '"'), r#""a\\b""#);
    }
}
