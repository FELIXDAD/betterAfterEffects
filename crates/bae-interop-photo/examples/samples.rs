//! Three .psd files as BPS writes them, and a list of what has to be in them, for trying them in
//! the real Photoshop.
//!
//! `cargo run -p bae-interop-photo --example samples -- <folder>`; with `-- <folder> read` it
//! reads what Photoshop saved of them (`<name>-ps.psd`) and says what is another way.

use std::fmt::Write as _;
use std::path::Path;

use bae_blocks::{Blocks, OpenBlocks};
use bae_interop_photo::format::PsdFile;
use bae_interop_photo::{Doc, Layer, command, file, stage};
use bae_model::{AuthorId, BlockName, CommandRegistry, PrimPath, Stage};
use bae_photo::compose::Plan;
use bae_photo::query::{self, ColorMode, LayerKind};
use serde_json::{Value as Json, json};

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    blocks: Blocks,
    photo: PrimPath,
    _dir: tempfile::TempDir,
}

/// Where the colors of the whole picture are looked at.
const LOOK: [[i32; 2]; 6] = [
    [40, 40],
    [320, 220],
    [640, 450],
    [900, 300],
    [420, 640],
    [1240, 860],
];

impl Desk {
    fn new(new: Json) -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let blocks = Blocks::new(dir.path(), None);
        let open = OpenBlocks::default();
        open.set(Some(blocks.clone()));
        let mut commands = CommandRegistry::new();
        bae_photo::register_commands(&mut commands, &open).expect("their names differ");
        let mut desk = Desk {
            stage: Stage::new(),
            commands,
            blocks,
            photo: PrimPath::root(),
            _dir: dir,
        };
        desk.photo = desk.run("photo.create", new);
        desk
    }

    fn run(&mut self, id: &str, params: Json) -> PrimPath {
        let me = AuthorId::new("user:samples").expect("a name");
        let done = self.commands.execute(&mut self.stage, &me, id, params);
        let done = done.unwrap_or_else(|e| panic!("{id}: {e}")).output;
        PrimPath::new(done["path"].as_str().unwrap_or("/")).expect("a path")
    }

    /// A layer with a soft spot of `color`, `size` across.
    fn spot(&mut self, new: Json, color: Json, at: [f64; 2], size: f64) -> PrimPath {
        let layer = self.run("photo.create_layer", new);
        let spot = json!({"to": layer, "color": color, "points": [at],
            "brush": {"size": size, "hardness": 40}});
        self.run("photo.stroke", spot);
        layer
    }

    fn block(&mut self, new: Json, color: Json, ends: [f64; 4]) -> PrimPath {
        let layer = self.run("photo.create_layer", new);
        let fill = json!({"to": layer, "color": color, "selection": [{"rectangle": ends}]});
        self.run("photo.fill", fill);
        layer
    }

    fn seen(&self, at: [i32; 2]) -> [u8; 4] {
        let plan = Plan::of(&self.stage, &self.photo).expect("the document");
        let mut read = |name: BlockName| self.blocks.read(name).ok();
        let picture = plan.tile_from(at, &mut read).rgba;
        [picture[0], picture[1], picture[2], picture[3]]
    }

    fn doc(&self) -> Doc {
        stage::see(&self.stage, &self.photo, &self.blocks).expect("all of it is here")
    }
}

/// Layers, groups, modes, names.
fn layers() -> Desk {
    let mut desk = Desk::new(json!({"name": "bps-1-layers", "size": [1280, 900],
        "resolution": 144}));
    let photo = desk.photo.clone();
    let layer = |name: &str| json!({"within": photo, "name": name});
    desk.block(
        layer("sky 天空"),
        json!([0.2, 0.35, 0.6]),
        [0.0, 0.0, 1280.0, 520.0],
    );
    let sun = desk.spot(
        layer("太阳 screen"),
        json!([1.0, 0.8, 0.4]),
        [900.0, 300.0],
        380.0,
    );
    let looks = json!({"layers": [sun], "blend_mode": "screen", "opacity": 80, "label": 3});
    desk.run("photo.update_layers", looks);
    let base = desk.block(
        layer("base"),
        json!([0.7, 0.3, 0.2]),
        [160.0, 160.0, 560.0, 560.0],
    );
    let mut clipped = layer("clipped 剪贴 hue");
    clipped["clipped"] = true.into();
    let clipped = desk.spot(clipped, json!([0.1, 0.8, 0.3]), [320.0, 220.0], 300.0);
    let looks = json!({"layers": [clipped], "blend_mode": "hue", "lock_transparency": true});
    desk.run("photo.update_layers", looks);
    // One that lets what is in it through, and one by itself in it.
    let mut group = layer("group 组");
    group["kind"] = "group".into();
    let group = desk.run("photo.create_layer", group);
    let within = |name: &str| json!({"within": group, "name": name});
    let one = desk.block(
        within("multiply"),
        json!([0.9, 0.7, 0.9]),
        [400.0, 400.0, 1000.0, 700.0],
    );
    desk.run(
        "photo.update_layers",
        json!({"layers": [one], "blend_mode": "multiply"}),
    );
    let mut inner = within("inner group");
    inner["kind"] = "group".into();
    let inner = desk.run("photo.create_layer", inner);
    let looks = json!({"layers": [inner], "blend_mode": "soft_light", "opacity": 60});
    desk.run("photo.update_layers", looks);
    for (name, mode, x) in [
        ("linear dodge, fill 50 %", "linear_dodge", 520.0),
        ("difference", "difference", 700.0),
    ] {
        let new = json!({"within": inner, "name": name});
        let made = desk.block(new, json!([0.4, 0.5, 0.2]), [x, 360.0, x + 260.0, 620.0]);
        let looks = json!({"layers": [made], "blend_mode": mode, "fill_opacity": 50});
        desk.run("photo.update_layers", looks);
    }
    let hidden = desk.block(
        layer("hidden 隐藏"),
        json!([0.0, 0.0, 0.0]),
        [0.0, 0.0, 300.0, 300.0],
    );
    let looks = json!({"layers": [hidden], "visible": false, "locked": true});
    desk.run("photo.update_layers", looks);
    let link = json!({"layers": [sun, base], "link": "a"});
    desk.run("photo.update_layers", link);
    desk
}

/// CMYK, and all that a mask can be.
fn masks() -> Desk {
    let new = json!({"name": "bps-2-cmyk-masks", "size": [1280, 900], "color_mode": "cmyk",
        "resolution": 300});
    let mut desk = Desk::new(new);
    let photo = desk.photo.clone();
    // (1 is no ink.)
    for (n, (name, ink, mask)) in [
        ("cyan, painted mask", [0.0, 1.0, 1.0, 1.0], json!({})),
        (
            "magenta, density 60 %",
            [1.0, 0.0, 1.0, 1.0],
            json!({"density": 60}),
        ),
        (
            "yellow, feather 12.5",
            [1.0, 1.0, 0.0, 1.0],
            json!({"feather": 12.5}),
        ),
        (
            "black, mask off",
            [1.0, 1.0, 1.0, 0.0],
            json!({"enabled": false}),
        ),
        (
            "green, mask not linked",
            [0.2, 1.0, 0.1, 1.0],
            json!({"linked": false}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let left = 60.0 + n as f64 * 235.0;
        let new = json!({"within": photo, "name": name});
        let layer = desk.block(new, json!(ink), [left, 100.0, left + 200.0, 800.0]);
        let mut mask = mask;
        mask["layer"] = json!(layer);
        let mask = desk.run("photo.create_mask", mask);
        let hole = json!({"to": mask, "color": [0], "points": [[left + 100.0, 450.0]],
            "brush": {"size": 160, "hardness": 100}});
        desk.run("photo.stroke", hole);
    }
    let new = json!({"within": photo, "name": "only where the mask is"});
    let layer = desk.block(new, json!([0.0, 0.0, 1.0, 1.0]), [0.0, 0.0, 1280.0, 900.0]);
    let mask = desk.run("photo.create_mask", json!({"layer": layer, "hide": true}));
    let dot = json!({"to": mask, "color": [1], "points": [[1180, 60], [1240, 60]],
        "brush": {"size": 60, "hardness": 100}});
    desk.run("photo.stroke", dot);
    desk
}

/// 16 bits: soft edges that are no steps.
fn deep() -> Desk {
    let new = json!({"name": "bps-3-16-bit", "size": [1280, 900], "depth": 16,
        "background": {"color": [0.05, 0.06, 0.1]}});
    let mut desk = Desk::new(new);
    let photo = desk.photo.clone();
    for (name, mode, color, at, size) in [
        (
            "glow 柔光",
            "screen",
            [0.5, 0.25, 0.1],
            [420.0, 640.0],
            900.0,
        ),
        ("overlay", "overlay", [0.2, 0.6, 0.9], [900.0, 300.0], 700.0),
        ("color", "color", [0.8, 0.2, 0.7], [640.0, 450.0], 400.0),
    ] {
        let new = json!({"within": photo, "name": name});
        let layer = desk.run("photo.create_layer", new);
        let spot = json!({"to": layer, "color": color, "points": [at],
            "brush": {"size": size, "hardness": 0}});
        desk.run("photo.stroke", spot);
        let looks = json!({"layers": [layer], "blend_mode": mode, "opacity": 90});
        desk.run("photo.update_layers", looks);
        if mode == "overlay" {
            let mask = desk.run("photo.create_mask", json!({"layer": layer}));
            let fade = json!({"to": mask, "color": [0], "points": [[1100, 300]],
                "brush": {"size": 500, "hardness": 0}});
            desk.run("photo.stroke", fade);
        }
    }
    desk
}

const MODES: [(&str, &str); 9] = [
    ("pass_through", "穿透"),
    ("normal", "正常"),
    ("screen", "滤色"),
    ("hue", "色相"),
    ("multiply", "正片叠底"),
    ("soft_light", "柔光"),
    ("linear_dodge", "线性减淡（添加）"),
    ("difference", "差值"),
    ("overlay", "叠加"),
];

fn mode(token: &str) -> &str {
    let found = MODES.iter().find(|(t, _)| *t == token);
    match (token, found) {
        ("color", _) => "颜色",
        (_, Some((_, name))) => name,
        _ => token,
    }
}

fn percent(v: u8) -> u32 {
    (f64::from(v) * 100.0 / 255.0).round() as u32
}

/// A line for each layer, from the top down, the ones in groups moved in.
fn rows(layers: &[Layer], depth: usize, n: &mut usize, out: &mut String) {
    for layer in layers {
        *n += 1;
        let looks = &layer.looks;
        let mut more = Vec::new();
        if !looks.visible {
            more.push("隐藏".to_owned());
        }
        if looks.background {
            more.push("背景".to_owned());
        }
        if looks.clipped {
            more.push("剪贴到下面一层".to_owned());
        }
        if looks.label > 0 {
            more.push(format!("颜色标签 {}", looks.label));
        }
        if looks.locks != 0 {
            let all = if looks.locks >> 31 == 1 {
                "全部锁定"
            } else {
                "锁定透明像素"
            };
            more.push(all.to_owned());
        }
        if looks.link > 0 {
            more.push("有链接".to_owned());
        }
        let mask = layer.mask.as_ref().map_or("—".to_owned(), |mask| {
            let mut says = vec![format!("浓度 {}%", percent(mask.density))];
            if mask.feather > 0.0 {
                says.push(format!("羽化 {} 像素", mask.feather));
            }
            says.push(if mask.enabled { "启用" } else { "停用" }.to_owned());
            says.push(
                if mask.linked {
                    "链接"
                } else {
                    "没有链接"
                }
                .to_owned(),
            );
            says.push(
                if mask.outside {
                    "外面是白"
                } else {
                    "外面是黑"
                }
                .to_owned(),
            );
            says.join("，")
        });
        let kind = if layer.kind == LayerKind::Group {
            "组"
        } else {
            "图层"
        };
        let indent = "└ ".repeat(depth);
        let _ = writeln!(
            out,
            "| {n} | {indent}{} | {kind} | {} | {}% | {}% | {mask} | {} |",
            layer.name,
            mode(&looks.blend),
            percent(looks.opacity),
            percent(looks.fill),
            if more.is_empty() {
                "—".to_owned()
            } else {
                more.join("，")
            },
        );
        rows(&layer.layers, depth + 1, n, out);
    }
}

fn describe(desk: &Desk, out: &mut String) {
    let doc = desk.doc();
    let info = query::photo_info(&desk.stage, &desk.photo).expect("the document");
    let mode = match doc.mode {
        ColorMode::Cmyk => "CMYK",
        _ => "RGB",
    };
    let (mut lines, mut count) = (String::new(), 0);
    rows(&doc.layers, 0, &mut count, &mut lines);
    let _ = writeln!(
        out,
        "\n## {}.psd\n\n{} × {} 像素，{} 像素/英寸，{mode}，{} 位。图层面板里一共 {count} 行（组也算一行，组全部展开）。\n",
        info.name, doc.size[0], doc.size[1], doc.resolution, doc.depth,
    );
    out.push_str("| 行 | 名字 | 种类 | 混合模式 | 不透明度 | 填充 | 图层蒙版 | 别的 |\n|---|---|---|---|---|---|---|---|\n");
    out.push_str(&lines);
    out.push_str("\n整张画面的颜色，用吸管加信息面板读，取样大小选“取样点”：\n\n| 位置（像素） | R, G, B |\n|---|---|\n");
    for at in LOOK {
        let [r, g, b, _] = desk.seen(at);
        let _ = writeln!(out, "| {}, {} | {r}, {g}, {b} |", at[0], at[1]);
    }
    if doc.mode == ColorMode::Cmyk {
        out.push_str("\nCMYK 换成屏幕颜色时 BPS 现在用的是简单的算法，和 Photoshop 的不一样，所以这张表的颜色对不上是正常的，照实记下来就行；形状、位置、哪里有颜色要一样。\n");
    }
}

const HEAD: &str = "# BPS 写的三个 .psd，在 Photoshop 27.3 里核对

三个文件都是程序现做的，没有别人的素材。请每个都做这几步，照实记，不用判断对错：

1. 用“文件 → 打开”打开。**有没有弹出任何提示**（文件损坏、要更新文字、颜色配置不一致之类），原文记下来。
2. 打开“图像 → 图像大小”，记下宽、高、分辨率；记下颜色模式和位深。然后对图层面板：行数、次序、名字、混合模式、不透明度、填充、蒙版，和下面的表比，不一样的写出来。蒙版的浓度和羽化在“属性”面板里看。
3. 读表里几个位置的颜色，写下 Photoshop 的数。信息面板的读数用 8 位的 RGB（0 到 255）。
4. 什么都不改，“文件 → 存储副本”，格式选 Photoshop，“最大兼容”打开，名字在原名后面加 `-ps`，例如 `bps-1-layers-ps.psd`。
5. 三个 `-ps.psd` 和记录一起交回来。

BPS 会把 `-ps.psd` 读回去，和自己写的那份逐项比。
";

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = args.next().expect("a folder");
    let folder = Path::new(&folder);
    let reads = args.next().is_some();
    std::fs::create_dir_all(folder).expect("the folder");
    let mut list = HEAD.to_owned();
    for desk in [layers(), masks(), deep()] {
        let name = query::photo_info(&desk.stage, &desk.photo)
            .expect("the document")
            .name;
        if reads {
            compare(&desk, &folder.join(format!("{name}-ps.psd")), &name);
            continue;
        }
        let to = folder.join(format!("{name}.psd"));
        let lost = command::save_file(&desk.stage, &desk.photo, &desk.blocks, &to);
        assert_eq!(lost.expect("it is saved"), []);
        // What is written is what is there.
        let psd = PsdFile::from_bytes(&std::fs::read(&to).expect("the file")).expect("a .psd");
        let (again, notes) = file::read(&psd, &desk.blocks).expect("it can be read");
        assert_eq!(notes, []);
        assert_eq!(told(&again), told(&desk.doc()), "{name}");
        describe(&desk, &mut list);
        println!("{}", to.display());
    }
    if !reads {
        std::fs::write(folder.join("核对单.md"), list).expect("the list");
    }
}

/// All of a document but its pixels, a line for each layer.
fn told(doc: &Doc) -> Vec<String> {
    fn go(layers: &[Layer], depth: usize, out: &mut Vec<String>) {
        for layer in layers {
            let mut looks = layer.looks.clone();
            // (Its number is anybody's.)
            looks.link = u16::from(looks.link > 0);
            let mask = layer
                .mask
                .as_ref()
                .map(|m| (m.outside, m.enabled, m.linked, m.density, m.feather));
            out.push(format!(
                "{depth} {:?} {} {looks:?} {mask:?}",
                layer.kind, layer.name
            ));
            go(&layer.layers, depth + 1, out);
        }
    }
    let head = format!(
        "{:?} {:?} {} {}",
        doc.size, doc.mode, doc.depth, doc.resolution
    );
    let mut out = vec![head];
    go(&doc.layers, 0, &mut out);
    out
}

/// What Photoshop saved against what was given to it.
fn compare(desk: &Desk, saved: &Path, name: &str) {
    println!("== {name}");
    let bytes = match std::fs::read(saved) {
        Ok(bytes) => bytes,
        Err(e) => return println!("{}: {e}", saved.display()),
    };
    let psd = match PsdFile::from_bytes(&bytes) {
        Ok(psd) => psd,
        Err(e) => return println!("it cannot be read: {e}"),
    };
    let (doc, notes) = match file::read(&psd, &desk.blocks) {
        Ok(read) => read,
        Err(e) => return println!("it cannot be read: {e}"),
    };
    notes.iter().for_each(|note| println!("note: {note:?}"));
    let (ours, theirs) = (told(&desk.doc()), told(&doc));
    if ours.len() != theirs.len() {
        println!("lines: ours {}, theirs {}", ours.len(), theirs.len());
    }
    for (ours, theirs) in ours.iter().zip(&theirs).filter(|(a, b)| a != b) {
        println!("- {ours}\n+ {theirs}");
    }
    // The picture that Photoshop put together, where ours was looked at.
    match psd.composite_rgba8() {
        Ok(all) => {
            for at in LOOK {
                let from = (at[1] as usize * all.width as usize + at[0] as usize) * 4;
                println!(
                    "{at:?}: ours {:?}, theirs {:?}",
                    desk.seen(at),
                    &all.data[from..from + 4]
                );
            }
        }
        Err(e) => println!("no picture of all: {e}"),
    }
}
