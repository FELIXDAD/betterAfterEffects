use bae_anim::glam::DVec3;
use bae_interop_psd::{
    format::PsdFile,
    import::{Document, Was, describe},
};
use bae_model::{
    AuthorId, CommandRegistry, PrimPath, Stage, Value,
    effect::param_attr,
    psd::{LayerImage, LayerKey},
};
use bae_motion::query;
use serde_json::json;
use std::path::Path;

#[test]
fn reload_reuses_the_asset_when_the_source_layer_moves_or_changes_name() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../bae-interop-psd/tests/fixtures/art.psd");
    let parsed = PsdFile::from_bytes(&std::fs::read(&file).unwrap()).unwrap();
    let mut doc = describe(&parsed).unwrap();
    let mut stage = Stage::new();
    let mut registry = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut registry);
    let author = AuthorId::new("test:psd").unwrap();
    let key = LayerKey::Id(2);
    let sel = LayerImage {
        key,
        canvas: true,
        mask: Default::default(),
    };
    let mut params = json!({"file":file,"document":doc,"kind":"footage","selection":sel,
        "editable":false,"ignore_styles":false,"fps":30.0});
    let out = registry
        .execute(&mut stage, &author, "item.import_photoshop", params.clone())
        .unwrap()
        .output;
    let item = PrimPath::new(out.as_str().unwrap()).unwrap();
    doc.layers.reverse();
    let leaf = doc
        .layers
        .iter_mut()
        .find_map(|l| l.children.as_mut())
        .unwrap();
    leaf.reverse();
    let base = leaf.iter_mut().find(|l| l.key == key).unwrap();
    base.name = "Renamed".into();
    base.styles.clear();
    let found = |doc: &Document, key, name| doc.replacement(&Was::new(key, Some(name)));
    assert_eq!(found(&doc, key, "Base"), Some(key));
    assert_eq!(found(&doc, LayerKey::Index(99), "Renamed"), Some(key));
    assert_eq!(found(&doc, LayerKey::Id(99), "Missing"), None);
    params["document"] = json!(doc);
    params["replace"] = json!(item);
    params["keep_name"] = json!(true);
    let reloaded = registry
        .execute(&mut stage, &author, "item.import_photoshop", params)
        .unwrap()
        .output;
    assert_eq!(reloaded, out);
    let asset = stage.prim(&item).unwrap();
    assert_eq!(asset.value("name").and_then(Value::as_str), Some("Base"));
    assert_eq!(
        asset.value("psd:layer_name").and_then(Value::as_str),
        Some("Renamed")
    );
    assert_eq!(LayerImage::from_asset(&asset), Some(sel));
    assert!(bae_model::asset::file_revision(&asset) > 0);
    assert!(!stage.has_prim(&item.child("layer_styles").unwrap()));
}

#[test]
fn import_preserves_stack_masks_type_and_source_styles_and_undoes_once() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../bae-interop-psd/tests/fixtures/art.psd");
    let parsed = PsdFile::from_bytes(&std::fs::read(&file).unwrap()).unwrap();
    let doc = describe(&parsed).unwrap();
    let mut stage = Stage::new();
    let mut registry = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut registry);
    let author = AuthorId::new("test:psd").unwrap();
    let target = registry
        .execute(&mut stage, &author, "comp.create", json!({}))
        .unwrap()
        .output["path"]
        .as_str()
        .unwrap()
        .to_owned();
    let target_layers = PrimPath::new(&target).unwrap().child("layers").unwrap();
    let result = registry
        .execute(
            &mut stage,
            &author,
            "item.import_photoshop",
            json!({"file":file,"document":doc,"comp":target,
        "kind":"retain_size","editable":true,"ignore_styles":false,"fps":30.0}),
        )
        .unwrap();
    let comp = PrimPath::new(result.output.as_str().unwrap()).unwrap();
    let dropped = stage.children(&target_layers);
    assert_eq!(dropped.len(), 1);
    assert_eq!(
        stage
            .prim(&dropped[0])
            .unwrap()
            .value("source")
            .and_then(Value::as_prim_ref),
        Some(&comp)
    );
    let layers = stage.children(&comp.child("layers").unwrap());
    assert_eq!(layers.len(), 2);
    // Type comes in as its pixels (AE); Layer > Create > Convert to Editable
    // Text makes it a text layer with the type, the baseline where it was.
    let title = stage.prim(&layers[0]).unwrap();
    assert_eq!(title.value("kind").and_then(Value::as_str), Some("footage"));
    let world = |stage: &Stage, local: DVec3| {
        let e = bae_anim::evaluate_comp(stage, &comp, bae_model::Time::ZERO).unwrap();
        e.layer(&layers[0])
            .unwrap()
            .world_matrix
            .transform_point3(local)
    };
    let (_, [ox, oy]) = bae_motion::text_convert::photoshop_text(&stage, &layers[0]).unwrap();
    let baseline = world(&stage, DVec3::new(ox, oy, 0.0));
    let converted = registry
        .execute(
            &mut stage,
            &author,
            "layer.convert_to_editable_text",
            json!({"layers": [layers[0]]}),
        )
        .unwrap()
        .output;
    assert_eq!(converted["layers"][0].as_str(), Some(layers[0].as_str()));
    assert!(world(&stage, DVec3::ZERO).abs_diff_eq(baseline, 1e-9));
    let title = stage.prim(&layers[0]).unwrap();
    assert_eq!(title.value("kind").and_then(Value::as_str), Some("text"));
    assert!(title.value("source").is_none());
    let Some(Value::TextDocument(text)) = title.value("text:source") else {
        panic!("expected an editable point text layer")
    };
    assert_eq!(
        (
            text.text.as_str(),
            text.style.font.as_str(),
            text.style.font_size
        ),
        ("Hello", "TestPS", 18.)
    );
    let group = stage.prim(&layers[1]).unwrap();
    let nested = group.value("source").unwrap().as_prim_ref().unwrap();
    assert_eq!(
        stage.prim(nested).unwrap().value("width"),
        Some(&Value::Int(8)),
        "a group is as large as the document (AE 26.2.1)"
    );
    assert_eq!(stage.children(&layers[1].child("masks").unwrap()).len(), 1);
    let inner = stage.children(&nested.child("layers").unwrap());
    assert_eq!(inner.len(), 2);
    let clipped = stage.prim(&inner[0]).unwrap();
    assert_eq!(clipped.value("enabled"), Some(&Value::Bool(false)));
    assert_eq!(
        clipped.value("track_matte_layer").unwrap().as_prim_ref(),
        Some(&inner[1])
    );
    let base = stage.prim(&inner[1]).unwrap();
    let asset = base.value("source").unwrap().as_prim_ref().unwrap();
    assert_eq!(
        LayerImage::from_asset(&stage.prim(asset).unwrap())
            .unwrap()
            .key,
        LayerKey::Id(2)
    );
    assert_eq!(stage.children(&inner[1].child("masks").unwrap()).len(), 2);
    for owner in [asset, &inner[1]] {
        let style = stage.prim(&owner.child("layer_styles").unwrap()).unwrap();
        assert_eq!(style.value(&param_attr(106)), Some(&Value::Float(17.5)));
    }
    assert!(stage.undo(&author).is_some(), "the conversion");
    assert!(stage.undo(&author).is_some());
    assert!(!stage.has_prim(&comp));
    assert!(stage.children(&target_layers).is_empty());
}

/// Replace Footage ▸ With Layered Comp, as AE 26.2.1 does it: the item gives way to a
/// composition in its folder, the layers that showed it show that, in every composition and
/// locked ones too; what is theirs stays. A layer that went by the item's name takes the
/// new one, one with a name of its own keeps it, and none goes on after the end of its source.
#[test]
fn footage_gives_way_to_its_layered_composition() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../bae-interop-psd/tests/fixtures/art.psd");
    let parsed = PsdFile::from_bytes(&std::fs::read(&file).unwrap()).unwrap();
    let doc = describe(&parsed).unwrap();
    let mut stage = Stage::new();
    let mut registry = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut registry);
    let author = AuthorId::new("test:psd").unwrap();
    let path = |v: &serde_json::Value| {
        PrimPath::new(v.as_str().or_else(|| v["path"].as_str()).unwrap()).unwrap()
    };
    let run = |stage: &mut Stage, id: &str, params| {
        registry.execute(stage, &author, id, params).unwrap().output
    };
    let folder = path(&run(
        &mut stage,
        "folder.create",
        json!({"name": "Pictures"}),
    ));
    let footage = json!({"file": file, "document": doc, "kind": "footage", "parent": folder,
        "editable": true, "ignore_styles": false, "fps": 25.0});
    let item = path(&run(&mut stage, "item.import_photoshop", footage.clone()));
    let other = path(&run(&mut stage, "item.import_photoshop", footage));
    let mut layers = Vec::new();
    for (source, name) in [(&item, None), (&item, Some("Mine")), (&other, None)] {
        let comp = json!({"width": 100, "height": 80, "duration": 40_000_000_000_i64});
        let comp = path(&run(&mut stage, "comp.create", comp));
        let layer = json!({"comp": comp, "kind": "footage", "source": source, "name": name});
        layers.push(path(&run(&mut stage, "layer.create", layer)));
    }
    let set =
        |path: &PrimPath, attr: &str, value| json!({"path": path, "attr": attr, "value": value});
    run(
        &mut stage,
        "attr.set",
        set(
            &layers[0],
            "transform:position",
            json!(Value::Vec3([20.0, 30.0, 0.0])),
        ),
    );
    run(
        &mut stage,
        "attr.set",
        set(&layers[0], "locked", json!(Value::Bool(true))),
    );

    let layered = json!({"file": file, "document": doc, "kind": "retain_size", "parent": folder,
        "replace": item, "editable": true, "ignore_styles": false, "fps": 25.0});
    let comp = path(&run(&mut stage, "item.import_photoshop", layered));
    assert!(!stage.has_prim(&item));
    assert_eq!(comp.parent().as_ref(), Some(&folder));
    let name = |path: &PrimPath| query::display_name_of(&stage, path);
    let source = |layer: &PrimPath| {
        let v = stage.prim(layer).unwrap();
        v.value("source").and_then(Value::as_prim_ref).cloned()
    };
    assert_eq!(
        layers.iter().map(&source).collect::<Vec<_>>(),
        [Some(comp.clone()), Some(comp.clone()), Some(other.clone())]
    );
    assert_eq!(name(&comp), "art");
    assert_eq!(name(&layers[0]), "art");
    assert_eq!(name(&layers[1]), "Mine");
    assert_ne!(name(&layers[2]), "art", "another item of the same file");
    for layer in &layers[..2] {
        assert_eq!(
            query::layer_kind(&stage, layer).as_deref(),
            Some("pre_comp")
        );
    }
    let moved = stage.prim(&layers[0]).unwrap();
    assert_eq!(
        moved.value("transform:position"),
        Some(&Value::Vec3([20.0, 30.0, 0.0]))
    );
    assert_eq!(moved.value("locked"), Some(&Value::Bool(true)));
    // Its layers as large as what is in them, a group as large as the document.
    let sizes: Vec<_> = query::comp_layers(&stage, &comp)
        .iter()
        .map(|l| {
            let source = source(l).unwrap();
            let v = stage.prim(&source).unwrap();
            ["width", "height"].map(|a| v.value(a).and_then(Value::as_f64).unwrap())
        })
        .collect();
    assert_eq!(sizes, [[2.0, 1.0], [8.0, 6.0]]);
    assert!(stage.undo(&author).is_some(), "one step");
    assert!(stage.has_prim(&item) && !stage.has_prim(&comp));
    let shown = |layer: &PrimPath| stage.prim(layer).unwrap().value("source").cloned();
    assert_eq!(shown(&layers[0]), Some(Value::PrimRef(item)));
}
