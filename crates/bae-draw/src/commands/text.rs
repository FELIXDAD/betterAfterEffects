//! What a text says.

use std::collections::BTreeMap;
use std::ops::Range;

use bae_model::outline::{Contour, Outline};
use bae_model::{TextDocument, TextReplacement};
use bae_text::TextStyleChange;
use bae_vector::kurbo::{Affine, BezPath, ParamCurve as _, ParamCurveArclen as _};
use bae_vector::kurbo::{ParamCurveNearest as _, Point, Shape as _};
use serde::Deserialize;

use super::art::{NewArt, NewKind, add_as, delete};
use super::order::home;
use super::paths::moved;
use super::*;
use crate::place::Placed;
use crate::{place, query, shape};

pub struct SetArtText;

#[derive(Deserialize, JsonSchema)]
pub struct SetArtTextParams {
    pub art: PrimPath,
    /// Its characters (line breaks as `\n`).
    #[serde(default)]
    pub text: String,
    /// How the old ones became these, where they were typed: the others keep their styles.
    #[serde(default)]
    pub edits: Vec<TextReplacement>,
    /// Another box for text in a box: its top left corner in the text's own coordinates, and its
    /// size.
    #[serde(default)]
    pub text_box: Option<([f64; 2], [f64; 2])>,
    /// Or all of it with its styles: what else changed about it meanwhile is gone. (`text` and
    /// `edits` do not count.)
    #[serde(default)]
    pub source: Option<Box<TextDocument>>,
}

impl Command for SetArtText {
    type Params = SetArtTextParams;
    type Output = ();
    const ID: &'static str = "art.set_text";
    const TITLE: &'static str = "Edit Text";
    const DESCRIPTION: &'static str = "Replace the characters of a text of a drawing and keep its style; or give it another box to run in.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_art(tx.stage(), &p.art)?;
        let view = tx.stage().require_prim(&p.art)?;
        let Some(Value::TextDocument(was)) = view.value("text:source") else {
            return Err(fail(format!("{} is not a text", p.art)));
        };
        let mut now = match p.source {
            Some(source) => *source,
            None => was.retyped(&p.text, &p.edits),
        };
        if let Some((at, size)) = p.text_box {
            finite("the box", &[at, size].concat())?;
            if size.iter().any(|v| *v <= 0.0) {
                return Err(fail("the box of a text has a size"));
            }
            (now.box_position, now.box_size) = (Some(at), Some(size));
        }
        if now != **was {
            set(
                tx,
                &p.art,
                "text:source",
                Value::TextDocument(Box::new(now)),
            )?;
        }
        Ok(())
    }
}

pub struct SetArtTextStyle;

#[derive(Deserialize, JsonSchema)]
pub struct SetArtTextStyleParams {
    /// Texts; of groups and layers all texts in them.
    pub objects: Vec<PrimPath>,
    /// Which characters (default all); for paragraphs those these are in.
    #[serde(default)]
    pub range: Option<Range<usize>>,
    pub style: TextStyleChange,
}

impl Command for SetArtTextStyle {
    type Params = SetArtTextStyleParams;
    type Output = ();
    const ID: &'static str = "art.set_text_style";
    const TITLE: &'static str = "Text Style";
    const DESCRIPTION: &'static str = "Change the characters' and paragraphs' style of texts of a drawing: font, size, leading, tracking, color, alignment, indents. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let mut open = p.objects;
        open.reverse();
        while let Some(art) = open.pop() {
            require_art(tx.stage(), &art)?;
            let view = tx.stage().require_prim(&art)?;
            let Some(Value::TextDocument(was)) = view.value("text:source") else {
                open.extend(query::artwork(tx.stage(), &art));
                continue;
            };
            let mut now = (**was).clone();
            p.style
                .apply(&mut now, p.range.clone().unwrap_or(0..usize::MAX));
            if now != **was {
                set(tx, &art, "text:source", Value::TextDocument(Box::new(now)))?;
            }
        }
        Ok(())
    }
}

/// What a text runs along that is made of a path.
#[derive(Clone, Debug)]
pub struct LineForText {
    /// Where the text is, in what the path is in: at its first anchor.
    pub at: [f64; 2],
    /// From there on.
    pub outline: Outline,
    /// How far from its beginning, and how far beyond its end, the text begins and ends.
    pub margins: [f64; 2],
    /// From the text's own coordinates to the drawing.
    pub to: Affine,
}

/// `path` for a text that begins where it is nearest to `near`, a point of the drawing, or at its
/// beginning; round a closed one it goes until it is there again. `None`: it is no path of one
/// line.
pub fn line_for_text(stage: &Stage, path: &PrimPath, near: Option<Point>) -> Option<LineForText> {
    let view = stage.prim(path).filter(|v| v.is_a(&PrimType::ART_PATH))?;
    let outline = shape::outline(&view)?;
    let [contour] = outline.contours.as_slice() else {
        return None;
    };
    let first = contour
        .anchors
        .first()
        .filter(|_| contour.anchors.len() > 1)?;
    let own = Placed::of(&view).matrix();
    let at = own * place::point(first.at);
    let contour: Contour = moved(contour, Affine::translate(-at.to_vec2()) * own);
    let to = place::in_drawing(stage, &path.parent()?) * Affine::translate(at.to_vec2());
    let closed = contour.closed;
    let outline = Outline::new(vec![contour]);
    let begins = near.filter(|_| to.determinant().abs() > 1e-12);
    let begins = begins.map_or(0.0, |near| {
        along(&place::bez_path(&outline), to.inverse() * near).0
    });
    Some(LineForText {
        at: [at.x, at.y],
        outline,
        margins: [begins, if closed { begins } else { 0.0 }],
        to,
    })
}

/// How far along `path` it is nearest to `at`, and how near that is.
pub fn along(path: &BezPath, at: Point) -> (f64, f64) {
    let (mut before, mut best) = (0.0, (0.0, f64::INFINITY));
    for segment in path.segments() {
        let near = segment.nearest(at, 1e-6);
        let far = near.distance_sq.sqrt();
        if far < best.1 {
            best = (before + segment.subsegment(0.0..near.t).arclen(1e-3), far);
        }
        before += segment.arclen(1e-3);
    }
    best
}

pub struct TypeOnPath;

#[derive(Deserialize, JsonSchema)]
pub struct TypeOnPathParams {
    /// A path of one line; it is not painted any more.
    pub path: PrimPath,
    pub source: Box<TextDocument>,
    /// The text begins at the place of the path that is nearest to this point of the drawing
    /// (default where the path begins).
    #[serde(default)]
    pub near: Option<[f64; 2]>,
    /// It is in the path instead, which is closed.
    #[serde(default)]
    pub inside: bool,
    /// The last segment of the path of the new one (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for TypeOnPath {
    type Params = TypeOnPathParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.type_on_path";
    const TITLE: &'static str = "Type on a Path";
    const DESCRIPTION: &'static str = "Make a text of a drawing that runs along a path, or is in a closed one, in its place: the path itself is not painted any more. Returns the text.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        require_art(tx.stage(), &p.path)?;
        if let Some(near) = &p.near {
            finite("where it begins", near)?;
        }
        let line = line_for_text(tx.stage(), &p.path, p.near.map(place::point));
        let line = line.ok_or_else(|| fail(format!("{} is not a path of one line", p.path)))?;
        let mut source = p.source;
        (source.box_position, source.box_size) = (None, None);
        let mut set: BTreeMap<String, Value> = BTreeMap::new();
        if p.inside {
            let around = place::bez_path(&line.outline).bounding_box();
            if !line.outline.contours[0].closed || around.area() <= 0.0 {
                return Err(fail(format!("{} has no inside for a text", p.path)));
            }
            source.box_position = Some([around.x0, around.y0]);
            source.box_size = Some([around.width(), around.height()]);
            set.insert("text:kind".into(), Value::Enum("area".into()));
        } else {
            let ends = ["text:path_from", "text:path_to"].into_iter();
            let ends = ends.zip(line.margins).filter(|(_, v)| *v != 0.0);
            set.extend(ends.map(|(a, v)| (a.to_owned(), Value::Float(v))));
        }
        let new = NewArt {
            kind: NewKind::Text {
                at: line.at,
                source,
                along: Some(line.outline),
            },
            name: None,
            set,
            mask: None,
            effects: Vec::new(),
        };
        let (within, above) = home(tx.stage(), &p.path);
        let all = tx.stage().children(&within);
        let index = all.iter().position(|c| *c == above).unwrap_or(0);
        let prim = p.prim.unwrap_or_else(|| new_name("text"));
        let path = add_as(tx, &within, index, new, Some(prim))?;
        delete(tx, &p.path)?;
        Ok(ArtOutput { paths: vec![path] })
    }
}
