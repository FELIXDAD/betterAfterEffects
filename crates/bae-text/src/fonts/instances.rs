//! The faces of a variable font: the places in its design space it has names
//! for (`Skia-Black`), and those somebody set by hand
//! (`Skia_2.500wght_1.100wdth`), by the names After Effects 26.2.1 gives them
//! (Adobe Technical Note 5902).

use skrifa::{FontRef, MetadataProvider, string::StringId};

/// Values of axes, by their tags.
type Values = Vec<([u8; 4], f32)>;

/// A place in a variable font's design space.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Instance {
    pub(super) postscript_name: String,
    pub(super) style: String,
    /// The value of each axis of the font, in its own units.
    pub(super) variation: Values,
    /// [`prefix`] of the font.
    pub(super) prefix: String,
}

fn english(font: &FontRef<'_>, ids: &[StringId]) -> Option<String> {
    ids.iter().find_map(|id| {
        let name = font.localized_strings(*id).english_or_first()?.to_string();
        (!name.is_empty()).then_some(name)
    })
}

/// What the names of the instances begin with: the font says, or its family.
pub(super) fn prefix(font: &FontRef<'_>) -> Option<String> {
    let name = english(
        font,
        &[
            StringId::VARIATIONS_POSTSCRIPT_NAME_PREFIX,
            StringId::TYPOGRAPHIC_FAMILY_NAME,
            StringId::FAMILY_NAME,
        ],
    )?;
    Some(plain(&name))
}

/// The letters and digits a PostScript name is made of.
fn plain(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).collect()
}

fn defaults(font: &FontRef<'_>) -> Values {
    let axes = font.axes();
    axes.iter()
        .map(|a| (a.tag().to_be_bytes(), a.default_value()))
        .collect()
}

/// The instances a font has names for, in its order; the font as it is (its
/// own name is `own`) among them. None for a font without axes.
pub(super) fn named(font: &FontRef<'_>, own: &str) -> Vec<Instance> {
    let start = defaults(font);
    if start.is_empty() {
        return Vec::new();
    }
    let before = prefix(font).unwrap_or_default();
    let mut out: Vec<Instance> = Vec::new();
    for instance in font.named_instances().iter() {
        let tags = start.iter().map(|(tag, _)| *tag);
        let variation: Vec<_> = tags.zip(instance.user_coords()).collect();
        let Some(style) = english(font, &[instance.subfamily_name_id()]) else {
            continue;
        };
        let given = instance.postscript_name_id();
        let postscript_name = if variation == start {
            own.to_owned()
        } else if let Some(name) = given.and_then(|id| english(font, &[id])) {
            name
        } else if before.is_empty() {
            continue;
        } else {
            format!("{before}-{}", plain(&style))
        };
        if out.iter().all(|i| i.postscript_name != postscript_name) {
            out.push(Instance {
                postscript_name,
                style,
                variation,
                prefix: before.clone(),
            });
        }
    }
    if out.iter().all(|i| i.postscript_name != own) {
        let ids = [
            StringId::TYPOGRAPHIC_SUBFAMILY_NAME,
            StringId::SUBFAMILY_NAME,
        ];
        out.insert(
            0,
            Instance {
                postscript_name: own.to_owned(),
                style: english(font, &ids).unwrap_or_default(),
                variation: start,
                prefix: before,
            },
        );
    }
    out
}

/// The style of a font set by hand to what `name` says, and the value it gives
/// each axis: the prefix, then `_`, a value and its axis for each.
pub(super) fn settings<'a>(prefix: &str, name: &'a str) -> Option<(&'a str, Values)> {
    if prefix.is_empty() {
        return None;
    }
    let style = name.strip_prefix(prefix)?.strip_prefix('_')?;
    let part = |part: &str| {
        let (value, tag) = part.split_at_checked(part.len().checked_sub(4)?)?;
        let value = value.parse().ok().filter(|v: &f32| v.is_finite())?;
        Some((tag.as_bytes().try_into().ok()?, value))
    };
    let parts: Option<Values> = style.split('_').map(part).collect();
    Some((style, parts?))
}

/// The instance `name` names by its axes. Axes the font does not have are
/// passed over (AE writes those of the family's other fonts too).
pub(super) fn by_axes(font: &FontRef<'_>, name: &str) -> Option<Instance> {
    let prefix = prefix(font)?;
    let (style, set) = settings(&prefix, name)?;
    let axes = font.axes();
    let mut variation = defaults(font);
    for (tag, value) in set {
        if let Some(axis) = axes.iter().find(|a| a.tag().to_be_bytes() == tag) {
            variation[axis.index()].1 = value.clamp(axis.min_value(), axis.max_value());
        }
    }
    Some(Instance {
        postscript_name: name.to_owned(),
        style: style.to_owned(),
        variation,
        prefix,
    })
}
