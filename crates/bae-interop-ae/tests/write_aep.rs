//! Construct the document without using an AE project as a template.
use bae_interop_ae::{Interchange, aep, format::Generator, names};
use bae_model::{
    AttrSpec, Ease, FrameRate, Interpolation, Keyframe, PrimPath, PrimSpec, PrimTree, PrimType,
    Time, Value,
};

/// The definitions of the effects these projects use (expression controls),
/// as the app's registry gives them.
fn controls(m: &str) -> Option<bae_model::EffectDef> {
    use bae_model::effect::{EffectParamDef, ParamKind};
    let (name, kind, default) = match m {
        "ADBE Slider Control" => (
            "Slider Control",
            ParamKind::Slider {
                valid_min: -1e6,
                valid_max: 1e6,
                slider_min: 0.,
                slider_max: 100.,
                precision: 2,
                integer: false,
                display: "none".into(),
            },
            Value::Float(0.),
        ),
        "ADBE Checkbox Control" => ("Checkbox Control", ParamKind::Checkbox, Value::Bool(false)),
        _ => return None,
    };
    Some(bae_model::EffectDef {
        match_name: m.into(),
        name: name.into(),
        category: String::new(),
        plugin: None,
        params: vec![EffectParamDef {
            id: 1,
            name: name.into(),
            match_name: Some(format!("{m}-0001")),
            kind,
            default: Some(default),
            flags: Default::default(),
        }],
        thread_safe: true,
        gpu: false,
    })
}
const CONTROLS: fn(&str) -> Option<bae_model::EffectDef> = controls;

fn node(name: &str, ty: PrimType, attributes: Vec<(&str, Value)>) -> PrimTree {
    let mut spec = PrimSpec::def(ty);
    for (k, v) in attributes {
        spec.attrs.insert(k.into(), AttrSpec::with_value(v));
    }
    PrimTree {
        name: name.into(),
        spec,
        children: vec![],
    }
}
fn group(name: &str, child: PrimTree) -> PrimTree {
    PrimTree {
        name: name.into(),
        spec: PrimSpec::default(),
        children: vec![child],
    }
}
fn example() -> Interchange {
    let mut doc = Interchange::new(Generator {
        name: "test".into(),
        version: "1".into(),
    });
    let asset = node(
        "Tile",
        PrimType::ASSET,
        vec![
            ("width", Value::Int(80)),
            ("height", Value::Int(60)),
            ("kind", Value::Enum("solid".into())),
            ("solid_color", Value::Color([1., 0.25, 0., 1.])),
        ],
    );
    let mut comp = node(
        "Main",
        PrimType::COMP,
        vec![
            ("width", Value::Int(320)),
            ("height", Value::Int(180)),
            ("frame_rate", Value::FrameRate(FrameRate::FPS_25)),
            ("duration", Value::Time(Time::from_seconds(2.))),
        ],
    );
    let mut layer = node(
        "Moving",
        PrimType::LAYER,
        vec![
            ("name", Value::String("动画层".into())),
            ("kind", Value::Enum("solid".into())),
            (
                "source",
                Value::PrimRef(PrimPath::new("/assets/Tile").unwrap()),
            ),
        ],
    );
    let mut attr = AttrSpec::default();
    let mut k = Keyframe::linear(Value::Vec3([60., 90., 0.]));
    k.spatial_out = Some([1., 2., 0.]);
    k.interp_out = Interpolation::Bezier;
    k.ease_out.push(Ease {
        speed: 200.,
        influence: 55.,
    });
    attr.keyframes.insert(Time::ZERO, k);
    attr.keyframes.insert(
        Time::from_seconds(1.),
        Keyframe::linear(Value::Vec3([260., 90., 0.])),
    );
    layer.spec.attrs.insert(
        names::encode_names(&["ADBE Transform Group", "ADBE Position"]).into(),
        attr,
    );
    layer.spec.attrs.insert(
        names::encode_names(&["ADBE Transform Group", "ADBE Anchor Point"]).into(),
        AttrSpec::with_value(Value::Vec3([32., 15., 0.])),
    );
    comp.children.push(group("layers", layer));
    doc.prims = vec![group("assets", asset), group("comps", comp)];
    doc
}
/// Folders in folders as deep as projects have them that were imported into each other again and
/// again (51 in one that a user sent): what is in the last one is there, and is written again.
#[test]
fn folders_inside_each_other() {
    for deep in [60, 200] {
        let mut doc = example();
        let path = |n: usize| format!("/folders/F{n}");
        let folders = (0..deep).map(|n| {
            let mut attributes = vec![("name", Value::String(format!("folder {n}")))];
            if n > 0 {
                let within = PrimPath::new(&path(n - 1)).unwrap();
                attributes.push(("ae:parentFolder", Value::PrimRef(within)));
            }
            node(&format!("F{n}"), PrimType::FOLDER, attributes)
        });
        let folders = folders.collect();
        doc.prims.push(PrimTree {
            children: folders,
            ..group("folders", node("x", PrimType::FOLDER, vec![]))
        });
        let last = PrimPath::new(&path(deep - 1)).unwrap();
        let comp = &mut doc.prims[1].children[0];
        let within = AttrSpec::with_value(Value::PrimRef(last));
        comp.spec.attrs.insert("ae:parentFolder".into(), within);
        let mut bytes = aep::encode(&doc, &CONTROLS).unwrap();
        for _ in 0..2 {
            let back = aep::read_aep(&bytes, "deep.aep").unwrap();
            let folders = back.root("folders").unwrap();
            assert_eq!(folders.children.len(), deep);
            let within = |tree: &PrimTree| {
                let folder = tree.spec.attrs.get("ae:parentFolder")?.value.clone()?;
                let name = folder.as_prim_ref()?.name().to_owned();
                folders.children.iter().find(|f| f.name == name)
            };
            let comp = &back.root("comps").unwrap().children[0];
            let mut at = within(comp);
            let mut up = 0;
            while let Some(folder) = at {
                (at, up) = (within(folder), up + 1);
            }
            assert_eq!(up, deep);
            bytes = aep::encode(&back, &CONTROLS).unwrap();
        }
    }
}

/// Compositions of up to 999 fps are written (AE 26 takes 1–999; the
/// writer used to stop at AE CS6's 99) and read back at their rate.
#[test]
fn fast_comps_are_written_up_to_999_fps() {
    for fps in [120, 500, 999] {
        let mut doc = example();
        let comp = &mut doc.prims[1].children[0];
        comp.spec.attrs.insert(
            "frame_rate".into(),
            AttrSpec::with_value(Value::FrameRate(FrameRate::new(fps, 1))),
        );
        let bytes = aep::encode(&doc, &CONTROLS).unwrap();
        let back = aep::read_aep(&bytes, "fast.aep").unwrap();
        let attrs = &back.root("comps").unwrap().children[0].spec.attrs;
        assert_eq!(
            attrs["frame_rate"].value,
            Some(Value::FrameRate(FrameRate::new(fps, 1))),
            "{fps} fps"
        );
    }
}
#[test]
fn binary_project_has_no_external_template() {
    let doc = example();
    let bytes = aep::encode(&doc, &CONTROLS).unwrap();
    assert_eq!(
        bytes.len(),
        u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize + 8
    );
    let back = aep::read_aep(&bytes, "test.aep").unwrap();
    let comp = &back
        .prims
        .iter()
        .find(|g| g.name == "comps")
        .unwrap()
        .children[0];
    assert_eq!(comp.spec.attrs["width"].value, Some(Value::Int(320)));
    let layer = &comp.children[0].children[0];
    assert_eq!(
        layer.spec.attrs["name"].value,
        Some(Value::String("动画层".into()))
    );
    assert_eq!(
        layer.spec.attrs["ae:ADBE_Transform_Group:ADBE_Anchor_Point"].value,
        Some(Value::Vec3([32., 15., 0.]))
    );
    let keys = &layer.spec.attrs["ae:ADBE_Transform_Group:ADBE_Position"].keyframes;
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[&Time::ZERO].spatial_out, Some([1., 2., 0.]));
    assert_eq!(keys[&Time::ZERO].interp_out, Interpolation::Bezier);
    assert!((keys[&Time::ZERO].ease_out[0].influence - 55.).abs() < 1e-6);
    assert_eq!(
        keys[&Time::from_seconds(1.)].value,
        Value::Vec3([260., 90., 0.])
    );
}
/// A layer whose footage is not in the project any more shows a placeholder:
/// the project can be saved.
#[test]
fn a_layer_without_its_source_shows_a_placeholder() {
    let mut doc = example();
    doc.prims.remove(0);
    let bytes = aep::encode(&doc, &CONTROLS).unwrap();
    let back = aep::read_aep(&bytes, "x.aep").unwrap();
    let list = |name: &str| {
        let list = back.prims.iter().find(|t| t.name == name).unwrap();
        list.children.clone()
    };
    let [asset] = &list("assets")[..] else {
        panic!("one item");
    };
    let value = |t: &bae_model::PrimTree, k: &str| t.spec.attrs[k].value.clone().unwrap();
    assert_eq!(value(asset, "kind"), Value::Enum("placeholder".into()));
    let layers = &list("comps")[0].children[0].children;
    let source = PrimPath::new(&format!("/assets/{}", asset.name)).unwrap();
    assert!(!layers.is_empty());
    for layer in layers {
        assert_eq!(value(layer, "source"), Value::PrimRef(source.clone()));
    }
}

#[test]
fn expression_marker_mask_effect_and_text_survive_binary_encoding() {
    use bae_model::{BezierPath, Expression, TextDocument};
    let mut doc = example();
    let comp = &mut doc.prims[1].children[0];
    let l = &mut comp.children[0].children[0];
    let mut rotation = AttrSpec::with_value(Value::Float(12.));
    rotation.expression = Some(Expression::new("value + time * 5"));
    l.spec
        .attrs
        .insert("ae:ADBE_Transform_Group:ADBE_Rotate_Z".into(), rotation);
    let mask = node(
        "Cut",
        PrimType::MASK,
        vec![(
            "ae:ADBE_Mask_Shape",
            Value::Bezier(
                BezierPath {
                    vertices: vec![[2., 2.], [70., 8.], [40., 52.]],
                    in_tangents: vec![[0., 0.]; 3],
                    out_tangents: vec![[0., 0.]; 3],
                    closed: true,
                    feather: vec![],
                }
                .into(),
            ),
        )],
    );
    l.children.push(group("masks", mask));
    l.children.push(group(
        "markers",
        node(
            "cue",
            PrimType::MARKER,
            vec![
                ("time", Value::Time(Time::from_seconds(1.))),
                ("comment", Value::String("Hello".into())),
            ],
        ),
    ));
    l.children.push(group(
        "effects",
        node(
            "Gain",
            PrimType::EFFECT,
            vec![
                ("match_name", Value::String("ADBE Slider Control".into())),
                ("param:0001", Value::Float(17.)),
            ],
        ),
    ));
    let mut text = node(
        "Writer",
        PrimType::LAYER,
        vec![
            ("kind", Value::Enum("text".into())),
            (
                "ae:ADBE_Text_Properties:ADBE_Text_Document",
                Value::TextDocument(Box::new(TextDocument::new("字(幕)🎬", "ArialMT", 42.))),
            ),
        ],
    );
    text.children.push(group(
        "animators",
        node(
            "Reveal",
            PrimType::TEXT_ANIMATOR,
            vec![(
                "ae:ADBE_Text_Animator_Properties:ADBE_Text_Opacity",
                Value::Float(50.),
            )],
        ),
    ));
    comp.children[0].children.push(text);
    let mut shape = node(
        "Box",
        PrimType::LAYER,
        vec![("kind", Value::Enum("shape".into()))],
    );
    shape.children.push(group(
        "contents",
        node(
            "Rectangle",
            PrimType::RECT,
            vec![
                (
                    "match_name",
                    Value::String("ADBE Vector Shape - Rect".into()),
                ),
                ("ae:ADBE_Vector_Rect_Size", Value::Vec2([28., 50.])),
            ],
        ),
    ));
    comp.children[0].children.push(shape);
    let back = aep::read_aep(&aep::encode(&doc, &CONTROLS).unwrap(), "nested.aep").unwrap();
    let layers = &back
        .prims
        .iter()
        .find(|g| g.name == "comps")
        .unwrap()
        .children[0]
        .children[0]
        .children;
    assert_eq!(layers.len(), 3);
    let l = &layers[0];
    assert_eq!(
        l.spec.attrs["ae:ADBE_Transform_Group:ADBE_Rotate_Z"]
            .expression
            .as_ref()
            .unwrap()
            .source,
        "value + time * 5"
    );
    let first = |key: &str| {
        &l.children.iter().find(|g| g.name == key).unwrap().children[0]
            .spec
            .attrs
    };
    assert_eq!(
        first("markers")["comment"].value,
        Some(Value::String("Hello".into()))
    );
    assert_eq!(
        first("effects")["param:0001"].value,
        Some(Value::Float(17.))
    );
    let Some(Value::Bezier(path)) = &first("masks")["ae:ADBE_Mask_Shape"].value else {
        panic!("missing mask")
    };
    assert!((path.vertices[2][1] - 52.).abs() < 1e-4);
    let Some(Value::TextDocument(text)) =
        &layers[1].spec.attrs["ae:ADBE_Text_Properties:ADBE_Text_Document"].value
    else {
        panic!("missing text")
    };
    assert_eq!(text.text, "字(幕)🎬");
    assert_eq!(text.style.font_size, 42.);
    assert_eq!(layers[1].children[0].children[0].spec.attrs["ae:ADBE_Text_Animator_Properties:ADBE_Text_Opacity"].value,Some(Value::Float(50.)));
    assert_eq!(
        layers[2].children[0].children[0].spec.attrs["ae:ADBE_Vector_Rect_Size"].value,
        Some(Value::Vec2([28., 50.]))
    );
}

#[test]
fn box_text_keeps_utf16_style_ranges_and_source_keys() {
    use bae_model::{StyleRun, TextDocument};
    let mut doc = example();
    let mut text = TextDocument::new("A🎬B", "ArialMT", 24.);
    text.box_size = Some([200., 100.]);
    text.box_position = Some([-100., -50.]);
    let mut emph = text.style.clone();
    emph.font = "Arial-BoldMT".into();
    emph.font_size = 42.;
    emph.tsume = 50.;
    text.runs.push(StyleRun {
        start: 2,
        style: emph.clone(),
    });
    let key = "ae:ADBE_Text_Properties:ADBE_Text_Document";
    let mut spec = AttrSpec::default();
    for (time, value) in [(0., text), (1., TextDocument::new("Last", "ArialMT", 32.))] {
        spec.keyframes.insert(
            Time::from_seconds(time),
            Keyframe::linear(Value::TextDocument(Box::new(value))),
        );
    }
    let mut title = node(
        "Title",
        PrimType::LAYER,
        vec![("kind", Value::Enum("text".into()))],
    );
    title.spec.attrs.insert(key.into(), spec);
    doc.prims[1].children[0].children[0].children.push(title);
    let back = aep::read_aep(&aep::encode(&doc, &CONTROLS).unwrap(), "box.aep").unwrap();
    let layer = &back.root("comps").unwrap().children[0].children[0].children[1];
    let keys = &layer.spec.attrs[key].keyframes;
    assert_eq!(keys.len(), 2);
    let Value::TextDocument(d) = &keys[&Time::ZERO].value else {
        panic!("missing source text")
    };
    assert_eq!(d.text, "A🎬B");
    assert_eq!(d.runs[0].start, 2);
    assert_eq!(d.runs[0].style.font, emph.font);
    assert_eq!(d.runs[0].style.font_size, 42.);
    assert_eq!((d.style.tsume, d.runs[0].style.tsume), (0., 50.));
    assert_eq!(d.box_size, Some([200., 100.]));
    assert_eq!(d.box_position, Some([-100., -50.]));
}

/// The Geometry Options BAE does not draw are kept where a script puts them, and written.
#[test]
fn a_bent_layer_keeps_its_geometry_options() {
    let mut doc = example();
    let layer = &mut doc.prims[1].children[0].children[0].children[0];
    let bend = [
        ("ae:ADBE_Plane_Options_Group:ADBE_Plane_Curvature", 30.),
        ("ae:ADBE_Plane_Options_Group:ADBE_Plane_Subdivision", 12.),
    ];
    for (key, v) in bend {
        let v = AttrSpec::with_value(Value::Float(v));
        layer.spec.attrs.insert(key.into(), v);
    }
    let bytes = aep::encode(&doc, &CONTROLS).unwrap();
    let back = aep::read_aep(&bytes, "x.aep").unwrap();
    let comps = back.prims.iter().find(|t| t.name == "comps").unwrap();
    let layer = &comps.children[0].children[0].children[0];
    for (key, v) in bend {
        let read = layer.spec.attrs.get(key).and_then(|a| a.value.clone());
        assert_eq!(read, Some(Value::Float(v)), "{key}");
    }
}

#[test]
fn orientation_and_jpeg_survive_a_rename_with_an_opaque_effect() {
    let mut doc = example();
    let asset = &mut doc.prims[0].children[0];
    asset.spec.attrs.remove("solid_color");
    asset.spec.attrs.insert(
        "file:original".into(),
        AttrSpec::with_value(Value::String("/tmp/test.JPEG".into())),
    );
    asset.spec.attrs.insert(
        "kind".into(),
        AttrSpec::with_value(Value::Enum("footage".into())),
    );
    let layer = &mut doc.prims[1].children[0].children[0].children[0];
    layer.spec.attrs.insert(
        "kind".into(),
        AttrSpec::with_value(Value::Enum("footage".into())),
    );
    layer
        .spec
        .attrs
        .insert("three_d".into(), AttrSpec::with_value(Value::Bool(true)));
    let key = "ae:ADBE_Transform_Group:ADBE_Orientation";
    let mut spec = AttrSpec::default();
    for (t, a) in [(0., [8., 12., 15.]), (1., [15., 24., 0.])] {
        spec.keyframes
            .insert(Time::from_seconds(t), Keyframe::linear(Value::Vec3(a)));
    }
    layer.spec.attrs.insert(key.into(), spec);
    let effect = node(
        "Check",
        PrimType::EFFECT,
        vec![
            ("match_name", Value::String("ADBE Checkbox Control".into())),
            ("param:0001", Value::Float(1.)),
        ],
    );
    layer.children.push(group("effects", effect));
    let bytes = aep::encode(&doc, &CONTROLS).unwrap();
    assert!(bytes.windows(4).any(|w| w == b"pdnm"));
    assert!(bytes.windows(4).any(|w| w == b"ZPEG"));
    // An unencodable property on an unedited group must not prevent the rename.
    let layer = &mut doc.prims[1].children[0].children[0].children[0];
    layer.children[0].children[0].spec.attrs.insert(
        "param:0002".into(),
        AttrSpec::with_value(Value::Bytes(vec![1, 2, 3].into())),
    );
    let mut edited = doc.clone();
    edited.prims[1].children[0].children[0].children[0]
        .spec
        .attrs
        .insert(
            "name".into(),
            AttrSpec::with_value(Value::String("Edited".into())),
        );
    let patched = aep::encode_edits(&bytes, &doc, &edited, &CONTROLS).unwrap();
    let back = aep::read_aep(&patched, "out.aep").unwrap();
    let layer = &back.root("comps").unwrap().children[0].children[0].children[0];
    assert_eq!(
        layer.spec.attrs["name"].value,
        Some(Value::String("Edited".into()))
    );
    assert_eq!(
        layer.spec.attrs[key].keyframes[&Time::ZERO].value,
        Value::Vec3([8., 12., 15.])
    );
    assert!(patched.windows(4).any(|w| w == b"pdnm"));
}

#[test]
fn movie_uses_a_rational_duration_and_fixed_point_rate() {
    let mut doc = example();
    let asset = &mut doc.prims[0].children[0];
    asset.spec.attrs.remove("solid_color");
    for (key, val) in [
        ("kind", Value::Enum("footage".into())),
        ("file:original", Value::String("/tmp/movie.mp4".into())),
        ("duration", Value::Time(Time::from_seconds(2.))),
        ("frame_rate", Value::FrameRate(FrameRate::FPS_25)),
    ] {
        asset
            .spec
            .attrs
            .insert(key.into(), AttrSpec::with_value(val));
    }
    let bytes = aep::encode(&doc, &CONTROLS).unwrap();
    let at = bytes.windows(4).position(|w| w == b"sspc").unwrap() + 8;
    assert_eq!(&bytes[at + 150..at + 154], &25u32.to_be_bytes());
    let back = aep::read_aep(&bytes, "movie.aep").unwrap();
    let attrs = &back.root("assets").unwrap().children[0].spec.attrs;
    assert_eq!(
        attrs["duration"].value,
        Some(Value::Time(Time::from_seconds(2.)))
    );
    assert_eq!(
        attrs["frame_rate"].value,
        Some(Value::FrameRate(FrameRate::FPS_25))
    );
}

/// Footage with alpha is said to have it, as in AE's own projects: with the record of a
/// file without, AE 26.2.1 shows it opaque. (BAE knows by `alpha_mode`, which only a file
/// with alpha has.)
#[test]
fn footage_with_alpha_is_not_written_as_opaque() {
    let record = |file: &str, alpha: Option<&str>| {
        let mut doc = example();
        let asset = &mut doc.prims[0].children[0];
        asset.spec.attrs.remove("solid_color");
        let mut attrs = vec![
            ("kind", Value::Enum("footage".into())),
            ("file:original", Value::String(format!("/tmp/{file}"))),
        ];
        attrs.extend(alpha.map(|a| ("alpha_mode", Value::Enum(a.into()))));
        for (key, value) in attrs {
            let spec = AttrSpec::with_value(value);
            asset.spec.attrs.insert(key.into(), spec);
        }
        let bytes = aep::encode(&doc, &CONTROLS).unwrap();
        let at = bytes.windows(4).position(|w| w == b"sspc").unwrap() + 8;
        let back = aep::read_aep(&bytes, "p.aep").unwrap();
        let attrs = &back.root("assets").unwrap().children[0].spec.attrs;
        let read = attrs.get("alpha_mode").and_then(|a| a.value.clone());
        let read = read.map(|v| v.as_str().unwrap().to_owned());
        // How deep it is, and how its alpha is taken: 0 straight, 1 premultiplied, 2
        // ignored, 3 there is none.
        (bytes[at + 63], bytes[at + 73], read)
    };
    for file in ["a.png", "a.tif", "a.tga", "a.psd", "a.webp", "a.mov"] {
        for (alpha, mode) in [("straight", 0), ("premultiplied", 1), ("ignore", 2)] {
            let (depth, written, read) = record(file, Some(alpha));
            assert_eq!((written, read.as_deref()), (mode, Some(alpha)), "{file}");
            assert!(depth == 32 || depth == 64, "{file}: {depth}");
        }
        let (_, written, read) = record(file, None);
        assert_eq!((written, read), (3, None), "{file}");
    }
}

/// What [`rewrite`] does to a chunk: given its id (for a list, its type)
/// and body, the new body, or `None` to leave the chunk out.
type ChunkEdit = dyn Fn(&[u8; 4], &[u8]) -> Option<Vec<u8>>;

/// `bytes` (an .aep) with its chunks rewritten by `edit` (a chunk's id,
/// for a list its type too, and body; `None` leaves the chunk out).
fn rewrite(bytes: &[u8], edit: &ChunkEdit) -> Vec<u8> {
    fn chunks(mut data: &[u8], out: &mut Vec<u8>, edit: &ChunkEdit) {
        while data.len() >= 8 {
            let id: [u8; 4] = data[..4].try_into().unwrap();
            let size = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
            let body = &data[8..8 + size];
            data = &data[(8 + size + size % 2).min(data.len())..];
            let ty: [u8; 4] = if &id == b"LIST" {
                body[..4].try_into().unwrap()
            } else {
                id
            };
            let Some(body) = edit(&ty, body) else {
                continue;
            };
            let start = out.len();
            out.extend(id);
            out.extend([0; 4]);
            if &id == b"LIST" && &ty != b"btdk" {
                out.extend(&body[..4]);
                chunks(&body[4..], out, edit);
            } else {
                out.extend(&body);
            }
            let len = out.len() - start - 8;
            out[start + 4..start + 8].copy_from_slice(&(len as u32).to_be_bytes());
            if len % 2 == 1 {
                out.push(0);
            }
        }
    }
    let mut out = bytes[..12].to_vec();
    chunks(&bytes[12..], &mut out, edit);
    let len = out.len() - 8;
    out[4..8].copy_from_slice(&(len as u32).to_be_bytes());
    out
}

/// `bytes` (an .aep) as AE wrote it before 2023: each layer's header
/// (`ldta`) ends before the matte layer (its last 4 bytes).
fn before_2023(bytes: &[u8]) -> Vec<u8> {
    rewrite(bytes, &|ty, body| {
        Some(if ty == b"ldta" {
            assert_eq!(body.len(), 164);
            body[..160].to_vec()
        } else {
            body.to_vec()
        })
    })
}

/// Before AE 2023 a layer's track matte was the layer above it and the
/// file names no matte layer: read so (as AE 26 opens such a project).
/// A file from AE 2023 on keeps what it names: a matte type without a
/// matte layer is no matte.
#[test]
fn track_mattes_of_projects_before_2023_are_the_layer_above() {
    let mut doc = example();
    let comp = &mut doc.prims[1].children[0];
    let solid = |name: &str, matte: Option<(&str, Option<&str>)>| {
        let mut attrs = vec![
            ("name", Value::String(name.into())),
            ("kind", Value::Enum("solid".into())),
            (
                "source",
                Value::PrimRef(PrimPath::new("/assets/Tile").unwrap()),
            ),
        ];
        if let Some((mode, layer)) = matte {
            attrs.push(("track_matte", Value::Enum(mode.into())));
            if let Some(l) = layer {
                attrs.push((
                    "track_matte_layer",
                    Value::PrimRef(PrimPath::new(&format!("/comps/Main/layers/{l}")).unwrap()),
                ));
            }
        }
        node(name, PrimType::LAYER, attrs)
    };
    comp.children[0].children = vec![
        solid("Matte", None),
        solid("Footage", Some(("alpha", None))),
        solid("Plate", Some(("luma_inverted", Some("Matte")))),
    ];
    let mattes = |bytes: &[u8]| {
        let back = aep::read_aep(bytes, "mattes.aep").unwrap();
        let comp = &back
            .prims
            .iter()
            .find(|g| g.name == "comps")
            .unwrap()
            .children[0];
        comp.children[0]
            .children
            .iter()
            .map(|l| {
                let attr = |k: &str| l.spec.attrs.get(k).and_then(|a| a.value.clone());
                let mode = match attr("track_matte") {
                    Some(Value::Enum(m)) => m,
                    _ => "none".into(),
                };
                let layer = match attr("track_matte_layer") {
                    Some(Value::PrimRef(p)) => p.as_str().rsplit('/').next().unwrap().to_owned(),
                    _ => String::new(),
                };
                (l.name.clone(), mode, layer)
            })
            .collect::<Vec<_>>()
    };
    let s = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
    let bytes = aep::encode(&doc, &CONTROLS).unwrap();
    assert_eq!(
        mattes(&bytes),
        [
            s("Matte", "none", ""),
            s("Footage", "alpha", ""),
            s("Plate", "luma_inverted", "Matte"),
        ]
    );
    assert_eq!(
        mattes(&before_2023(&bytes)),
        [
            s("Matte", "none", ""),
            s("Footage", "alpha", "Matte"),
            s("Plate", "luma_inverted", "Footage"),
        ]
    );
}

/// The expression engine is saved and read as AE names it; a project
/// before AE 16.0 (no engine saved) runs on Legacy ExtendScript.
#[test]
fn the_expression_engine_is_kept_and_old_projects_are_extendscript() {
    let engine = |bytes: &[u8]| {
        let back = aep::read_aep(bytes, "engine.aep").unwrap();
        let project = back.prims.iter().find(|p| p.name == "project").unwrap();
        project.spec.attrs["expression_engine"].value.clone()
    };
    let doc = example();
    let bytes = aep::encode(&doc, &CONTROLS).unwrap();
    assert_eq!(engine(&bytes), Some(Value::Enum("javascript".into())));
    let before_16 = rewrite(&bytes, &|ty, body| (ty != b"ExEn").then(|| body.to_vec()));
    assert!(before_16.len() < bytes.len());
    assert_eq!(engine(&before_16), Some(Value::Enum("extendscript".into())));

    let mut doc = example();
    doc.prims.push(node(
        "project",
        PrimType::PROJECT,
        vec![("expression_engine", Value::Enum("extendscript".into()))],
    ));
    let bytes = aep::encode(&doc, &CONTROLS).unwrap();
    // As AE 26.2.1 saves a Legacy ExtendScript project.
    assert!(bytes.windows(12).any(|w| w == b"extendscript"));
    assert_eq!(engine(&bytes), Some(Value::Enum("extendscript".into())));
}

/// How much of its layer a layer parameter reads (the menu beside it: Source,
/// Masks, Effects & Masks) goes with the layer, as AE 26.2.1 keeps it.
#[test]
fn what_a_layer_parameter_reads_is_kept() {
    fn matte(m: &str) -> Option<bae_model::EffectDef> {
        use bae_model::effect::{EffectParamDef, ParamKind};
        (m == "Test Matte").then(|| bae_model::EffectDef {
            match_name: m.into(),
            name: "Matte".into(),
            category: String::new(),
            plugin: None,
            params: vec![EffectParamDef {
                id: 1,
                name: "From".into(),
                match_name: Some("Test Matte-0001".into()),
                kind: ParamKind::Layer,
                default: None,
                flags: Default::default(),
            }],
            thread_safe: true,
            gpu: false,
        })
    }
    const MATTE: fn(&str) -> Option<bae_model::EffectDef> = matte;
    let stage = bae_model::effect::param_attr(bae_model::effect::layer_stage_id(1));
    for (menu, ae) in [(1, 0_i32), (2, -2), (3, -1)] {
        let mut doc = example();
        let effect = node(
            "Matte",
            PrimType::EFFECT,
            vec![
                ("match_name", Value::String("Test Matte".into())),
                (
                    "param:0001",
                    Value::PrimRef(PrimPath::new("/comps/Main/layers/Moving").unwrap()),
                ),
                (&stage, Value::Int(menu)),
            ],
        );
        doc.prims[1].children[0].children[0].children[0]
            .children
            .push(group("effects", effect));
        let bytes = aep::encode(&doc, &MATTE).unwrap();
        // (0: the effect's own layer, and its definition.)
        let kept: Vec<i32> = (bytes.windows(12))
            .filter(|w| w.starts_with(b"tdps\0\0\0\x04"))
            .map(|w| i32::from_be_bytes(w[8..].try_into().unwrap()))
            .filter(|n| *n != 0)
            .collect();
        assert_eq!(kept, if ae == 0 { vec![] } else { vec![ae] });
        let back = aep::read_aep(&bytes, "matte.aep").unwrap();
        let layer = &back.root("comps").unwrap().children[0].children[0].children[0];
        let effects = layer.children.iter().find(|c| c.name == "effects").unwrap();
        let attrs = &effects.children[0].spec.attrs;
        assert!(matches!(attrs["param:0001"].value, Some(Value::PrimRef(_))));
        let read = attrs.get(stage.as_str()).and_then(|a| a.value.clone());
        assert_eq!(read, (menu != 1).then_some(Value::Int(menu)));

        // The way the app saves: a new file, and what was changed into the file it opened.
        let mut project = bae_model::Stage::new();
        let path = std::path::Path::new("/nonexistent/matte.aep");
        bae_interop_ae::open_document_into(&back, path, &mut project, &MATTE).unwrap();
        let export =
            |of: &bae_model::Stage| bae_interop_ae::export::export(of, &Default::default());
        let stages = |bytes: &[u8]| -> Vec<i32> {
            let tags = bytes
                .windows(12)
                .filter(|w| w.starts_with(b"tdps\0\0\0\x04"));
            let all = tags.map(|w| i32::from_be_bytes(w[8..].try_into().unwrap()));
            all.filter(|n| *n != 0).collect()
        };
        let before = export(&project);
        assert_eq!(stages(&aep::encode(&before, &MATTE).unwrap()), kept);
        let mut look = vec![PrimPath::root()];
        let effect = std::iter::from_fn(|| {
            let path = look.pop()?;
            look.extend(project.children(&path));
            Some(path)
        })
        .find(|path| {
            project
                .prim(path)
                .is_some_and(|p| p.is_a(&PrimType::EFFECT))
        });
        let effect = effect.expect("the effect was opened");
        let (next, ae) = [(2, -2), (3, -1), (2, -2)][menu as usize - 1];
        let set = serde_json::json!({"path": effect, "attr": stage, "value": Value::Int(next)});
        bae_model::CommandRegistry::with_builtins()
            .execute(
                &mut project,
                &bae_model::AuthorId::new("user:test").unwrap(),
                "attr.set",
                set,
            )
            .unwrap();
        let after = aep::with_ids(export(&project), Some((&before, &bytes)));
        let edited = aep::encode_edits(&bytes, &before, &after, &MATTE).unwrap();
        assert_eq!(stages(&edited), [ae], "{menu} to {next}");
    }
}
