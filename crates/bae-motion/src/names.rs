//! Default names of new items: project folders, comps, layers, shape groups
//! and their properties. AE gives them in the UI language at the moment they
//! are created; they are project data, so switching the language later renames
//! nothing. The app sets the language at startup ([`set_chinese`]); anything
//! else (tests, tools without a locale) gets English.
//!
//! Only the display name (`name`) is in the UI language. A prim's path
//! segment made from a default name is always the English one
//! ([`english_default`], used by [`crate::query::sanitize_name`]), as AE's
//! match names do not change with the language: the same commands give the
//! same paths in the Chinese app and in `bae mcp`.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};

use bae_model::{Change, PrimPath, Stage, Transaction};

use crate::query;

static CHINESE: AtomicBool = AtomicBool::new(false);

/// Name new items in Simplified Chinese from now on (`false`: English).
pub fn set_chinese(on: bool) {
    CHINESE.store(on, Ordering::Relaxed);
}

/// New items are named in Simplified Chinese.
pub fn chinese() -> bool {
    CHINESE.load(Ordering::Relaxed)
}

/// English default names and their Simplified Chinese, as AE zh_CN names them
/// (`docs/reference/ae/layers/*.json`, `docs/glossary.md`).
const ZH: &[(&str, &str)] = &[
    // Project folders.
    ("comps", "合成"),
    ("assets", "素材"),
    ("solids", "纯色"),
    ("Untitled", "未命名"),
    ("Comp", "合成"),
    // Layers.
    ("Shape Layer", "形状图层"),
    ("Text", "文本"),
    ("Solid", "纯色"),
    ("Null", "空"),
    ("Camera", "摄像机"),
    // Layer > New > 3D Shape (AE 26 zh_CN EGG/LStr/2523–2528).
    ("Cube Mesh Layer", "立方体网格图层"),
    ("Sphere Mesh Layer", "球体网格图层"),
    ("Plane Mesh Layer", "平面网格图层"),
    ("Torus Mesh Layer", "环面网格图层"),
    ("Cone Mesh Layer", "锥形网格图层"),
    ("Cylinder Mesh Layer", "圆柱网格图层"),
    ("Mesh Layer", "网格图层"),
    // Layer > Camera > Create Orbit Null (AE: Layer/Camera/OrbitNode).
    ("Orbit Null", "空轨道"),
    ("Tracking Point", "跟踪点"),
    // Layer > Camera > Create Stereo 3D Rig (AE: Layer/Camera/Stereo3D).
    ("Stereo 3D Controls", "立体 3D 控件"),
    ("Left Cam", "左摄像机"),
    ("Right Cam", "右摄像机"),
    ("Left Preview Cam", "左预览摄像机"),
    ("Right Preview Cam", "右预览摄像机"),
    ("Light", "灯光"),
    // The 3D Camera Tracker's layers (AE zh_CN).
    ("3D Tracker Camera", "3D 跟踪器摄像机"),
    ("Track Solid", "跟踪实底"),
    ("Track Null", "跟踪为空"),
    ("Shadow Catcher", "阴影捕手"),
    ("Adjustment Layer", "调整图层"),
    ("Pre-comp", "预合成"),
    ("Footage", "素材"),
    ("Layers", "图层"),
    // The folder a replaced Essential Property's comps go into (AE:
    // Comp/DropTLProperties/MR_Comps).
    ("Media Replacement Comps", "媒体替换合成"),
    ("Audio", "音频"),
    // Shape contents.
    ("Rectangle", "矩形"),
    ("Rectangle Path", "矩形路径"),
    ("Ellipse", "椭圆"),
    ("Ellipse Path", "椭圆路径"),
    ("Polystar", "多边星形"),
    ("Polystar Path", "多边星形路径"),
    ("Fill", "填充"),
    ("Stroke", "描边"),
    // AE's shape Add menu (ShapeLayer/AddMenu): the numbered item names.
    ("Group", "组"),
    ("Gradient Fill", "渐变填充"),
    ("Gradient Stroke", "渐变描边"),
    ("Merge Paths", "合并路径"),
    ("Offset Paths", "位移路径"),
    ("Pucker & Bloat", "收缩和膨胀"),
    ("Repeater", "中继器"),
    ("Round Corners", "圆角"),
    ("Trim Paths", "修剪路径"),
    ("Twist", "扭转"),
    ("Wiggle Paths", "摆动路径"),
    ("Wiggle Transform", "摆动变换"),
    ("Zig Zag", "Z 字形"),
    // Pen-drawn shapes and masks.
    ("Shape", "形状"),
    ("Path", "路径"),
    ("Mask", "蒙版"),
    ("<empty text layer>", "<空文本图层>"),
];

/// The default name `en` in the language new items are named in.
pub fn localized(en: &'static str) -> &'static str {
    if !chinese() {
        return en;
    }
    ZH.iter().find(|(e, _)| *e == en).map_or(en, |(_, zh)| zh)
}

/// The English default name for `name` when it is one in Simplified Chinese,
/// with or without its number ("矩形 1" → "Rectangle 1", "形状图层" →
/// "Shape Layer"); `None` for any other name. Path segments come from it, so
/// they do not depend on the language the items were named in.
pub fn english_default(name: &str) -> Option<String> {
    let name = name.trim();
    let (base, number) = match name.rsplit_once(' ') {
        Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
            (base, Some(n))
        }
        _ => (name, None),
    };
    // The folders' segments are English already (`folder_name`); their
    // Chinese names are also those of Comp, Footage and Solid.
    let (en, _) = ZH[3..].iter().find(|(_, zh)| *zh == base)?;
    Some(match number {
        Some(n) => format!("{en} {n}"),
        None => (*en).to_owned(),
    })
}

/// Name of the layer Create Shapes / Masks from Text makes from the layer
/// `name` (AE 26: "<name> Outlines"; zh_CN "“<name>”轮廓", `$$$/AE/BEE/LStr/0712`).
pub fn outlines_name(name: &str) -> String {
    if chinese() {
        format!("“{name}”轮廓")
    } else {
        format!("{name} Outlines")
    }
}

/// Display name of a default project folder (`/comps`, `/assets`,
/// `/assets/solids`) when it is created, if it needs one: the path keeps the
/// English segment so paths stay the same in every language.
pub(crate) fn folder_name(segment: &str) -> Option<&'static str> {
    let (en, _) = ZH[..3].iter().find(|(e, _)| *e == segment)?;
    chinese().then(|| localized(en))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_name_has_chinese_and_english_is_the_default() {
        assert!(ZH.iter().all(|(en, zh)| !en.is_empty() && !zh.is_ascii()));
        let mut keys: Vec<_> = ZH.iter().map(|(en, _)| *en).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), ZH.len(), "duplicate keys");
        assert_eq!(
            &ZH[..3].iter().map(|(e, _)| *e).collect::<Vec<_>>(),
            &["comps", "assets", "solids"]
        );
        // Each Chinese default name (past the folders) is one English name.
        let mut zh: Vec<_> = ZH[3..].iter().map(|(_, zh)| *zh).collect();
        zh.sort_unstable();
        zh.dedup();
        assert_eq!(zh.len(), ZH.len() - 3, "duplicate Chinese names");
    }

    #[test]
    fn chinese_default_names_map_to_english_ones() {
        assert_eq!(english_default("矩形 1").as_deref(), Some("Rectangle 1"));
        assert_eq!(
            english_default("矩形路径 12").as_deref(),
            Some("Rectangle Path 12")
        );
        assert_eq!(english_default("形状图层").as_deref(), Some("Shape Layer"));
        assert_eq!(
            english_default("修剪路径 1").as_deref(),
            Some("Trim Paths 1")
        );
        assert_eq!(english_default("合成 3").as_deref(), Some("Comp 3"));
        assert_eq!(english_default("纯色 1").as_deref(), Some("Solid 1"));
        // Not a default name: the name stays.
        assert_eq!(english_default("标题 1"), None);
        assert_eq!(english_default("矩形 A"), None);
        assert_eq!(english_default("Rectangle 1"), None);
    }
}

/// [`query::next_numbered_name`] in a transaction. The siblings' numbers stay
/// in the transaction ([`Transaction::memo`]) and are brought up to date from
/// its changes, so a script naming n new layers does O(n) work, not O(n²).
pub(crate) fn next_numbered(tx: &mut Transaction<'_>, parent: &PrimPath, base: &str) -> String {
    let key = (parent.clone(), base.to_owned());
    let mut numbers = match tx.memo::<NumberedNames>().0.remove(&key) {
        Some(mut numbers) => {
            numbers.update(tx.stage(), &tx.changes()[numbers.seen..], parent, base);
            numbers
        }
        None => Numbers::scan(tx.stage(), parent, base),
    };
    numbers.seen = tx.changes().len();
    let next = numbers.count.last_key_value().map_or(0, |(n, _)| *n) + 1;
    tx.memo::<NumberedNames>().0.insert(key, numbers);
    format!("{base} {next}")
}

/// [`Numbers`] per parent and base name.
#[derive(Default)]
struct NumberedNames(HashMap<(PrimPath, String), Numbers>);

/// The children of a prim named `"<base> n"`, as of `seen` changes of the
/// transaction.
struct Numbers {
    seen: usize,
    of: HashMap<PrimPath, u32>,
    /// How many children have each number.
    count: BTreeMap<u32, usize>,
}

impl Numbers {
    fn scan(stage: &Stage, parent: &PrimPath, base: &str) -> Self {
        let mut numbers = Numbers {
            seen: 0,
            of: HashMap::new(),
            count: BTreeMap::new(),
        };
        for child in stage.children(parent) {
            numbers.refresh(stage, child, base);
        }
        numbers
    }

    fn update(&mut self, stage: &Stage, changes: &[Change], parent: &PrimPath, base: &str) {
        for change in changes {
            let (a, b) = match change {
                Change::PrimMoved { from, to } => (from, Some(to)),
                Change::AttrChanged { attr, .. } if attr != "name" => continue,
                c => (c.path(), None),
            };
            // The parent itself or one of its ancestors: its children may
            // all have changed.
            if a.is_prefix_of(parent) || b.is_some_and(|b| b.is_prefix_of(parent)) {
                *self = Self::scan(stage, parent, base);
                return;
            }
            for path in std::iter::once(a).chain(b) {
                if is_child(path, parent) {
                    self.refresh(stage, path.clone(), base);
                }
            }
        }
    }

    fn refresh(&mut self, stage: &Stage, child: PrimPath, base: &str) {
        let number = stage
            .has_prim(&child)
            .then(|| query::name_number(&query::display_name_of(stage, &child), base))
            .flatten();
        let old = match number {
            Some(n) => self.of.insert(child, n),
            None => self.of.remove(&child),
        };
        if let Some(n) = old {
            let left = self.count.get_mut(&n).expect("counted");
            *left -= 1;
            if *left == 0 {
                self.count.remove(&n);
            }
        }
        if let Some(n) = number {
            *self.count.entry(n).or_default() += 1;
        }
    }
}

fn is_child(path: &PrimPath, parent: &PrimPath) -> bool {
    match path.as_str().rfind('/') {
        Some(0) => parent.is_root(),
        Some(i) => path.as_str()[..i] == *parent.as_str(),
        None => false,
    }
}
