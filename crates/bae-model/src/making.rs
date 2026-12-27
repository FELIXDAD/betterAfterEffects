//! What commands that make and arrange things do again and again: names nobody else gives, folders,
//! values that are only written if they change.

use std::collections::HashSet;

use crate::child_order::Place;
use crate::command::CommandError;
use crate::error::ModelError;
use crate::op::Op;
use crate::path::PrimPath;
use crate::prim::{PrimType, Specifier};
use crate::schema;
use crate::stage::Transaction;
use crate::value::Value;

pub fn fail(why: impl Into<String>) -> CommandError {
    CommandError::Failed(why.into())
}

pub fn child(parent: &PrimPath, name: &str) -> Result<PrimPath, CommandError> {
    let child = parent.child(name).map_err(ModelError::from);
    Ok(child?)
}

/// A name for a prim that nobody else makes at the same time, also on another computer.
pub fn new_name(prefix: &str) -> String {
    use std::hash::{BuildHasher as _, RandomState};
    let mut n = RandomState::new().hash_one(std::time::SystemTime::now());
    let mut out = format!("{prefix}_");
    for _ in 0..8 {
        out.push(char::from(
            b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize],
        ));
        n /= 36;
    }
    out
}

/// The first of `<what> 1`, `<what> 2` … that is not `taken`.
pub fn free_name(what: &str, taken: &[String]) -> String {
    let mut names = (1..).map(|n| format!("{what} {n}"));
    names.find(|n| !taken.contains(n)).unwrap_or_default()
}

/// Makes a prim at `index` among its siblings, the topmost first; `None`: the last.
pub fn create(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    prim_type: PrimType,
    index: Option<usize>,
) -> Result<(), CommandError> {
    let parent = path.parent().ok_or(ModelError::RootNotEditable)?;
    tx.stage().require_prim(&parent)?;
    if tx.stage().has_prim(path) {
        return Err(fail(format!("{path} is there already")));
    }
    tx.ensure_spec(&parent)?;
    tx.apply(Op::CreatePrim {
        path: path.clone(),
        specifier: Specifier::Def,
        prim_type: Some(prim_type),
        index,
    })?;
    tx.place_child(path, index.map_or(Place::Last, Place::At));
    Ok(())
}

pub fn ensure_folder(tx: &mut Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    if path.is_root() || tx.stage().has_prim(path) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        ensure_folder(tx, &parent)?;
    }
    create(tx, path, PrimType::FOLDER, None)
}

/// Sets a value if it is another one than now.
pub fn set(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    value: Value,
) -> Result<(), CommandError> {
    let view = tx.stage().require_prim(path)?;
    if view.value(attr) == Some(&value) {
        return Ok(());
    }
    schema::check_value(path, view.prim_type(), attr, &value)?;
    tx.ensure_spec(path)?;
    tx.apply(Op::SetValue {
        path: path.clone(),
        attr: attr.to_owned(),
        value: Some(value),
    })?;
    Ok(())
}

/// `paths` without those that are in others of them, and each once.
pub fn outermost(paths: &[PrimPath]) -> Vec<PrimPath> {
    let all: HashSet<&str> = paths.iter().map(PrimPath::as_str).collect();
    let mut seen = HashSet::new();
    let inside = |p: &PrimPath| {
        let mut above = p.self_and_ancestors().skip(1);
        above.any(|a| all.contains(a))
    };
    let one = paths
        .iter()
        .filter(|p| !inside(p) && seen.insert(p.as_str()));
    one.cloned().collect()
}

/// Whatever refers to something that was moved, or to what is in it, refers to where it is now:
/// `moved` says from where to where.
pub fn follow(
    tx: &mut Transaction<'_>,
    moved: &[(PrimPath, PrimPath)],
) -> Result<(), CommandError> {
    let moved: Vec<_> = moved.iter().filter(|(from, to)| from != to).collect();
    if moved.is_empty() {
        return Ok(());
    }
    let mut found = Vec::new();
    let mut open = vec![PrimPath::root()];
    while let Some(path) = open.pop() {
        if let Some(view) = tx.stage().prim(&path) {
            for attr in view.attr_names() {
                let to = view.value(attr).and_then(Value::as_prim_ref);
                // (One after the other: what is in something that was moved may have been, too.)
                let now = to.map(|to| {
                    moved.iter().fold(to.clone(), |at, (from, to)| {
                        at.reparent(from, to).unwrap_or(at)
                    })
                });
                if now.as_ref() != to {
                    found.extend(now.map(|now| (path.clone(), attr.to_owned(), now)));
                }
            }
        }
        open.extend(tx.stage().children(&path));
    }
    for (path, attr, now) in found {
        tx.allow_locked(|tx| set(tx, &path, &attr, Value::PrimRef(now)))?;
    }
    Ok(())
}
