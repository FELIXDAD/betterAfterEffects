//! Type ▸ Create Outlines. As measured in Illustrator 30.4: a group for each text, a path for each
//! letter in it, the last letter on top.

use std::collections::BTreeMap;

use bae_model::{TextDocument, TextJoin};
use bae_text::{ask_fonts, char_outlines};
use bae_vector::kurbo::Affine;
use serde::Deserialize;

use super::art::{NewArt, NewKind};
use super::cut::replace;
use super::expand::as_new;
use super::order::{home, in_order};
use super::pathfinder::new_path;
use super::*;
use crate::effects::Done;
use crate::letters::laid_out;
use crate::scene::Along;
use crate::{look, place, query, tones};

pub struct CreateOutlines;

#[derive(Deserialize, JsonSchema)]
pub struct CreateOutlinesParams {
    /// Texts; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
}

impl Command for CreateOutlines {
    type Params = CreateOutlinesParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.create_outlines";
    const TITLE: &'static str = "Create Outlines";
    const DESCRIPTION: &'static str = "Make paths of the letters of texts of a drawing: each text becomes a group of them, painted as they were. They cannot be typed in any more. Returns the groups.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        for object in &p.objects {
            require_art(tx.stage(), object)?;
        }
        let mut texts = tones::free(tx.stage(), &p.objects);
        texts.sort_unstable();
        texts.dedup();
        let mut paths = Vec::new();
        for art in in_order(tx.stage(), texts) {
            if let Some(group) = as_letters(tx.stage(), &art)? {
                paths.extend(replace(tx, &art, vec![group])?);
            }
        }
        match paths.is_empty() {
            true => Err(fail("there is no text in it that can become outlines")),
            false => Ok(ArtOutput { paths }),
        }
    }
}

/// The text `art` as a group of its letters. `None`: there are none, or they would not be seen as
/// they are.
pub(super) fn as_letters(stage: &Stage, art: &PrimPath) -> Result<Option<NewArt>, CommandError> {
    let view = stage.require_prim(art)?;
    let Some(Value::TextDocument(text)) = view.value("text:source") else {
        return Ok(None);
    };
    // (A group cannot clip, and no mask can be taken along.)
    let along = Along::of(stage, art);
    let clips = view.value("clips") == Some(&Value::Bool(true));
    if clips || query::mask(stage, art).is_some() {
        return Ok(None);
    }
    let (within, _) = home(stage, art);
    let around = place::in_drawing(stage, &within);
    let to = place::in_drawing(stage, art);
    let letters = letters(text, along.as_ref(), to, around);
    let whole = ["transform:opacity", "blend_mode", "isolated", "knockout"];
    // (Its own fills and strokes are those of the group then.)
    let own = look::items(&view);
    let own = own.iter().filter(|_| own.len() > 1);
    let own: Vec<String> = own.map(|item| format!("{item}:")).collect();
    let names = view.attr_names().into_iter().filter(|name| {
        whole.contains(name)
            || *name == "look" && !own.is_empty()
            || own.iter().any(|item| name.starts_with(item.as_str()))
    });
    let set = names.filter_map(|a| Some((a.to_owned(), view.value(a)?.clone())));
    let set = set.collect();
    let effects = Done::of(stage, art).items.into_iter();
    let effects = effects.map(|(item, set)| NewEffect {
        on: Some(item),
        ..as_new(&set, false)
    });
    let effects = effects.filter(|_| !own.is_empty()).collect();
    Ok((!letters.is_empty()).then_some(NewArt {
        set,
        kind: NewKind::Group { objects: letters },
        name: None,
        mask: None,
        effects,
    }))
}

/// The letters of `text`, the last one first, in what comes to the drawing by `around`. `to`: from
/// the text's own coordinates to the drawing.
fn letters(text: &TextDocument, along: Option<&Along>, to: Affine, around: Affine) -> Vec<NewArt> {
    let all = ask_fonts(|fonts| {
        let all = char_outlines(&laid_out(fonts, text, along));
        (!all.is_empty()).then_some(all)
    });
    let all = all.unwrap_or_default().into_iter().rev();
    all.map(|letter| {
        let style = text.style_at(letter.source.start);
        let mut set = BTreeMap::new();
        let mut say = |attr: &str, value| {
            set.insert(attr.to_owned(), value);
        };
        let color = || Value::Enum("color".into());
        if letter.paint.fill.is_some() {
            say("fill:kind", color());
            say("fill:color", Value::Color(style.fill_color));
        }
        if let (Some(stroke), Some(of)) = (letter.paint.stroke, style.stroke_color) {
            say("stroke:kind", color());
            say("stroke:color", Value::Color(of));
            say("stroke:width", Value::Float(stroke.width));
            let join = match style.line_join {
                TextJoin::Miter => "miter",
                TextJoin::Round => "round",
                TextJoin::Bevel => "bevel",
            };
            say("stroke:line_join", Value::Enum(join.into()));
            if !style.stroke_over_fill {
                say("look", Value::String("fill stroke".into()));
            }
        }
        let mut new = new_path(&(to * letter.path), around, None, false);
        new.set = set;
        new
    })
    .collect()
}
