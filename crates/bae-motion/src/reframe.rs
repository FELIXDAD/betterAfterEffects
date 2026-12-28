//! A sequence once more in another shape (Premiere: Auto Reframe Sequence): what was filmed fills
//! the new frame, what was written or drawn for the old one stays whole. It is the middle that is
//! seen; nobody looks for what matters in the picture.

use bae_edit::Timeline;
use bae_edit::query::{self as edit, GRAPHICS, TrackKind};
use bae_model::{
    AttrSpec, Command, CommandError, Op, PrimPath, PrimType, Stage, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::items::{DuplicateItems, DuplicateItemsParams};
use crate::util::{fail, set};

pub struct ReframeSequence;

#[derive(Deserialize, JsonSchema)]
pub struct ReframeParams {
    pub sequence: PrimPath,
    /// Of the new one, in pixels.
    pub width: u32,
    pub height: u32,
    /// What the new one is called; as a copy is when left out.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct Reframed {
    pub sequence: PrimPath,
}

/// Whether `source` was made for the frame of its sequence: a title, a shape, an adjustment.
fn is_made_for_it(stage: &Stage, source: &PrimPath) -> bool {
    let folder = source.parent();
    let title = folder.is_some_and(|f| {
        let above = f.parent().and_then(|s| stage.prim(&s));
        f.name() == GRAPHICS && above.is_some_and(|v| v.is_a(&PrimType::SEQUENCE))
    });
    let view = stage.prim(source);
    let kind = view.as_ref().and_then(|v| v.value("kind")?.as_str());
    title || kind == Some("adjustment")
}

impl Command for ReframeSequence {
    type Params = ReframeParams;
    type Output = Reframed;
    const ID: &'static str = "sequence.reframe";
    const TITLE: &'static str = "Auto Reframe Sequence";
    const DESCRIPTION: &'static str = "Copy a sequence into one of another size: footage fills the new frame from its middle (its position and scale are set anew), titles and shapes are made smaller or larger as a whole.";

    fn run(&self, tx: &mut Transaction<'_>, p: ReframeParams) -> Result<Reframed, CommandError> {
        if !(2..=16_384).contains(&p.width) || !(2..=16_384).contains(&p.height) {
            return Err(fail("this size cannot be"));
        }
        edit::sequence(tx.stage(), &p.sequence)
            .ok_or_else(|| fail(format!("{} is not a sequence", p.sequence)))?;
        let items = vec![p.sequence.clone()];
        let made = DuplicateItems.run(tx, DuplicateItemsParams { items })?;
        let new = made.items.into_iter().next();
        let new = new.ok_or_else(|| fail("the sequence could not be copied"))?;
        set(tx, &new, "width", Value::Int(p.width.into()))?;
        set(tx, &new, "height", Value::Int(p.height.into()))?;
        if let Some(name) = p.name.filter(|n| !n.trim().is_empty()) {
            set(tx, &new, "name", Value::String(name.trim().to_owned()))?;
        }
        let t = Timeline::read(tx.stage(), &new)
            .ok_or_else(|| fail("the sequence could not be copied"))?;
        let middle = Value::Vec2([p.width, p.height].map(|n| f64::from(n) / 2.0));
        let pictures = t.tracks.iter();
        let pictures = pictures.filter(|t| t.info.kind == TrackKind::Video);
        for clip in pictures.flat_map(|t| t.clips()) {
            let Some(source) = &clip.source else { continue };
            // (What has no size of its own is as large as the sequence.)
            let Some(size) = edit::size(tx.stage(), source) else {
                continue;
            };
            let whole = is_made_for_it(tx.stage(), source);
            let by = edit::fits(size, &t.sequence, !whole) * 100.0;
            for (attr, value) in [
                ("transform:position", middle.clone()),
                ("transform:scale", Value::Vec2([by; 2])),
            ] {
                // (With what keyframes it had: they were for the other frame.)
                tx.ensure_spec(&clip.path)?;
                tx.apply(Op::SetAttr {
                    path: clip.path.clone(),
                    attr: attr.to_owned(),
                    spec: Some(AttrSpec::with_value(value)),
                })?;
            }
            set(tx, &clip.path, "fit", Value::Enum("none".into()))?;
        }
        Ok(Reframed { sequence: new })
    }
}
