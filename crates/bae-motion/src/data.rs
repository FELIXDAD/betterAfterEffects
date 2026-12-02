//! Data layers (AE's data-driven animation): a JSON, CSV, TSV or mgJSON
//! footage item added to a comp makes a layer without pixels (Video switch
//! off) whose Data group lists the file's values. Each value is a layer
//! attribute `data:<path>` (path indices joined by `_`) holding the value at
//! the start and AE's expression `footage("<item>").dataValue([path])`
//! (`.toFixed(n)` on mgJSON number streams); CSV and TSV add Number of Rows
//! (`data:rows`). Checked in AE 26.2.1 (aectl, 2026-12-02).
//!
//! `data.create_keyframes` is Animation ▸ Keyframe Assistant ▸ Create
//! Keyframes from Data (also Layer ▸ Create): the mgJSON streams' samples
//! become linear keyframes on their properties (the expression stays, as in
//! AE); values that do not change get none.

use std::sync::Arc;

use bae_model::data::{DataSource, DataValue, NodeKind, OutlineNode};
use bae_model::{
    AttrSpec, Command, CommandError, Expression, Keyframe, PrimPath, Stage, Time, Transaction,
    Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::query;
use crate::util::{ensure_unlocked, set, write_attr};

/// Layer attribute: CSV / TSV Number of Rows.
pub const ROWS: &str = "data:rows";

/// The layer attribute of the data value at `path`.
pub fn stream_attr(path: &[usize]) -> String {
    let parts: Vec<String> = path.iter().map(usize::to_string).collect();
    format!("data:{}", parts.join("_"))
}

/// The data footage item `layer` shows and its parsed data.
pub fn layer_data(stage: &Stage, layer: &PrimPath) -> Option<(PrimPath, Arc<DataSource>)> {
    let view = stage.prim(layer)?;
    let asset = query::static_value(&view, "source")?.as_prim_ref()?.clone();
    let data = bae_model::data::of_asset(&stage.prim(&asset)?)?;
    Some((asset, data))
}

fn value_of(v: Option<DataValue>, text: bool) -> Value {
    match v {
        Some(DataValue::Number(n)) if !text => Value::Float(n),
        Some(DataValue::Number(n)) => Value::String(n.to_string()),
        Some(DataValue::String(s)) => Value::String(s),
        Some(DataValue::Array(a)) => Value::Float(a.first().copied().unwrap_or(0.0)),
        None if text => Value::String(String::new()),
        None => Value::Float(0.0),
    }
}

/// Writes a new data layer's Data properties (called by `layer.create`).
pub(crate) fn add_streams(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    asset: &PrimPath,
) -> Result<(), CommandError> {
    let Some(view) = tx.stage().prim(asset) else {
        return Ok(());
    };
    let Some(data) = bae_model::data::of_asset(&view) else {
        return Ok(());
    };
    let name = query::display_name_of(tx.stage(), asset)
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    // AE: data layers draw nothing; their Video switch is off.
    set(tx, layer, "enabled", Value::Bool(false))?;
    if let Some(rows) = data.rows() {
        set(tx, layer, ROWS, Value::Float(rows as f64))?;
    }
    fn walk(
        tx: &mut Transaction<'_>,
        layer: &PrimPath,
        data: &DataSource,
        name: &str,
        nodes: &[OutlineNode],
    ) -> Result<(), CommandError> {
        for n in nodes {
            let (text, decimals) = match &n.kind {
                NodeKind::Group(children) => {
                    walk(tx, layer, data, name, children)?;
                    continue;
                }
                NodeKind::Static { text } => (*text, None),
                NodeKind::Dynamic { text, decimals } => (*text, *decimals),
            };
            let path: Vec<String> = n.path.iter().map(usize::to_string).collect();
            let mut source = format!("footage(\"{name}\").dataValue([{}])", path.join(","));
            if let (false, Some(d)) = (text, decimals) {
                source.push_str(&format!(".toFixed({d})"));
            }
            let spec = AttrSpec {
                value: Some(value_of(data.value(&n.path, 0.0), text)),
                expression: Some(Expression::new(source)),
                ..AttrSpec::default()
            };
            write_attr(tx, layer, &stream_attr(&n.path), spec)?;
        }
        Ok(())
    }
    walk(tx, layer, &data, &name, &data.outline())
}

/// The dynamic (mgJSON) streams under `nodes`: path and whether it is text.
fn dynamic_streams(nodes: &[OutlineNode], out: &mut Vec<Vec<usize>>) {
    for n in nodes {
        match &n.kind {
            NodeKind::Group(c) => dynamic_streams(c, out),
            NodeKind::Dynamic { text: false, .. } => out.push(n.path.clone()),
            _ => {}
        }
    }
}

pub struct CreateKeyframesFromData;

#[derive(Deserialize, JsonSchema)]
pub struct CreateKeyframesFromDataParams {
    /// Data layers: every changing (mgJSON) value of each gets keyframes.
    #[serde(default)]
    pub layers: Vec<PrimPath>,
    /// Or only these Data properties: `{ "path": layer, "attr": "data:1_0" }`.
    #[serde(default)]
    pub properties: Vec<PropertyRef>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct PropertyRef {
    pub path: PrimPath,
    pub attr: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CreateKeyframesFromDataOutput {
    /// The properties that got keyframes.
    pub properties: Vec<PropertyRef>,
}

impl Command for CreateKeyframesFromData {
    type Params = CreateKeyframesFromDataParams;
    type Output = CreateKeyframesFromDataOutput;
    const ID: &'static str = "data.create_keyframes";
    const TITLE: &'static str = "Create Keyframes from Data";
    const DESCRIPTION: &'static str = "Animation > Keyframe Assistant > Create Keyframes from Data: the samples of a data layer's changing (mgJSON) values become linear keyframes on its Data properties (all of a layer's, or the given properties); values that do not change get none.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<CreateKeyframesFromDataOutput, CommandError> {
        let mut targets: Vec<(PrimPath, Vec<usize>)> = Vec::new();
        for layer in &p.layers {
            if let Some((_, data)) = layer_data(tx.stage(), layer) {
                let mut paths = Vec::new();
                dynamic_streams(&data.outline(), &mut paths);
                targets.extend(paths.into_iter().map(|path| (layer.clone(), path)));
            }
        }
        for prop in &p.properties {
            let Some(rest) = prop.attr.strip_prefix("data:") else {
                continue;
            };
            let path: Option<Vec<usize>> = rest.split('_').map(|s| s.parse().ok()).collect();
            if let Some(path) = path {
                targets.push((prop.path.clone(), path));
            }
        }
        let mut out = Vec::new();
        for (layer, path) in targets {
            let Some((_, data)) = layer_data(tx.stage(), &layer) else {
                continue;
            };
            ensure_unlocked(tx.stage(), [&layer])?;
            let times = data.key_times(&path, None, None);
            let values = data.key_values(&path, None, None);
            if times.len() < 2 {
                continue;
            }
            let attr = stream_attr(&path);
            let mut spec = query::attr_spec(tx.stage(), &layer, &attr)
                .cloned()
                .unwrap_or_default();
            for (t, v) in times.into_iter().zip(values) {
                let DataValue::Number(n) = v else {
                    continue;
                };
                // Data time 0 is the layer's start.
                spec.keyframes
                    .insert(Time::from_seconds(t), Keyframe::linear(Value::Float(n)));
            }
            write_attr(tx, &layer, &attr, spec)?;
            out.push(PropertyRef { path: layer, attr });
        }
        Ok(CreateKeyframesFromDataOutput { properties: out })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    const MG: &str = r#"{"version":"MGJSON2.0.0","dataOutline":[
      {"objectType":"dataStatic","displayName":"Title","dataType":{"type":"string"},"value":"Ride","matchName":"title"},
      {"objectType":"dataDynamic","displayName":"Speed","sampleSetID":"s0","matchName":"speed",
       "dataType":{"type":"numberString","numberStringProperties":{"pattern":{"digitsInteger":3,"digitsDecimal":2,"isSigned":true}}},"interpolation":"linear"}],
     "dataDynamicSamples":[{"sampleSetID":"s0","samples":[
       {"time":"2020-01-01T00:00:00.000Z","value":"+010.00"},{"time":"2020-01-01T00:00:01.000Z","value":"+020.00"},{"time":"2020-01-01T00:00:02.000Z","value":"+050.00"}]}]}"#;

    /// A data layer: Video off, a property per value with AE's expression;
    /// the expression reads the data (interpolated at 0.5 s); Create
    /// Keyframes from Data keys the stream at its samples.
    #[test]
    fn data_layers_read_their_file_and_key_its_streams() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ride.mgjson");
        std::fs::write(&file, MG).unwrap();
        let mut reg = CommandRegistry::with_builtins();
        crate::register_commands(&mut reg);
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, id: &str, params| {
            reg.execute(stage, &author, id, params)
                .unwrap_or_else(|e| panic!("{id}: {e}"))
                .output
        };
        let comp = run(
            &mut stage,
            "comp.create",
            json!({"width": 100, "height": 100, "fps": 30}),
        );
        let out = run(
            &mut stage,
            "item.import",
            json!({"comp": comp["path"], "files": [{"path": file, "attrs": {
                "kind": Value::Enum("data".into()),
                "data:format": Value::String("mgjson".into()),
                "data:source": Value::String(MG.into()),
                "duration": Value::Time(Time::from_seconds(2.0)),
            }}]}),
        );
        let layer = PrimPath::new(out["layers"][0].as_str().unwrap()).unwrap();
        let view = stage.prim(&layer).unwrap();
        assert_eq!(
            query::static_value(&view, "enabled"),
            Some(Value::Bool(false))
        );
        let speed = query::attr_spec(&stage, &layer, "data:1").unwrap();
        assert_eq!(
            speed.expression.as_ref().map(|e| e.source.as_str()),
            Some("footage(\"ride.mgjson\").dataValue([1]).toFixed(2)")
        );
        let v = bae_anim::evaluate_attribute(&stage, &layer, "data:1", Time::from_seconds(0.5))
            .unwrap();
        assert_eq!(v, Value::Float(15.0));
        let title = bae_anim::evaluate_attribute(&stage, &layer, "data:0", Time::ZERO).unwrap();
        assert_eq!(title, Value::String("Ride".into()));
        let keyed = run(
            &mut stage,
            "data.create_keyframes",
            json!({"layers": [layer]}),
        );
        assert_eq!(keyed["properties"].as_array().unwrap().len(), 1);
        let keys = &query::attr_spec(&stage, &layer, "data:1")
            .unwrap()
            .keyframes;
        let values: Vec<Value> = keys.values().map(|k| k.value.clone()).collect();
        assert_eq!(
            values,
            [Value::Float(10.0), Value::Float(20.0), Value::Float(50.0)]
        );
        // JSON: footage("x.json").sourceData in any expression.
        let json = r#"[{"Name":"Alpha","Value":10},{"Name":"Beta","Value":25.5}]"#;
        let file = dir.path().join("table.json");
        std::fs::write(&file, json).unwrap();
        run(
            &mut stage,
            "item.import",
            json!({"files": [{"path": file, "attrs": {
                "kind": Value::Enum("data".into()),
                "data:format": Value::String("json".into()),
                "data:source": Value::String(json.into()),
            }}]}),
        );
        let solid = run(
            &mut stage,
            "layer.create",
            json!({"comp": comp["path"], "kind": "solid"}),
        );
        run(
            &mut stage,
            "attr.set_expressions",
            json!({"items": [{"path": solid["path"], "attr": "transform:rotation",
                "source": "footage(\"table.json\").sourceData[1].Value * 2"}]}),
        );
        let solid = PrimPath::new(solid["path"].as_str().unwrap()).unwrap();
        let r =
            bae_anim::evaluate_attribute(&stage, &solid, "transform:rotation", Time::ZERO).unwrap();
        assert_eq!(r, Value::Float(51.0));
    }
}
