//! Writing plans and the prims of an edit down.

use bae_model::{
    CommandError, ModelError, Op, PrimPath, PrimSpec, PrimTree, PrimType, Specifier, Stage,
    SublayerId, Transaction, Value,
};

use crate::draft::{Plan, Refused, Step};
use crate::place::Place;
use crate::query;

impl From<Refused> for CommandError {
    fn from(e: Refused) -> Self {
        CommandError::Failed(e.0)
    }
}

pub(crate) type Done = Result<(), CommandError>;

/// A prim of its own at `path`, last among its parent's children or at `index`.
pub(crate) fn create(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    prim_type: PrimType,
    index: Option<usize>,
) -> Done {
    let parent = path.parent().ok_or(ModelError::RootNotEditable)?;
    tx.stage().require_prim(&parent)?;
    tx.ensure_spec(&parent)?;
    tx.apply(Op::CreatePrim {
        path: path.clone(),
        specifier: Specifier::Def,
        prim_type: Some(prim_type),
        index,
    })?;
    if let Some(index) = index {
        // (Among all of them, those of other sublayers too.)
        tx.place_child(path, bae_model::Place::At(index));
    }
    Ok(())
}

pub(crate) fn set(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    value: impl Into<Value>,
) -> Done {
    let value = value.into();
    let ty = tx.stage().prim(path).and_then(|p| p.prim_type().cloned());
    bae_model::schema::check_value(path, ty.as_ref(), attr, &value)?;
    tx.ensure_spec(path)?;
    tx.apply(Op::SetValue {
        path: path.clone(),
        attr: attr.to_owned(),
        value: Some(value),
    })?;
    Ok(())
}

/// What the schema says again.
pub(crate) fn clear(tx: &mut Transaction<'_>, path: &PrimPath, attr: &str) -> Done {
    for id in layers_with(tx.stage(), path) {
        let there = |s: &bae_model::Sublayer| s.attr(path, attr).is_some();
        if tx.stage().sublayer(&id).is_some_and(there) {
            let (path, attr, spec) = (path.clone(), attr.to_owned(), None);
            tx.apply_to(&id, Op::SetAttr { path, attr, spec })?;
        }
    }
    Ok(())
}

/// Where a prim is written.
fn layers_with(stage: &Stage, path: &PrimPath) -> Vec<SublayerId> {
    let all = stage.layer_stack().iter();
    all.filter(|id| stage.sublayer(id).is_some_and(|s| s.has_spec(path)))
        .cloned()
        .collect()
}

pub(crate) fn delete(tx: &mut Transaction<'_>, path: &PrimPath) -> Done {
    if !tx.stage().has_local_def(path) {
        return Err(ModelError::ProvidedByReference(path.clone()).into());
    }
    for id in layers_with(tx.stage(), path) {
        tx.apply_to(&id, Op::DeletePrim { path: path.clone() })?;
    }
    Ok(())
}

pub(crate) fn move_to(tx: &mut Transaction<'_>, from: &PrimPath, to: &PrimPath) -> Done {
    if !tx.stage().has_local_def(from) {
        return Err(ModelError::ProvidedByReference(from.clone()).into());
    }
    let parent = to.parent().ok_or(ModelError::RootNotEditable)?;
    for id in layers_with(tx.stage(), from) {
        tx.ensure_spec_in(&id, &parent)?;
        let (from, to) = (from.clone(), to.clone());
        tx.apply_to(
            &id,
            Op::MovePrim {
                from,
                to,
                index: None,
            },
        )?;
    }
    Ok(())
}

/// A prim and all below it as they are composed.
pub(crate) fn tree(stage: &Stage, path: &PrimPath) -> PrimTree {
    let view = stage.prim(path);
    let mut spec = PrimSpec {
        specifier: Specifier::Def,
        ..PrimSpec::default()
    };
    if let Some(view) = &view {
        spec.prim_type = view.prim_type().cloned();
        spec.references = view.references().to_vec();
        for name in view.attr_names() {
            if let Some(a) = view.attr(name) {
                spec.attrs.insert(name.into(), a.clone());
            }
        }
    }
    PrimTree {
        name: path.name().to_owned(),
        spec,
        children: stage
            .children(path)
            .iter()
            .map(|c| tree(stage, c))
            .collect(),
    }
}

pub(crate) fn place(tx: &mut Transaction<'_>, clip: &PrimPath, new: &Place, old: &Place) -> Done {
    let times = [
        ("anchor", new.anchor, old.anchor),
        ("anchor_source", new.anchor_source, old.anchor_source),
        ("head", new.head, old.head),
        ("tail", new.tail, old.tail),
    ];
    for (attr, new, old) in times {
        if new != old {
            set(tx, clip, attr, Value::Time(new))?;
        }
    }
    if new.speed != old.speed {
        set(tx, clip, "speed", Value::Float(new.speed))?;
    }
    if new.reverse != old.reverse {
        set(tx, clip, "reverse", Value::Bool(new.reverse))?;
    }
    Ok(())
}

/// `None` is written as an empty one: a weaker layer may have another.
pub(crate) fn link(tx: &mut Transaction<'_>, clip: &PrimPath, link: Option<&str>) -> Done {
    set(
        tx,
        clip,
        "link",
        Value::String(link.unwrap_or_default().to_owned()),
    )
}

/// The place of a clip on the stage.
fn place_of(stage: &Stage, clip: &PrimPath) -> Result<Place, CommandError> {
    let clip = crate::query::clip(stage, clip, 0);
    Ok(clip
        .ok_or_else(|| CommandError::Failed("not a clip".into()))?
        .place)
}

/// Of a clip without any attribute.
pub(crate) fn usual() -> Place {
    Place::new(
        bae_model::Time::ZERO,
        bae_model::Time::ZERO,
        bae_model::Time::ONE_SECOND,
    )
}

impl Plan {
    /// Writes it into the running transaction. A clip's own number is written
    /// only where it is another: what somebody else does to the clip at the
    /// same time then stays (`docs/spec/pr/edit-model.md`, 12).
    pub fn write(&self, tx: &mut Transaction<'_>) -> Done {
        for step in &self.steps {
            match step {
                Step::Place { clip, place: new } => {
                    let old = place_of(tx.stage(), clip)?;
                    place(tx, clip, new, &old)?;
                }
                Step::Link { clip, link: new } => link(tx, clip, new.as_deref())?,
                Step::Cut { clip, transition } => {
                    delete(tx, &clip.child(transition).map_err(ModelError::from)?)?;
                }
                Step::Delete { clip } => delete(tx, clip)?,
                Step::Track { clip, to } => {
                    move_to(tx, clip, &to.child(clip.name()).map_err(ModelError::from)?)?;
                }
                Step::Copy {
                    clip,
                    to,
                    place: new,
                    link: other,
                    without,
                } => {
                    let mut copy = tree(tx.stage(), clip);
                    copy.name = to.name().to_owned();
                    copy.children
                        .retain(|c| !without.contains(&c.name.as_str()));
                    let linked = copy.spec.attrs.contains_key("link");
                    let old = place_of(tx.stage(), clip)?;
                    let parent = to.parent().ok_or(ModelError::RootNotEditable)?;
                    tx.ensure_spec(&parent)?;
                    let path = to.clone();
                    tx.apply(Op::RestorePrim {
                        path,
                        tree: copy,
                        index: None,
                    })?;
                    place(tx, to, new, &old)?;
                    if other.is_some() || linked {
                        link(tx, to, other.as_deref())?;
                    }
                }
                Step::New {
                    clip,
                    source,
                    place: new,
                    link: other,
                } => {
                    create(tx, clip, PrimType::CLIP, None)?;
                    if let Some(source) = source {
                        set(tx, clip, "source", Value::PrimRef(source.clone()))?;
                        let label = query::label_of(tx.stage(), source);
                        if label > 0 {
                            set(tx, clip, "label", Value::Int(label as i64))?;
                        }
                        crate::multicam::begin(tx, clip, source)?;
                    }
                    place(tx, clip, new, &usual())?;
                    if other.is_some() {
                        link(tx, clip, other.as_deref())?;
                    }
                }
            }
        }
        Ok(())
    }
}
