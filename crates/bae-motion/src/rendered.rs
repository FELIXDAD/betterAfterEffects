//! Render and Replace: a clip shows a film that was made of what it showed, and can be given back
//! what that was.

use bae_edit::query::{self, Clip};
use bae_edit::{ReplaceParams, ReplaceSource, Timeline};
use bae_model::{Command, CommandError, PrimPath, Stage, Time, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::import::{ImportFile, ImportItems, ImportParams};
use crate::util::{fail, set};

/// On the clip: what it showed before, and the time of that with which the film begins.
pub const ORIGINAL: &str = "rendered:original";
pub const FROM: &str = "rendered:from";

fn clip_of(stage: &Stage, path: &PrimPath) -> Result<Clip, CommandError> {
    let t = query::sequence_of(stage, path).and_then(|s| Timeline::read(stage, &s));
    let clip = t.as_ref().and_then(|t| Some(t.clip(path)?.1.clone()));
    clip.ok_or_else(|| fail(format!("{path} is no clip of a sequence")))
}

/// Lets a clip show `source`, whose time is `later` than that of what it shows now.
fn show(
    tx: &mut Transaction<'_>,
    clip: &Clip,
    source: &PrimPath,
    later: Time,
) -> Result<(), CommandError> {
    let params = ReplaceParams {
        clips: vec![clip.path.clone()],
        source: source.clone(),
        shows: clip.place.clip_time(clip.place.start()) + later,
        at: None,
        linked: false,
    };
    ReplaceSource.run(tx, params)?;
    Ok(())
}

pub struct ReplaceRendered;

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceRenderedParams {
    pub clip: PrimPath,
    /// The film, as for `item.import`.
    pub file: ImportFile,
    /// The time of what the clip shows with which it begins.
    pub from: Time,
    /// The folder of the project it goes into; that of footage when left out.
    pub parent: Option<PrimPath>,
}

impl Command for ReplaceRendered {
    type Params = ReplaceRenderedParams;
    type Output = PrimPath;
    const ID: &'static str = "clip.render_replace";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Render and Replace";
    const DESCRIPTION: &'static str = "Let a clip show a film that was made of what it shows: the film is imported, the clip stays where it is and as it is, and remembers what it showed (`clip.restore_rendered`).";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: ReplaceRenderedParams,
    ) -> Result<PrimPath, CommandError> {
        let clip = clip_of(tx.stage(), &p.clip)?;
        let own = clip.source.clone();
        let own = own.ok_or_else(|| fail(format!("{} shows nothing", p.clip)))?;
        if clip.remapped || clip.hold.is_some() {
            return Err(fail("a clip whose time is remapped is not replaced"));
        }
        // (One that was rendered before still remembers the first of all.)
        let view = tx.stage().prim(&p.clip);
        let before = view.as_ref().and_then(|v| {
            let first = v.value(ORIGINAL)?.as_prim_ref()?.clone();
            let from = v.value(FROM).and_then(Value::as_time);
            Some((first, from.unwrap_or_default()))
        });
        let files = json!({"files": [p.file], "parent": p.parent});
        let files: ImportParams = serde_json::from_value(files).map_err(|e| fail(e.to_string()))?;
        let made = ImportItems.run(tx, files)?.items.into_iter().next();
        let made = made.ok_or_else(|| fail("the film was not imported"))?;
        show(tx, &clip, &made, Time::ZERO - p.from)?;
        let (first, from) = match before {
            Some((first, from)) => (first, from + p.from),
            None => (own, p.from),
        };
        set(tx, &clip.path, ORIGINAL, Value::PrimRef(first))?;
        set(tx, &clip.path, FROM, Value::Time(from))?;
        Ok(made)
    }
}

pub struct RestoreRendered;

#[derive(Deserialize, JsonSchema)]
pub struct RestoreRenderedParams {
    /// Those that show no film of this kind stay as they are.
    pub clips: Vec<PrimPath>,
}

impl Command for RestoreRendered {
    type Params = RestoreRenderedParams;
    type Output = ();
    const ID: &'static str = "clip.restore_rendered";
    const TITLE: &'static str = "Restore Unrendered";
    const DESCRIPTION: &'static str =
        "Let clips show again what they showed before `clip.render_replace`.";

    fn run(&self, tx: &mut Transaction<'_>, p: RestoreRenderedParams) -> Result<(), CommandError> {
        for path in &p.clips {
            let view = tx.stage().prim(path);
            let own = view.and_then(|v| {
                let first = v.value(ORIGINAL)?.as_prim_ref()?.clone();
                let from = v.value(FROM).and_then(Value::as_time);
                Some((first, from.unwrap_or_default()))
            });
            let Some((first, from)) = own else { continue };
            tx.stage().require_prim(&first)?;
            let clip = clip_of(tx.stage(), path)?;
            // (What it showed and since when is forgotten with that.)
            show(tx, &clip, &first, from)?;
        }
        Ok(())
    }
}
