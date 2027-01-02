//! Placement is one transaction, including any documents opened for the drop.
use std::sync::{Arc, Weak};

use bae_app::{AppBuilder, Registry};
use bae_model::{
    Command, CommandError, CommandRegistry, DynCommand, PrimPath, PrimType, Time, Transaction,
    document,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

struct Place(Weak<Registry<dyn DynCommand>>);

pub fn install(app: &mut AppBuilder) {
    let mut commands = CommandRegistry::new();
    commands
        .register(Place(Arc::downgrade(&app.registry::<dyn DynCommand>())))
        .unwrap();
    app.register_arc::<dyn DynCommand>(Place::ID, commands.get(Place::ID).unwrap().clone())
        .unwrap();
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Source {
    Existing(PrimPath),
    Drawing(Value),
    Photo(Value),
    Footage(Value),
}

#[derive(Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Target {
    Project,
    Composition,
    Edit,
    Document,
    Monitor,
}

#[derive(Deserialize, JsonSchema)]
struct Params {
    /// Project paths or prepared import parameters, in drop order.
    sources: Vec<Source>,
    /// What the user dropped them onto.
    target: Target,
    /// Composition or sequence under the pointer.
    open: Option<PrimPath>,
    /// Sequence playhead.
    at: Option<Time>,
    /// Video track under the pointer.
    video: Option<PrimPath>,
}

fn path(v: &Value) -> Result<PrimPath, CommandError> {
    serde_json::from_value(v.clone()).map_err(|e| CommandError::Failed(e.to_string()))
}

fn dimensions(tx: &Transaction<'_>, source: &PrimPath) -> [u32; 2] {
    let stage = tx.stage();
    let size = document::still(stage, source).unwrap_or_else(|| {
        let v = stage.prim(source);
        ["width", "height"].map(|k| {
            v.as_ref()
                .and_then(|v| v.value(k))
                .and_then(bae_model::Value::as_f64)
                .unwrap_or(1.)
        })
    });
    size.map(|n| n.round().max(1.) as u32)
}

impl Command for Place {
    type Params = Params;
    type Output = Value;
    const ID: &'static str = "suite.place";
    const TITLE: &'static str = "Place Documents";
    const DESCRIPTION: &'static str =
        "Import files or reuse documents, then place them in a composition or sequence.";
    const FILESYSTEM: bool = true;

    fn run(&self, tx: &mut Transaction<'_>, p: Params) -> Result<Value, CommandError> {
        let registry = self
            .0
            .upgrade()
            .ok_or_else(|| CommandError::Unknown(Self::ID.into()))?;
        let invoke = |tx: &mut Transaction<'_>, id: &str, params: Value| {
            registry
                .get(id)
                .ok_or_else(|| CommandError::Unknown(id.into()))?
                .run_json(tx, params)
        };
        let mut paths = Vec::new();
        for src in p.sources {
            let item = match src {
                Source::Existing(path) => path,
                Source::Photo(input) => path(&invoke(tx, "photo.open", input)?["path"])?,
                Source::Drawing(input) => path(&invoke(tx, "drawing.open", input)?["path"])?,
                Source::Footage(input) => {
                    let source =
                        path(&invoke(tx, "item.import", json!({"files":[input]}))?["items"][0])?;
                    if p.target == Target::Document {
                        let name = crate::query::display_name_of(tx.stage(), &source);
                        let size = dimensions(tx, &source);
                        let new = invoke(
                            tx,
                            "drawing.create",
                            json!({"name":name,"artboards":[{"size":size}]}),
                        )?;
                        invoke(
                            tx,
                            "art.create",
                            json!({"within":new["layer"],"objects":[{"kind":"image","source":source,"at":[0.,0.]}]}),
                        )?;
                        path(&new["path"])?
                    } else {
                        source
                    }
                }
            };
            paths.push(item);
        }
        let first = paths
            .first()
            .ok_or_else(|| CommandError::Failed("empty drop".into()))?;
        let show = match p.target {
            Target::Composition => {
                let comp = match p.open {
                    Some(comp) => comp,
                    None => {
                        let [width, height] = dimensions(tx, first);
                        let name = crate::query::display_name_of(tx.stage(), first);
                        path(
                            &invoke(
                                tx,
                                "comp.create",
                                json!({"name":name,"width":width,"height":height}),
                            )?["path"],
                        )?
                    }
                };
                for (index, source) in paths.iter().enumerate() {
                    invoke(
                        tx,
                        "layer.create",
                        json!({"comp":comp,"source":source,"kind":"footage","index":index}),
                    )?;
                }
                json!(comp)
            }
            Target::Edit => {
                let parts: Vec<_> = paths
                    .iter()
                    .map(|source| json!({"source":source}))
                    .collect();
                if let Some(sequence) = p.open {
                    let stage = tx.stage();
                    let video = p.video.or_else(|| {
                        stage.children(&sequence).into_iter().find(|t| {
                            stage.prim(t).is_some_and(|v| {
                                v.is_a(&PrimType::TRACK)
                                    && v.value("track_kind").and_then(bae_model::Value::as_str)
                                        == Some("video")
                                    && v.value("locked") != Some(&bae_model::Value::Bool(true))
                            })
                        })
                    });
                    let new: Vec<_> = video.is_none().then_some("video").into_iter().collect();
                    invoke(
                        tx,
                        "clip.place",
                        json!({"sequence":sequence,"video":video,"new_tracks":new,
                        "source":first,"at":p.at.unwrap_or(Time::ZERO),"then":&parts[1..]}),
                    )?;
                    json!(sequence)
                } else {
                    invoke(tx, "sequence.from_items", json!({"items":parts}))?["sequence"].clone()
                }
            }
            Target::Document => json!(first),
            Target::Monitor => return Ok(json!({"monitor":first})),
            Target::Project => Value::Null,
        };
        Ok(json!({"show":show}))
    }
}
