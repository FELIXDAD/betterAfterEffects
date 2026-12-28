//! Object ▸ Image Trace: the areas of a picture take its place.

use super::art::add_as;
use super::cut::replace;
use super::order::home;
use super::paths::moved;
use super::*;
use crate::place::Placed;
use crate::trace::Region;

/// Puts `regions` of the picture that `image` shows, the lowest first, where that is, as a group;
/// it is gone then. Returns the group.
pub fn put_traced(
    tx: &mut Transaction<'_>,
    image: &PrimPath,
    regions: Vec<Region>,
    prim: Option<String>,
) -> Result<PrimPath, CommandError> {
    require_art(tx.stage(), image)?;
    let view = tx.stage().require_prim(image)?;
    if !view.is_a(&PrimType::ART_IMAGE) {
        return Err(fail(format!("{image} is no picture")));
    }
    if regions.is_empty() {
        return Err(fail("nothing was found in the picture"));
    }
    let own = Placed::of(&view).matrix();
    let name = view.value("name").and_then(Value::as_str);
    let name = name.map(str::to_owned);
    let kept = ["transform:opacity", "blend_mode", "isolated", "knockout"].into_iter();
    let kept = kept.filter_map(|attr| Some((attr.to_owned(), view.value(attr)?.clone())));
    let set: BTreeMap<String, Value> = kept.collect();
    let one = |region: Region| {
        let [r, g, b] = region.color;
        let contours = region.outline.contours.iter();
        let set = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([r, g, b, 1.0])),
            ("fill:fill_rule", Value::Enum("even_odd".into())),
        ];
        NewArt {
            kind: NewKind::Path {
                outline: bae_model::outline::Outline::new(
                    contours.map(|c| moved(c, own)).collect(),
                ),
            },
            name: None,
            set: set.map(|(attr, value)| (attr.to_owned(), value)).into(),
            mask: None,
            effects: Vec::new(),
        }
    };
    let group = NewArt {
        kind: NewKind::Group {
            objects: regions.into_iter().rev().map(one).collect(),
        },
        name,
        set,
        mask: None,
        effects: Vec::new(),
    };
    let Some(prim) = prim else {
        let mut new = replace(tx, image, vec![group])?;
        return new.pop().ok_or_else(|| fail("nothing was made"));
    };
    let (within, above) = home(tx.stage(), image);
    let siblings = tx.stage().children(&within);
    let index = siblings.iter().position(|c| *c == above).unwrap_or(0);
    let path = add_as(tx, &within, index, group, Some(prim))?;
    super::art::delete(tx, image)?;
    Ok(path)
}
