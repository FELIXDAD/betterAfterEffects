//! Assemble editable walkthroughs from local assets. A kit never embeds the
//! external car. Only the studio owns geometry and the camera keyframes.
use super::{
    Document,
    author::{Builder, float, text, time, vec3},
};
use anyhow::{Context, Result, ensure};
use bae_model::Value;
use bae_render::{model, toon};
use serde_json::{Value as Json, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

const PALETTE: &str = include_str!("../../../../../tools/rimcycles/demo911/三渲二.json");
const W: f64 = 1920.;
const X: f64 = W / 2.;
const FLOOR: f64 = 780.;

fn flag(v: bool) -> Json {
    json!({"type":"bool","value":v})
}
fn reference(v: &Json) -> Json {
    json!({"type":"prim_ref","value":v})
}
fn rgba(hex: &str) -> Result<[f64; 4]> {
    let [r, g, b] = toon::rgb(hex)
        .context("invalid palette color")?
        .map(|v| f64::from(v) / 255.);
    Ok([r, g, b, 1.])
}

pub(crate) fn run(app: &bae_app::App, dirs: &bae_platform::AppDirs) -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(2).map(PathBuf::from).collect();
    let result = (|| -> Result<()> {
        ensure!(
            (2..=4).contains(&args.len()),
            "better --assemble-911 MODEL.glb NEW_DIRECTORY [Y_ROTATION] [ARTWORK.bae]"
        );
        let folder = &args[1];
        let path = if args[0].is_file() {
            args[0].clone()
        } else {
            folder.join(args[0].file_name().context("missing model name")?)
        };
        let model = std::path::absolute(path)?;
        ensure!(model.is_file(), "missing model {}", model.display());
        let yaw = args
            .get(2)
            .map(|p| p.to_string_lossy().parse::<f64>())
            .transpose()?
            .unwrap_or(180.);
        ensure!(
            yaw.is_finite() && yaw.rem_euclid(180.) == 0.,
            "expected a model along the X axis, use 0 or 180"
        );
        let mut doc = Document::new(None);
        doc.add_module_commands(app);
        doc.set_blocks_folder(dirs.cache.clone());
        let art = args.get(3);
        if let Some(path) = art {
            doc.replace(Document::load_template(path)?);
        }
        let mut b = Builder(&mut doc);
        let car = Car::import(&mut b, &model, yaw)?;
        linked(&mut b, &car)?;
        let names = [
            "911 成片.bpr",
            "911 包装.bae",
            "911 影棚.bblend",
            "911 标注.bai",
            "911 背景.bps",
            "911 调色.brp",
        ];
        doc.clear_undo();
        doc.mark_saved();
        doc.mark_versions_saved();
        ensure!(
            super::bookmarks(doc.stage()).is_some(),
            "missing workspace bookmarks"
        );
        fs::create_dir_all(folder)?;
        for name in names {
            ensure!(!folder.join(name).exists(), "destination exists: {name}");
        }
        let primary = folder.join(names[0]);
        doc.save_a_copy(&primary)?;
        let reopened = Document::load_template(&primary)?;
        doc.replace(reopened);
        let views = super::bookmarks(doc.stage()).context("cannot read saved bookmarks")?;
        for p in [
            &views.logo,
            &views.background,
            &views.intro,
            &views.cube,
            &views.clip,
        ] {
            ensure!(doc.stage().has_prim(p), "missing after reopen: {p}");
        }
        for name in &names[1..] {
            let mut out = fs::File::create_new(folder.join(name))?;
            std::io::copy(&mut fs::File::open(&primary)?, &mut out)?;
        }
        println!("Saved and reopened {}", primary.display());
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("911: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn category(name: &str) -> &'static str {
    let name = name.to_lowercase();
    for (group, aliases) in [
        ("车漆", &["车漆", "顶漆", "车身漆", "body", "paint"][..]),
        ("玻璃", &["玻璃", "车窗", "后窗", "glass"]),
        ("轮胎", &["轮胎", "tyre", "tire"]),
        ("中心锁", &["中心锁", "hub", "lock"]),
        ("轮圈", &["轮毂", "轮圈", "rim"]),
        ("尾灯", &["尾灯", "红色反光片", "rear", "tail"]),
        (
            "大灯",
            &[
                "导光条",
                "大灯",
                "灯罩",
                "空白车牌",
                "plate",
                "head",
                "lamp",
            ],
        ),
    ] {
        if aliases.iter().any(|a| name.contains(a)) {
            return group;
        }
    }
    "黑件_尾翼_进气口"
}

struct Car {
    asset: Json,
    scale: f64,
    position: [f64; 3],
    yaw: f64,
    colors: Json,
    paint: String,
}
impl Car {
    fn import(b: &mut Builder<'_>, path: &Path, yaw: f64) -> Result<Self> {
        let source = model::load(path).map_err(anyhow::Error::msg)?;
        let [lo, hi] = source.bounds();
        let length = f64::from((hi[0] - lo[0]) * source.size);
        ensure!(length > 0. && hi[1] > lo[1], "empty car geometry");
        let scale = 4572. * 0.33 / length;
        let height = f64::from((hi[1] - lo[1]) * source.size) * scale;
        let mut palette: Json = serde_json::from_str(PALETTE)?;
        let custom = path.with_file_name("三渲二.json");
        if custom.is_file() {
            palette = serde_json::from_slice(&fs::read(custom)?)?;
        }
        let map = path.with_file_name("材质映射.json");
        let map: Json = if map.is_file() {
            serde_json::from_slice(&fs::read(map)?)?
        } else {
            json!({})
        };
        let mut colors = json!({"*":palette["*"]});
        let mut paint = String::new();
        for (i, m) in source.materials.iter().enumerate() {
            let name = if m.name.is_empty() {
                format!("#{i}")
            } else {
                m.name.clone()
            };
            let slot = map[&name].as_str().unwrap_or_else(|| category(&name));
            if slot == "车漆" && paint.is_empty() {
                paint = name.clone();
            }
            ensure!(palette[slot].is_object(), "unknown palette entry {slot}");
            colors[&name] = palette[slot].clone();
            if slot == "车漆" {
                let entry = colors[&name]
                    .as_object_mut()
                    .context("missing paint style")?;
                entry.remove("bands");
                entry.insert(
                    "paint".into(),
                    json!(if name.contains("顶漆") {
                        "model:roof_color"
                    } else {
                        "model:body_color"
                    }),
                );
            }
        }
        if paint.is_empty() {
            eprintln!("No paint slot matched. Set 材质映射.json beside the GLB to choose one.");
        }
        let input = bae_motion::ImportFile {
            name: path.file_name().map(|n| n.to_string_lossy().into_owned()),
            path: path.to_string_lossy().into_owned(),
            markers: vec![],
            folder: None,
            attrs: [
                ("kind".into(), Value::Enum("model".into())),
                ("width".into(), Value::Int(1000)),
                ("height".into(), Value::Int(1000)),
                ("model:top_in_layer".into(), Value::Bool(false)),
                (
                    "model:anchor".into(),
                    Value::Vec3(source.centre.map(|x| f64::from(x) * model::UNIT_PIXELS)),
                ),
                ("cycles:package".into(), Value::Bool(true)),
            ]
            .into(),
        };
        let asset = b.run("item.import", json!({"files":[input]}))?["items"][0].clone();
        ensure!(asset.is_string(), "model import did not produce an asset");
        for attr in ["model:body_color", "model:roof_color"] {
            b.set(
                &asset,
                attr,
                json!({"type":"color","value":rgba("#FF8A3D")?}),
            )?;
        }
        Ok(Self {
            asset,
            position: [X, FLOOR - height * 0.5, 0.],
            scale: scale * 100. / model::UNIT_PIXELS,
            yaw,
            colors,
            paint,
        })
    }
    fn place(&self, b: &mut Builder<'_>, comp: &Json, colors: &Json) -> Result<Json> {
        let car = b.run(
            "layer.create",
            json!({"comp":comp,"kind":"footage","name":"911","source":self.asset}),
        )?["path"]
            .clone();
        b.set(&car, "transform:position", vec3(self.position))?;
        b.set(&car, "transform:scale", vec3([self.scale; 3]))?;
        b.set(&car, "transform:rotation_y", float(self.yaw))?;
        b.set(
            &car,
            "material:casts_shadows",
            json!({"type":"int","value":1}),
        )?;
        b.set(&car, toon::ATTR, text(&colors.to_string()))?;
        b.set(&car, "preview:paint", text(&self.paint))?;
        b.set(comp, "preview:subject", reference(&car))?;
        b.set(
            comp,
            "renderer",
            json!({"type":"enum","value":"advanced_3d"}),
        )?;
        Ok(car)
    }
}
fn comp(b: &mut Builder<'_>, name: &str, duration: f64, fps: u32) -> Result<Json> {
    Ok(b.run(
        "comp.create",
        json!({"name":name,"width":1920,"height":1080,"fps":fps,"duration":time(duration)}),
    )?["path"]
        .clone())
}
fn layer(
    b: &mut Builder<'_>,
    target: &Json,
    kind: &str,
    name: &str,
    source: &Json,
) -> Result<Json> {
    Ok(b.run(
        "layer.create",
        json!({"kind":kind,"name":name,"source":source,"comp":target,"position":[X,540.]}),
    )?["path"]
        .clone())
}
fn key(t: f64, v: Json) -> Json {
    json!({"offset":time(t),"keyframe":{"value":v}})
}
fn track(layer: &Json, attr: &str, keys: Vec<Json>) -> Json {
    json!({"path":layer,"attr":attr,"time":0,"keys":keys})
}
fn camera(b: &mut Builder<'_>, scene: &Json) -> Result<Json> {
    Ok(b.run("layer.create",json!({"kind":"camera","comp":scene,"name":"机位","position_3d":[0.,250.,-3020.],"point_of_interest":[X,516.,0.],"camera":{"camera_type":"two_node","zoom":3000.}}))?["path"].clone())
}
fn lighting(b: &mut Builder<'_>, scene: &Json) -> Result<()> {
    b.run("layer.create",json!({"name":"主光","kind":"light","comp":scene,"position_3d":[760.,-20.,-500.],"point_of_interest":[X,FLOOR,0.],"light":{"light_type":"parallel","intensity":100.,"casts_shadows":true}}))?;
    Ok(())
}
fn linked(b: &mut Builder<'_>, car: &Car) -> Result<()> {
    let studio = comp(b, "911 影棚", 12., 30)?;
    let wrap = comp(b, "911 包装", 12., 30)?;
    b.set(&studio, "cycles:enabled", flag(true))?;
    b.set(&studio, "cycles:samples", float(1.))?;
    b.set(&studio, "cycles:transparent", flag(true))?;
    let mut colors = car.colors.clone();
    for (_, v) in colors.as_object_mut().unwrap() {
        if let Some(fields) = v.as_object_mut() {
            fields.remove("keys");
        }
    }
    let body = car.place(b, &studio, &colors)?;
    lighting(b, &studio)?;
    let cam = camera(b, &studio)?;
    // Temporary motion from the supplied three-quarter camera positions.
    b.run(
        "key.paste_many",
        json!({"items":[track(&cam,"transform:position",vec![
        key(0.,vec3([0.,250.,-3020.])),key(6.,vec3([3116.385,249.195,-2156.385])),
        key(12.,vec3([0.,250.,-3020.]))])]}),
    )?;
    let subject = layer(b, &wrap, "pre_comp", "911 影棚", &studio)?;
    b.set(&subject, "cycles:enabled", flag(false))?;
    b.set(&subject, "preview:subject", reference(&body))?;
    // Only the scan interval reveals the flat instance. Elsewhere the
    // lower track supplies the car, not a pre-rendered plate.
    b.run("key.paste_many",json!({"items":[track(&subject,"transform:opacity",
        [(0.,0.),(4.,0.),(4.5,100.),(7.5,100.),(8.,0.),(12.,0.)].into_iter().map(|(t,v)|key(t,float(v))).collect())]}))?;
    let linked = camera(b, &wrap)?;
    let attrs = [
        ("transform:position", "transform.position"),
        ("transform:point_of_interest", "transform.pointOfInterest"),
        ("transform:orientation", "transform.orientation"),
        ("transform:rotation_x", "transform.xRotation"),
        ("transform:rotation_y", "transform.yRotation"),
        ("transform:rotation", "transform.zRotation"),
        ("camera:zoom", "cameraOption.zoom"),
    ];
    let edits:Vec<_>=attrs.into_iter().map(|(a,p)|json!({"path":linked,"attr":a,"source":format!("comp(\"911 影棚\").layer(\"机位\").{p}")})).collect();
    b.run("attr.set_expressions", json!({"items":edits}))?;
    let anchor = b.run(
        "layer.create",
        json!({"kind":"null","comp":studio,"name":"跟踪点"}),
    )?["path"]
        .clone();
    b.set(&anchor, "three_d", flag(true))?;
    b.set(&anchor, "transform:position", vec3([1320., 540., -280.]))?;
    let title=b.run("layer.create",json!({"kind":"text","name":"标注文字","text":"911","comp":wrap,"position":[1360.,425.],"font_size":54.,"color":[1.,1.,1.,1.]}))?["path"].clone();
    let board=b.run("drawing.create",json!({"name":"标注","layer":"标注线","artboards":[{"name":"标注","origin":[0.,0.],"size":[320.,240.]}]}))?;
    let line=b.run("art.create",json!({"within":board["layer"],"objects":[{"kind":"path","name":"引线","outline":[{"anchors":[[160.,120.],[210.,70.],[300.,70.]]}],"set":{"fill:kind":{"type":"enum","value":"none"},"stroke:kind":{"type":"enum","value":"color"},"stroke:color":{"type":"color","value":[1.,1.,1.,1.]},"stroke:width":float(2.)}}]}))?;
    let guide = layer(b, &wrap, "footage", "引线", &board["artboards"][0])?;
    let photo = b.run(
        "photo.create",
        json!({"name":"标注点","size":[10,10],"background":{"color":[1.,1.,1.]}}),
    )?;
    let dot = layer(b, &wrap, "footage", "标注点", &photo["path"])?;
    let mut follow = Vec::new();
    for (p, offset) in [(&title, [54, -64]), (&guide, [0, 0]), (&dot, [0, 0])] {
        let src = format!(
            "var s=comp(\"911 影棚\").layer(\"跟踪点\"); var p=s.toComp(s.anchorPoint); [p[0]+{},p[1]+{}]",
            offset[0], offset[1]
        );
        follow.push(json!({"path":p,"attr":"transform:position","source":src}));
    }
    b.run("attr.set_expressions", json!({"items":follow}))?;
    let seq=b.run("sequence.create",json!({"name":"911 成片","width":1920,"height":1080,"frame_rate":{"num":30,"den":1},"video_tracks":2,"audio_tracks":0}))?;
    let mut clips = vec![];
    for (i, (name, src)) in [("911 影棚", &studio), ("911 包装", &wrap)]
        .into_iter()
        .enumerate()
    {
        let track = &seq["video_tracks"][i];
        b.set(track, "name", text(name))?;
        let clip = b.run(
            "clip.place",
            json!({"source":src,"at":0,"video":track,"source_in":0,"source_out":time(12.)}),
        )?["clips"][0]
            .clone();
        if i == 0 {
            b.set(&clip, "cycles:enabled", flag(true))?;
        }
        clips.push(clip);
    }
    b.run(
        "effect.apply",
        json!({"layers":[clips[0]],"match_name":"ADBE Lumetri","values":{"param:0007":float(0.)}}),
    )?;
    let marker = json!({"logo":line["paths"][0],"background":photo["layer"],"intro":wrap,"cube":body,"icons":studio,"clip":clips[0],"start":0.0});
    b.set(&seq["sequence"], "preview:demo", text(&marker.to_string()))?;
    println!(
        "{}",
        json!({"studio":studio,"wrap":wrap,"asset":car.asset,"body":body,"title":title,"camera":cam,"scene_layer":subject,"sequence":seq["sequence"],"clips":clips})
    );
    Ok(())
}
