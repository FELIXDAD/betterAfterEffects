//! The text and shapes of a sequence: comps below it ([`crate::query::GRAPHICS`]), each shown by a
//! clip. A clip that is copied gets one of its own: what is written in the one is not in the
//! other. (The two halves of one that was cut show the same.)

use bae_model::{Op, PrimPath, PrimTree, PrimType, Stage, Transaction, Value};

use crate::commands::{child, free_name};
use crate::query::{self, GRAPHICS};
use crate::write::{Done, create, set};

/// Whether `comp` is one, and of which sequence.
pub fn sequence_of(stage: &Stage, comp: &PrimPath) -> Option<PrimPath> {
    let folder = comp.parent().filter(|f| f.name() == GRAPHICS)?;
    let sequence = folder.parent().filter(|s| query::is_sequence(stage, s))?;
    let is = stage.prim(comp).is_some_and(|v| v.is_a(&PrimType::COMP));
    is.then_some(sequence)
}

/// Gives each of `clips` that shows a graphic one of its own, in the clip's sequence.
pub(crate) fn apart(tx: &mut Transaction<'_>, clips: &[PrimPath]) -> Done {
    for clip in clips {
        let stage = tx.stage();
        let source = stage.prim(clip);
        let source = source.and_then(|v| v.value("source")?.as_prim_ref().cloned());
        let Some(source) = source.filter(|s| sequence_of(stage, s).is_some()) else {
            continue;
        };
        let Some(sequence) = query::sequence_of(stage, clip) else {
            continue;
        };
        let folder = child(&sequence, GRAPHICS)?;
        if !stage.has_prim(&folder) {
            create(tx, &folder, PrimType::FOLDER, None)?;
        }
        let new = child(&folder, &free_name(tx, &folder, source.name()))?;
        let mut tree = PrimTree::of(tx.stage(), &source);
        tree.name = new.name().to_owned();
        retarget(&mut tree, &source, &new);
        tx.apply(Op::RestorePrim {
            path: new.clone(),
            tree,
            index: None,
        })?;
        set(tx, clip, "source", Value::PrimRef(new))?;
    }
    Ok(())
}

/// What in it points at a part of `from` points at that of `to`.
fn retarget(tree: &mut PrimTree, from: &PrimPath, to: &PrimPath) {
    let fix = |v: &mut Value| {
        if let Value::PrimRef(p) | Value::AssetRef(p) = v
            && let Some(new) = p.reparent(from, to)
        {
            *p = new;
        }
    };
    for a in tree.spec.attrs.values_mut() {
        a.value.iter_mut().for_each(fix);
        a.keyframes.values_mut().map(|k| &mut k.value).for_each(fix);
    }
    for c in &mut tree.children {
        retarget(c, from, to);
    }
}
