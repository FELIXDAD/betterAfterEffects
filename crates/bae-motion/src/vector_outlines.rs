//! Layer ▸ Create ▸ Create Shapes from Vector Layer (AE-SHP, AE-TXT-077's
//! sibling): a layer showing an Illustrator or PDF file (vector footage,
//! asset `kind` `vector`) gets a shape layer "<name> Outlines" directly above
//! it with the file's artwork as editable groups, paths, fills and strokes
//! (bae-interop-ai, the same layout as AE: "Group 1", "Path 1", "Fill 1" …),
//! the source layer's timing, parent, 3D switch, transform, masks and effects;
//! the source layer's Video switch is turned off. The contents keep the
//! footage's pixel coordinates, so the shapes cover the artwork exactly.

use bae_model::art_layer::ArtLayer;
use bae_model::{Command, CommandError, PrimPath, PrimType, Stage, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::query;
use crate::text_outlines::{OutlinesOutput, outlines_shape_layer};
use crate::util::{child, create, ensure_unlocked, fail, set};

/// The vector footage item `layer` shows, if any.
pub fn vector_source(stage: &Stage, layer: &PrimPath) -> Option<PrimPath> {
    let view = stage.prim(layer)?;
    let asset = query::static_value(&view, "source")?.as_prim_ref()?.clone();
    let kind = query::static_value(&stage.prim(&asset)?, "kind")?;
    (kind.as_str() == Some("vector")).then_some(asset)
}

/// The file of a footage item (its path when imported), if it is there.
fn asset_file(stage: &Stage, asset: &PrimPath) -> Option<std::path::PathBuf> {
    let file = bae_model::asset::AssetFile::from_prim(&stage.prim(asset)?)?;
    let path = std::path::PathBuf::from(file.original.replace('/', std::path::MAIN_SEPARATOR_STR));
    path.exists().then_some(path)
}

pub struct CreateShapesFromVectorLayer;

#[derive(Deserialize, JsonSchema)]
pub struct CreateShapesFromVectorLayerParams {
    /// Layers showing Illustrator / PDF footage; others are skipped.
    pub layers: Vec<PrimPath>,
    /// Label of the new shape layers (the UI passes Preferences > Labels;
    /// default AE's shape-layer label).
    #[serde(default)]
    pub label: Option<i64>,
}

impl Command for CreateShapesFromVectorLayer {
    type Params = CreateShapesFromVectorLayerParams;
    type Output = OutlinesOutput;
    const ID: &'static str = "layer.create_shapes_from_vector";
    const TITLE: &'static str = "Create Shapes from Vector Layer";
    const DESCRIPTION: &'static str = "Layer > Create > Create Shapes from Vector Layer: a shape layer \"<name> Outlines\" above each layer showing an Illustrator or PDF file, with the file's first artboard (or the one layer of the file the item is) as editable groups, paths, fills and strokes in the footage's coordinates, the layer's timing, parent, 3D switch, transform, masks and effects; the source layer's Video switch is turned off.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<OutlinesOutput, CommandError> {
        let mut layers = Vec::new();
        for layer in &p.layers {
            let Some(asset) = vector_source(tx.stage(), layer) else {
                continue;
            };
            ensure_unlocked(tx.stage(), [layer])?;
            let file = asset_file(tx.stage(), &asset)
                .ok_or_else(|| fail(format!("{asset}: the file is missing")))?;
            let one = tx.stage().prim(&asset);
            let one = one.and_then(|asset| ArtLayer::from_asset(&asset));
            let (artboard, corner) = bae_interop_ai::read_artwork(&file, one.as_ref())
                .map_err(|e| fail(format!("{}: {e}", file.display())))?;
            let shape = outlines_shape_layer(tx, layer, p.label)?;
            // AE names it after the layer without the file extension
            // ("Logo.ai" → "Logo Outlines").
            let name = query::display_name_of(tx.stage(), layer);
            let lower = name.to_ascii_lowercase();
            if let Some(base) = [".ai", ".pdf", ".eps"]
                .iter()
                .find_map(|ext| {
                    lower
                        .ends_with(ext)
                        .then(|| &name[..name.len() - ext.len()])
                })
                .filter(|b| !b.is_empty())
            {
                set(
                    tx,
                    &shape,
                    "name",
                    Value::String(crate::names::outlines_name(base)),
                )?;
            }
            let contents = child(&shape, query::CONTENTS)?;
            if !tx.stage().has_prim(&contents) {
                create(tx, &contents, PrimType::FOLDER, None)?;
            }
            bae_interop_ai::write_vector_contents(tx, &artboard, corner, &contents)
                .map_err(|e| fail(e.to_string()))?;
            crate::layer::hide(tx, layer)?;
            layers.push(shape);
        }
        if layers.is_empty() {
            return Err(fail("Select a layer showing Illustrator or PDF footage."));
        }
        Ok(OutlinesOutput { layers })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    /// A one-page PDF with a red filled square and a blue stroked line.
    fn pdf() -> Vec<u8> {
        let content = b"1 0 0 rg 10 10 50 50 re f 0 0 1 RG 4 w 70 20 m 90 50 l S";
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 80] /Contents 4 0 R >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                content.len(),
                String::from_utf8_lossy(content)
            ),
        ];
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn vector_footage_becomes_groups_of_paths_fills_and_strokes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Logo.pdf");
        std::fs::write(&file, pdf()).unwrap();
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
            json!({"width": 200, "height": 200, "fps": 30}),
        );
        let imported = run(
            &mut stage,
            "item.import",
            json!({"comp": comp["path"], "files": [{"path": file, "attrs": {
                "kind": Value::Enum("vector".into()),
                "width": Value::Int(100),
                "height": Value::Int(80),
            }}]}),
        );
        let layer = PrimPath::new(imported["layers"][0].as_str().unwrap()).unwrap();
        assert!(vector_source(&stage, &layer).is_some());
        let out = run(
            &mut stage,
            "layer.create_shapes_from_vector",
            json!({"layers": [layer]}),
        );
        let shape = PrimPath::new(out["layers"][0].as_str().unwrap()).unwrap();
        assert_eq!(query::display_name_of(&stage, &shape), "Logo Outlines");
        let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
        assert_eq!(
            query::comp_layers(&stage, &comp),
            vec![shape.clone(), layer.clone()]
        );
        let enabled = query::static_value(&stage.prim(&layer).unwrap(), "enabled");
        assert_eq!(enabled, Some(Value::Bool(false)));
        // The shape layer sits where the footage is (same anchor and position).
        let at = |l: &PrimPath, a: &str| query::static_value(&stage.prim(l).unwrap(), a);
        assert_eq!(
            at(&shape, "transform:anchor_point"),
            at(&layer, "transform:anchor_point")
        );
        assert_eq!(
            at(&shape, "transform:position"),
            at(&layer, "transform:position")
        );
        let groups = stage.children(&shape.child("contents").unwrap());
        assert_eq!(groups.len(), 2, "{groups:?}");
        let items = |g: &PrimPath| -> Vec<String> {
            stage
                .children(&g.child("contents").unwrap())
                .iter()
                .map(|c| query::display_name_of(&stage, c))
                .collect()
        };
        let all: Vec<Vec<String>> = groups.iter().map(items).collect();
        assert!(
            all.contains(&vec!["Path 1".to_owned(), "Fill 1".to_owned()]),
            "{all:?}"
        );
        assert!(
            all.contains(&vec!["Path 1".to_owned(), "Stroke 1".to_owned()]),
            "{all:?}"
        );
    }
}
