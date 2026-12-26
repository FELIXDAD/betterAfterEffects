//! Values of many pieces ([`crate::pieces`]) in a sublayer: an attribute's map has their editions,
//! each by a key of its own, so that nobody's takes the place of somebody else's.

use super::*;
use crate::outline::Outline;
use crate::pieces::{self, Change, Edition, Pieces, Stamp};
use crate::value::base64_bytes;

fn key(by: Stamp) -> String {
    format!("{}{:x}.{:x}", pieces::KEY, by.edit, by.site)
}

/// What `texts` of an attribute's map are editions, by their keys.
fn editions<'t, P: Pieces>(texts: impl Iterator<Item = (&'t str, &'t str)>) -> Vec<Edition<P>> {
    let ours = texts.filter(|(key, _)| key.starts_with(pieces::KEY));
    // (One of a later version stays where it is, and is not seen.)
    ours.filter_map(|(_, text)| pieces::decode(&base64_bytes::decode(text).ok()?))
        .collect()
}

/// The value whose editions are among `texts`, the map of an attribute.
pub(super) fn read<'t>(texts: impl Iterator<Item = (&'t str, &'t str)> + Clone) -> Option<Value> {
    if !texts.clone().any(|(key, _)| key.starts_with(pieces::KEY)) {
        return None;
    }
    let (edition, left_out) = pieces::merge(&editions::<Outline>(texts))?;
    let outline = Outline {
        left_out,
        ..edition.value()
    };
    Some(Value::Outline(Arc::new(outline)))
}

/// The texts in an attribute's map.
fn texts(am: &LoroMap) -> Vec<(String, String)> {
    let mut out = Vec::new();
    am.for_each(|key, value| {
        if let ValueOrContainer::Value(LoroValue::String(text)) = value {
            out.push((key.to_owned(), text.to_string()));
        }
    });
    out
}

/// Whether a value is kept in editions.
pub(super) fn is_of_pieces(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Outline(_)))
}

/// Writes `value`, which is of pieces, as an edition of `site`; it is then as it is read again,
/// with what others did that did not fit counted.
pub(super) fn write(am: &LoroMap, value: &mut Value, site: u64) -> Result<()> {
    let Value::Outline(outline) = value else {
        return Ok(());
    };
    let texts = texts(am);
    let had = editions::<Outline>(texts.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    let written = pieces::edit(&had, &**outline, site);
    for by in &written.taken {
        am.delete(&key(*by))?;
    }
    let bytes = pieces::encode(&written.new);
    am.insert(&key(written.new.by), base64_bytes::encode(&bytes))?;
    if am.get(K_VALUE).is_some() {
        am.delete(K_VALUE)?;
    }
    *outline = Arc::new(Outline {
        left_out: written.left_out,
        ..written.value
    });
    Ok(())
}

/// The attribute is something else, or nothing.
pub(super) fn clear(am: &LoroMap) -> Result<()> {
    for (key, _) in texts(am) {
        if key.starts_with(pieces::KEY) {
            am.delete(&key)?;
        }
    }
    Ok(())
}

/// Gives the pieces in new attributes what they are known by. (`site` writes them.)
pub(super) fn settle(spec: &mut PrimSpec, site: u64) {
    let of_pieces = |a: &AttrSpec| is_of_pieces(a.value.as_ref());
    if !spec.attrs.values().any(of_pieces) {
        return;
    }
    for attr in spec.attrs.values_mut() {
        settle_value(attr.value.as_mut(), site);
    }
}

pub(super) fn settle_value(value: Option<&mut Value>, site: u64) {
    if let Some(Value::Outline(outline)) = value {
        *outline = Arc::new(pieces::edit(&[], &**outline, site).value);
    }
}

/// How to take back that `from` became `to`.
pub(super) fn change(from: Option<&Value>, to: Option<&Value>) -> Option<PiecesChange> {
    match (from, to) {
        (Some(Value::Outline(from)), Some(Value::Outline(to))) => {
            Some(PiecesChange::Outline(Change::between(&**from, &**to)))
        }
        _ => None,
    }
}

/// `now` with `change` done to it; `None`: it is something else by now.
pub(super) fn changed(now: Option<&Value>, change: &PiecesChange) -> Option<Value> {
    match (now, change) {
        (Some(Value::Outline(now)), PiecesChange::Outline(change)) => {
            Some(Value::Outline(Arc::new(change.on(now))))
        }
        _ => None,
    }
}

impl Sublayer {
    /// What others made of `attr` that is not in its value, as it was replaced by another one while
    /// they did ([`Outline::left_out`]).
    pub fn left_out(&self, path: &PrimPath, attr: &str) -> Vec<Value> {
        let map = || {
            let id = self.by_path.get(path)?;
            let meta = self.tree.get_meta(*id).ok()?;
            let ValueOrContainer::Container(loro::Container::Map(attrs)) = meta.get(K_ATTRS)?
            else {
                return None;
            };
            match attrs.get(attr)? {
                ValueOrContainer::Container(loro::Container::Map(am)) => Some(texts(&am)),
                _ => None,
            }
        };
        let texts = map().unwrap_or_default();
        let all = editions::<Outline>(texts.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        let left = pieces::left_out(&all).into_iter();
        left.map(|e| Value::Outline(Arc::new(e.value()))).collect()
    }
}
