//! Rebuild the self-contained walkthrough with the same commands as the editors.
//! Only the preview-tour build needs this authoring code.
use super::author::{Builder, float, vec3, text, time};
use super::Document;
use anyhow::{Context, Result};
use bae_model::TileFormat;
use serde_json::{Value as Json, json};

const WHITE: [f64; 4] = [0.94, 0.96, 1., 1.];
const AMBER: [f64; 4] = [1., 0.53, 0.24, 1.];
type Point = [f64; 2];
const MARK: [Point; 8] = [
    [34., 188.],
    [130., 44.],
    [206., 44.],
    [159., 114.],
    [235., 114.],
    [282., 44.],
    [351., 44.],
    [255., 188.],
];
const FACES: [&str; 6] = [
    "BetterEffects",
    "BetterArtboard",
    "BetterProduction",
    "BetterPhotoStudio",
    "BetterLeonardo",
    "BetterBlend",
];

fn color(v: [f64; 4]) -> Json {
    json!({"type":"color","value":v})
}


/// A single, editable filled outline, with mitered corners.
fn ribbon(points: &[Point], half: f64) -> Vec<Point> {
    let edge = |a: Point, b: Point| {
        let (x, y) = (b[0] - a[0], b[1] - a[1]);
        let len = x.hypot(y);
        [-y / len, x / len]
    };
    let side = |i: usize, w: f64| {
        let p = points[i];
        let u = edge(points[i.saturating_sub(1)], points[i.max(1)]);
        let j = (i + 1).min(points.len() - 1);
        let v = edge(points[j - 1], points[j]);
        let s = w / (1. + u[0] * v[0] + u[1] * v[1]).max(0.1);
        [p[0] + s * (u[0] + v[0]), p[1] + s * (u[1] + v[1])]
    };
    let all = 0..points.len();
    all.clone()
        .map(|i| side(i, half))
        .chain(all.rev().map(|i| side(i, -half)))
        .collect()
}

fn symbol(i: usize) -> Vec<Vec<Point>> {
    let ring = |x: f64, y: f64| -> Vec<Point> {
        (0..=48)
            .map(|k| {
                let a = k as f64 * std::f64::consts::TAU / 48.;
                [x + 37. * a.cos(), y + 37. * a.sin()]
            })
            .collect()
    };
    match i {
        0 => vec![
            vec![
                [24., 80.],
                [100., 38.],
                [176., 80.],
                [100., 122.],
                [24., 80.],
            ],
            vec![[24., 119.], [100., 161.], [176., 119.]],
        ],
        1 => vec![
            (0..=44)
                .map(|k| {
                    let t = k as f64 / 44.;
                    [32. + 136. * t, 148. - 96. * t * t * (3. - 2. * t)]
                })
                .collect(),
            vec![[24., 148.], [78., 148.]],
            vec![[122., 52.], [176., 52.]],
            ring(100., 100.)
                .into_iter()
                .map(|[x, y]| [100. + (x - 100.) * 0.23, 100. + (y - 100.) * 0.23])
                .collect(),
        ],
        2 => vec![
            vec![[75., 147.], [27., 147.], [27., 53.], [110., 53.]],
            vec![[125., 53.], [173., 53.], [173., 147.], [90., 147.]],
            vec![[123., 32.], [77., 168.]],
        ],
        3 => vec![
            vec![
                [162., 104.],
                [162., 146.],
                [152., 156.],
                [48., 156.],
                [38., 146.],
                [38., 54.],
                [48., 44.],
                [121., 44.],
            ],
            vec![
                [68., 124.],
                [96., 115.],
                [164., 47.],
                [154., 37.],
                [86., 105.],
                [68., 124.],
            ],
        ],
        4 => vec![ring(100., 66.), ring(68., 124.), ring(132., 124.)],
        _ => vec![
            vec![
                [100., 25.],
                [165., 62.],
                [165., 138.],
                [100., 175.],
                [35., 138.],
                [35., 62.],
                [100., 25.],
            ],
            vec![[35., 62.], [100., 100.], [165., 62.]],
            vec![[100., 100.], [100., 175.]],
        ],
    }
}

impl Builder<'_> {
    fn animate(
        &mut self,
        path: &Json,
        attr: &str,
        start: f64,
        end: f64,
        a: Json,
        b: Json,
        arc: bool,
    ) -> Result<()> {
        let mut keys = vec![];
        for (t, v, initial) in [(start, a, true), (end, b, false)] {
            let mut k = json!({"value":v});
            if arc {
                if initial {
                    k["spatial_out"] = json!([-36., -16., 0.]);
                } else {
                    k["spatial_in"] = json!([-8., 40., 0.]);
                }
            }
            let key = json!({"path":path,"attr":attr,"time":time(t)});
            keys.push(key.clone());
            let mut p = key;
            p["keyframe"] = k;
            self.run("key.set", p)?;
        }
        self.run("key.ease", json!({"keys":keys}))?;
        Ok(())
    }
    fn fade(&mut self, path: &Json, start: f64, end: f64, show: bool) -> Result<()> {
        let (a, b) = if show { (0., 100.) } else { (100., 0.) };
        self.animate(
            path,
            "transform:opacity",
            start,
            end,
            float(a),
            float(b),
            false,
        )
    }
    fn drawing(&mut self) -> Result<(Json, Json)> {
        let mut boards = vec![json!({"name":"rimfx","origin":[0.,0.],"size":[382.,232.]})];
        let mut objects = vec![
            json!({"kind":"path","name":"rimfx","outline":[{"anchors":ribbon(&MARK,9.),"closed":true}],
            "set":{"fill:kind":{"type":"enum","value":"color"},"fill:color":color(AMBER)}}),
        ];
        for (i, name) in FACES.iter().enumerate() {
            let (x, y) = (414. + (i % 3) as f64 * 226., (i / 3) as f64 * 226.);
            boards.push(json!({"name":name,"origin":[x,y],"size":[200.,200.]}));
            let outline = symbol(i)
                .into_iter()
                .map(|points| {
                    let anchors: Vec<_> = points.into_iter().map(|[a, b]| [x + a, y + b]).collect();
                    json!({"anchors":anchors})
                })
                .collect::<Vec<_>>();
            objects.push(json!({"kind":"path","name":name,"outline":outline,
                "set":{"fill:kind":{"type":"enum","value":"none"},"stroke:kind":{"type":"enum","value":"color"},
                "stroke:width":float(8.),"stroke:color":color([0.75,0.8,0.89,1.])}}));
        }
        let doc = self.run(
            "drawing.create",
            json!({"name":"标志","layer":"rimfx","artboards":boards}),
        )?;
        let art = self.run(
            "art.create",
            json!({"within":doc["layer"],"objects":objects}),
        )?;
        Ok((doc["artboards"].clone(), art["paths"][0].clone()))
    }
    fn background(&mut self) -> Result<(Json, Json)> {
        let doc = self.run(
            "photo.create",
            json!({"name":"背景","size":[1920,1080],"background":"transparent"}),
        )?;
        let blocks = self.0.open_blocks().get().context("No block store")?;
        let format = TileFormat {
            side: 256,
            channels: 4,
            bytes: 1,
        };
        let mut last = Json::Null;
        for (n, name) in ["深色渐变", "细颗粒", "斜边"].iter().enumerate() {
            let layer = if n == 0 {
                self.run(
                    "photo.update_layers",
                    json!({"layers":[doc["layer"]],"name":name}),
                )?;
                doc["layer"].clone()
            } else {
                self.run(
                    "photo.create_layer",
                    json!({"within":doc["path"],"name":name}),
                )?["path"]
                    .clone()
            };
            // Reuse a single grain tile and a strip of gradient tiles. Only the
            // narrow diagonal needs a different tile across each column.
            let mut tiles = vec![];
            for ty in 0..5 {
                for tx in 0..8 {
                    if n == 0 && tx > 0 || n == 1 && (tx > 0 || ty > 0) {
                        continue;
                    }
                    let mut pixels = Vec::with_capacity(256 * 256 * 4);
                    let mut seed = 0x44e5_20adu32;
                    let mut any = false;
                    for k in 0..(256 * 256) {
                        let x = (tx * 256 + k % 256) as f64;
                        let y = (ty * 256 + k / 256) as f64;
                        let pixel = match n {
                            0 => {
                                let i = (19. * (1. - y / 1080.).clamp(0., 1.).powi(2)) as u8;
                                [8 + i, 10 + i, 14 + i, 255]
                            }
                            1 => {
                                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                                if seed >> 28 < 3 {
                                    [218, 224, 242, 5]
                                } else {
                                    [0; 4]
                                }
                            }
                            _ => {
                                let t = (x / 1919.).min(1.);
                                let distance = (y - 965. + 0.149 * x).abs();
                                let alpha = ((2.1 - distance).clamp(0., 1.) * 210.) as u8;
                                if alpha == 0 {
                                    [0; 4]
                                } else {
                                    [
                                        (255. - 165. * t) as u8,
                                        (127. + 48. * t) as u8,
                                        (53. + 202. * t) as u8,
                                        alpha,
                                    ]
                                }
                            }
                        };
                        any |= pixel[3] != 0;
                        pixels.extend(pixel);
                    }
                    if !any {
                        continue;
                    }
                    let key = blocks
                        .put(
                            bae_blocks::Record::new(format, pixels)
                                .context("Invalid background tile")?,
                        )
                        .to_string();
                    for y in ty..if n == 1 { 5 } else { ty + 1 } {
                        for x in tx..if n < 2 { 8 } else { tx + 1 } {
                            tiles.push(json!({"at":[x,y],"block":key}));
                        }
                    }
                }
            }
            self.run("photo.put_pixels", json!({"to":layer,"tiles":tiles}))?;
            last = layer;
        }
        Ok((doc["path"].clone(), last))
    }

    fn comp(&mut self, name: &str) -> Result<Json> {
        Ok(self.run(
            "comp.create",
            json!({"name":name,"width":1920,"height":1080,"fps":25,"duration":time(4.)}),
        )?["path"]
            .clone())
    }
    fn footage(&mut self, c: &Json, name: &str, source: &Json, at: Point) -> Result<Json> {
        Ok(self.run(
            "layer.create",
            json!({"name":name,"comp":c,"kind":"footage","source":source,"position":at}),
        )?["path"]
            .clone())
    }
    fn word(&mut self, c: &Json, word: &str, at: Point, size: f64) -> Result<Json> {
        Ok(self.run("layer.create",json!({"name":word,"comp":c,"kind":"text","text":word,"position":at,"font_size":size,"color":WHITE}))?["path"].clone())
    }
    fn intro(&mut self, bg: &Json, mark: &Json) -> Result<Json> {
        let c = self.comp("片头")?;
        self.footage(&c, "背景", bg, [960., 540.])?;
        let logo = self.footage(&c, "标志", mark, [960., 430.])?;
        self.fade(&logo, 0.84, 1.08, true)?;
        // Draw the centreline, then hand the picture to the live vector
        // artboard. A change to its fill appears in the finished edit.
        let vertices = MARK.map(|[x, y]| [x - 191., y - 226.]);
        let tangents = [[0., 0.]; 8];
        let stroke = self.run(
            "shape.add",
            json!({"comp":c,"kind":"path","path":{
            "vertices":vertices,"in_tangents":tangents,"out_tangents":tangents,"closed":false},
            "stroke":{"color":AMBER,"width":18.}}),
        )?;
        let line = &stroke["layer"];
        self.set(line, "name", text("描线"))?;
        let trim = self.run("shape.add_item", json!({"targets":[line],"item":"trim"}))?;
        self.animate(
            &trim["items"][0],
            "trim:end",
            0.,
            0.92,
            float(0.),
            float(100.),
            false,
        )?;
        self.fade(line, 0.92, 1.08, false)?;
        for (i, (letter, x)) in [
            ("R", 767.),
            ("I", 866.),
            ("M", 929.),
            ("F", 1032.),
            ("X", 1110.),
        ]
        .into_iter()
        .enumerate()
        {
            let t = 0.56 + i as f64 * 0.12;
            let path = self.word(&c, letter, [x, 665.], 85.)?;
            self.animate(
                &path,
                "transform:position",
                t,
                t + 0.68,
                vec3([x + 20., 768., 0.]),
                vec3([x, 665., 0.]),
                true,
            )?;
            self.fade(&path, t, t + 0.52, true)?;
        }
        Ok(c)
    }
    fn icons(&mut self, bg: &Json, boards: &Json) -> Result<Json> {
        let c = self.comp("六个界面")?;
        self.footage(&c, "背景", bg, [960., 540.])?;
        for (i, name) in FACES.iter().enumerate() {
            let x = 235. + 290. * i as f64;
            let t = 0.14 + i as f64 * 0.28;
            let icon = self.footage(&c, name, &boards[i + 1], [x, 465.])?;
            self.animate(
                &icon,
                "transform:position",
                t,
                t + 0.6,
                vec3([x, 354., 0.]),
                vec3([x, 465., 0.]),
                false,
            )?;
            self.fade(&icon, t, t + 0.5, true)?;
            let w = [151., 175., 198., 212., 190., 138.][i];
            let line = self.word(&c, name, [x - w / 2., 626.], 25.)?;
            self.fade(&line, t + 0.38, t + 0.8, true)?;
        }
        Ok(c)
    }
    // A local calibration scene for the viewport. No model or palette is
    // embedded in the binary, and this builder only exists in preview-tour.
    fn calibration(&mut self, file: &std::path::Path) -> Result<(Json, Json)> {
        let c = self.comp("Material")?;
        let source = bae_render::model::load(file).map_err(anyhow::Error::msg)?;
        self.run("layer.create", json!({"comp":c,"kind":"solid","name":"Sky","size":[1920,1080],"color":[244./255.,241./255.,234./255.,1.]}))?;
        let floor = self.run(
            "layer.create_mesh",
            json!({"comp":c,"shape":"plane","name":"Ground"}),
        )?;
        let ground = &floor["path"];
        let scale = 1508. / f64::from(source.size);
        let elevation = 780.;
        let middle = elevation - 1508. * f64::from(source.bounds()[1][1]);
        self.set(ground, "mesh:width", float(8000.))?;
        self.set(ground, "mesh:length", float(8000.))?;
        self.set(ground, "transform:position", vec3([960., elevation, 0.]))?;
        self.set(ground, "transform:rotation_x", float(-90.))?;
        let input = bae_motion::ImportFile {
            path: file.to_string_lossy().into_owned(),
            name: file
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            markers: vec![],
            folder: None,
            attrs: [
                ("kind".into(), bae_model::Value::Enum("model".into())),
                ("width".into(), bae_model::Value::Int(1000)),
                ("height".into(), bae_model::Value::Int(1000)),
            ]
            .into(),
        };
        let model=self.run("item.import_scene",json!({"file":input,"comp":c,"centre":source.centre,"size":source.size,"unit_pixels":bae_render::model::UNIT_PIXELS}))?;
        self.set(
            &model,
            "transform:scale",
            vec3([scale * 100. / bae_render::model::UNIT_PIXELS; 3]),
        )?;
        self.set(&model, "transform:position", vec3([960., middle, 0.]))?;
        self.set(
            &model,
            "material:casts_shadows",
            json!({"type":"int","value":1}),
        )?;
        let path = std::env::var_os("BETTER_SAMPLE_PALETTE").context("Missing palette")?;
        let palette: Json = serde_json::from_slice(&std::fs::read(path)?)?;
        self.set(&model, bae_render::toon::ATTR, text(&palette.to_string()))?;
        self.set(
            ground,
            bae_render::toon::ATTR,
            text(&json!({"*":palette["Ground"]}).to_string()),
        )?;
        self.run("layer.create",json!({"name":"Key","kind":"light","comp":c,"position_3d":[760.,-20.,-500.],"point_of_interest":[960.,780.,0.],
            "light":{"light_type":"parallel","intensity":100.,"casts_shadows":true}}))?;
        self.run(
            "layer.create",
            json!({"name":"View","kind":"camera","comp":c,"position_3d":[3116.385,249.195,-2156.385],
            "point_of_interest":[960.,516.,0.],"camera":{"camera_type":"two_node","zoom":3000.}}),
        )?;
        Ok((c, model))
    }

    fn scene(&mut self, bg: &Json) -> Result<(Json, Json)> {
        if let Some(file) = std::env::var_os("BETTER_SAMPLE_MODEL") {
            return self.calibration(std::path::Path::new(&file));
        }
        let c = self.comp("三维")?;
        self.set(&c, "cycles:enabled", json!({"type":"bool","value":true}))?;
        self.set(&c, "cycles:samples", float(24.))?;
        self.set(&c, "cycles:world", color([0.048, 0.065, 0.093, 1.]))?;
        self.footage(&c, "背景", bg, [960., 540.])?;
        let floor = self.run(
            "layer.create_mesh",
            json!({"comp":c,"shape":"plane","name":"反射地面"}),
        )?;
        let floor = &floor["path"];
        self.set(floor, "transform:position", vec3([960., 700., 0.]))?;
        self.set(floor, "transform:rotation_x", float(-90.))?;
        self.set(floor, "mesh:width", float(8500.))?;
        self.set(floor, "mesh:length", float(5600.))?;
        self.set(floor, "mesh:roughness", float(31.))?;
        self.set(floor, "mesh:metallic", float(22.))?;
        self.set(floor, "mesh:base_color", color([0.21, 0.235, 0.27, 1.]))?;
        let mut cube = Json::Null;
        for (shape, name, x) in [
            ("sphere", "球", 478.),
            ("torus", "圆环", 1442.),
            ("cube", "方块", 960.),
        ] {
            let layer = self.run(
                "layer.create_mesh",
                json!({"comp":c,"shape":shape,"name":name}),
            )?;
            let mesh = &layer["path"];
            self.set(
                mesh,
                "transform:position",
                vec3([x, if shape == "sphere" { 525. } else { 515. }, 0.]),
            )?;
            match shape {
                "sphere" => {
                    self.set(mesh, "mesh:radius", float(175.))?;
                    self.set(mesh, "mesh:sides", float(96.))?;
                    self.set(mesh, "mesh:base_color", color([0.89, 0.965, 1., 1.]))?;
                    self.set(mesh, "mesh:roughness", float(3.))?;
                    self.set(mesh, "mesh:metallic", float(0.))?;
                    self.set(mesh, "cycles:transmission", float(1.))?;
                }
                "torus" => {
                    self.set(mesh, "mesh:base_color", color([0.93, 0.945, 0.98, 1.]))?;
                    self.set(mesh, "mesh:roughness", float(13.))?;
                    self.set(mesh, "mesh:metallic", float(100.))?;
                    self.set(mesh, "mesh:ring_sides", float(96.))?;
                    self.set(mesh, "mesh:ring_radius", float(138.))?;
                    self.set(mesh, "mesh:pipe_radius", float(40.))?;
                    self.set(mesh, "transform:rotation_x", float(-41.))?;
                    self.set(mesh, "transform:rotation", float(-18.))?;
                }
                _ => {
                    cube = mesh.clone();
                    self.set(mesh, "mesh:base_color", color([0.32, 0.34, 0.38, 1.]))?;
                    self.set(mesh, "mesh:roughness", float(57.))?;
                    self.set(mesh, "mesh:metallic", float(8.))?;
                    self.set(mesh, "mesh:bevel_radius", float(12.))?;
                    self.set(mesh, "mesh:bevel_sides", float(5.))?;
                    for dim in ["mesh:width", "mesh:height", "mesh:depth"] {
                        self.set(mesh, dim, float(250.))?;
                    }
                    self.set(mesh, "transform:rotation_x", float(-21.))?;
                    self.animate(
                        mesh,
                        "transform:rotation_y",
                        0.,
                        4.,
                        float(-35.),
                        float(118.),
                        false,
                    )?;
                }
            }
        }
        for (name, position, tint, power, width, height) in [
            (
                "暖光",
                [225., 145., 425.],
                [1., 0.4, 0.14, 1.],
                1250.,
                1.5,
                6.5,
            ),
            (
                "冷光",
                [1700., 225., 360.],
                [0.22, 0.56, 1., 1.],
                1450.,
                1.8,
                7.,
            ),
            (
                "柔光箱",
                [720., -235., -450.],
                [0.96, 0.98, 1., 1.],
                850.,
                8.,
                3.5,
            ),
        ] {
            let lamp=self.run("layer.create",json!({"kind":"light","name":name,"comp":c,"position_3d":position,"point_of_interest":[960.,510.,0.],
                "light":{"light_type":"spot","color":tint,"intensity":100.,"cone_angle":125.}}))?;
            let p = &lamp["path"];
            self.set(p, "cycles:area", json!({"type":"bool","value":true}))?;
            self.set(p, "cycles:power", float(power))?;
            self.set(p, "cycles:width", float(width))?;
            self.set(p, "cycles:height", float(height))?;
        }
        let camera = self.run(
            "layer.create",
            json!({"kind":"camera","name":"环绕","comp":c,"position_3d":[565.,461.,-1795.],
            "point_of_interest":[960.,510.,0.],"camera":{"camera_type":"two_node","zoom":1760.}}),
        )?;
        self.animate(
            &camera["path"],
            "transform:position",
            0.,
            4.,
            vec3([565., 461., -1795.]),
            vec3([1355., 399., -1795.]),
            false,
        )?;
        self.animate(
            &camera["path"],
            "transform:rotation",
            0.,
            4.,
            float(-2.),
            float(2.),
            false,
        )?;
        self.set(
            &c,
            "preview:subject",
            json!({"type":"prim_ref","value":cube}),
        )?;
        Ok((c, cube))
    }
    fn edit(&mut self, shots: [&Json; 3]) -> Result<(Json, Json)> {
        let seq=self.run("sequence.create",json!({"name":"成片","width":1920,"height":1080,"frame_rate":{"num":25,"den":1},"video_tracks":2,"audio_tracks":0}))?;
        let video = &seq["video_tracks"][0];
        let captions = &seq["video_tracks"][1];
        self.set(captions, "name", text("字幕"))?;
        self.set(
            captions,
            "preview:captions",
            json!({"type":"bool","value":true}),
        )?;
        let mut clips = vec![];
        for (i, shot) in shots.into_iter().enumerate() {
            let at = time(4. * i as f64);
            let clip = self.run(
                "clip.place",
                json!({"source":shot,"at":at,"video":video,"source_in":0,"source_out":time(4.)}),
            )?;
            clips.push(clip["clips"][0].clone());
            let title = ["01    /    RIMFX", "02    /    FORM", "03    /    TOOLS"][i];
            let overlay = self.comp(&format!("字幕 {:02}", i + 1))?;
            let layer = self.word(&overlay, title, [84., 1002.], 29.)?;
            self.fade(&layer, 0.12, 0.42, true)?;
            self.fade(&layer, 3.54, 3.88, false)?;
            self.run("clip.place",json!({"source":overlay,"at":at,"video":captions,"source_in":0,"source_out":time(4.)}))?;
        }
        for pair in clips.windows(2) {
            self.run("transition.add",json!({"ends":[{"clip":pair[0],"edge":"out"},{"clip":pair[1],"edge":"in"}],"match_name":"AE_Impact_Dissolve","duration":time(12./25.)}))?;
        }
        self.run("transition.add",json!({"ends":[{"clip":clips[2],"edge":"out"}],"own":true,"match_name":"AE_Impact_Dissolve","duration":time(12./25.)}))?;
        for (temp, contrast) in [(7., 9.), (-39., 0.)] {
            self.run(
                "effect.apply",
                json!({"layers":clips,"match_name":"ADBE Lumetri",
                "values":{"param:0007":float(temp),"param:0012":float(contrast)}}),
            )?;
        }
        Ok((seq["sequence"].clone(), clips[0].clone()))
    }
}

pub(super) fn build(doc: &mut Document) -> Result<()> {
    let mut b = Builder(doc);
    let (boards, logo) = b.drawing()?;
    let (background, edge) = b.background()?;
    let intro = b.intro(&background, &boards[0])?;
    let (scene, cube) = b.scene(&background)?;
    let icons = b.icons(&background, &boards)?;
    let (seq, clip) = b.edit([&intro, &scene, &icons])?;
    let views =
        json!({"logo":logo,"background":edge,"intro":intro,"cube":cube,"icons":icons,"clip":clip});
    b.set(&seq, "preview:demo", text(&views.to_string()))?;
    doc.walkthrough = super::bookmarks(doc.stage());
    doc.clear_undo();
    doc.mark_saved();
    doc.mark_versions_saved();
    Ok(())
}
