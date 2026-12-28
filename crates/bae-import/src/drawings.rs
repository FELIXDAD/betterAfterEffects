//! What of an Illustrator or PDF file is not drawn as footage, said when it is imported, and
//! which of its layers an item is once the file is read again.

use bae_i18n::tr;
use bae_interop_ai::Lack;
use bae_model::PrimView;
use bae_model::art_layer::ArtLayer;
use bae_motion::ImportFile;

use crate::{Probed, file_name};

/// The file of `item` is read again, as `file` of `probed`: an item that is one of its layers
/// stays that layer, found by its name and its place. One of the layer's own size keeps its
/// size and what it shows of the page (AE 26.2.1). A layer the file no longer has is said.
pub fn stay_layer(item: &PrimView<'_>, file: &mut ImportFile, probed: &mut Probed) {
    let Some(layer) = ArtLayer::from_asset(item) else {
        return;
    };
    let Some(names) = probed.art_layers.get(&file.path) else {
        return;
    };
    let found = layer.among(names.iter().map(String::as_str));
    if found.is_none() {
        let name = file_name(std::path::Path::new(&file.path));
        let gone = tr(GONE).replace("{layer}", &layer.name);
        probed.notices.push(format!("{name} — {gone}"));
    }
    is_layer(item, file, layer, found, names);
}

/// Another file, `file` of `probed`, takes the place of the one of `item`: an item that is one
/// layer is now the layer of that name. `false`: the file has none.
pub fn become_layer(item: &PrimView<'_>, file: &mut ImportFile, probed: &Probed) -> bool {
    let (Some(layer), Some(names)) = (
        ArtLayer::from_asset(item),
        probed.art_layers.get(&file.path),
    ) else {
        return true;
    };
    let at = |i: usize| i.abs_diff(layer.index as usize);
    let same = (0..names.len()).filter(|i| names[*i] == layer.name);
    let Some(found) = same.min_by_key(|i| at(*i)) else {
        return false;
    };
    let name = file_name(std::path::Path::new(&file.path));
    file.name = Some(format!("{}/{name}", layer.name));
    is_layer(item, file, layer, Some(found), names);
    true
}

fn is_layer(
    item: &PrimView<'_>,
    file: &mut ImportFile,
    mut layer: ArtLayer,
    found: Option<usize>,
    names: &[String],
) {
    if let Some(i) = found {
        layer.index = i as u32;
        layer.name.clone_from(&names[i]);
        layer.of = Some(names.len() as u32);
    }
    if layer.area.is_some() {
        for side in ["width", "height"] {
            if let Some(size) = item.value(side) {
                file.attrs.insert(side.to_owned(), size.clone());
            }
        }
    }
    let attributes = layer.attributes().into_iter();
    file.attrs
        .extend(attributes.map(|(key, value)| (key.to_owned(), value)));
}

const GONE: &str = "The layer “{layer}” is no longer in the file. The footage that shows it is empty until the file has it again.";

/// The names said, up to so many.
const NAMES: usize = 6;

/// In a sentence each, after the file's name.
pub(crate) fn notice<'l>(name: &str, lacks: impl IntoIterator<Item = &'l Lack>) -> Option<String> {
    let (mut fonts, mut pictures, mut out) = (Vec::new(), Vec::new(), Vec::new());
    for lack in lacks {
        match lack {
            Lack::Font(font) => fonts.push(font.as_str()),
            Lack::Picture(kind) => pictures.push(kind.as_str()),
            Lack::Pattern => out.push(tr(PATTERN).to_owned()),
            Lack::Content => out.push(tr(CONTENT).to_owned()),
        }
    }
    for (what, mut names) in [(FONTS, fonts), (PICTURES, pictures)] {
        if names.is_empty() {
            continue;
        }
        let more = if names.len() > NAMES { ", …" } else { "" };
        names.truncate(NAMES);
        let names = format!("{}{more}", names.join(", "));
        out.push(tr(what).replace("{names}", &names));
    }
    (!out.is_empty()).then(|| format!("{name} — {}", out.join(" ")))
}

const FONTS: &str = "Letters are missing: these fonts are not in the file: {names}. Embed them, or make the text outlines, and save it again.";
const PICTURES: &str = "Pictures are missing: BAE cannot read how they are kept: {names}.";
const PATTERN: &str = "A pattern is missing: it has too many pieces.";
const CONTENT: &str = "It was saved without PDF content, so only Illustrator’s note about that shows. Save it again with “Create PDF Compatible File” on.";

pub const ZH: &[(&str, &str)] = &[
    (
        GONE,
        "文件里没有“{layer}”这个图层了。用到它的素材先空着，等文件里又有了再显示。",
    ),
    (
        FONTS,
        "少了一些字：这些字体没有嵌在文件里：{names}。请嵌入字体，或者把文字转成轮廓，再存一次。",
    ),
    (PICTURES, "少了一些图片：BAE 读不了它们的存法：{names}。"),
    (PATTERN, "少了一个图案：它的小块太多了。"),
    (
        CONTENT,
        "这个文件存的时候没有带 PDF 内容，所以只能看到 Illustrator 的提示文字。请在 Illustrator 里勾上“创建 PDF 兼容文件”，再存一次。",
    ),
    // Of sequences and 3D models.
    ("Unsupported camera codec", "暂不支持这种相机编码"),
    ("Missing frames", "缺少帧"),
    ("{n} camera(s)", "{n} 台摄像机"),
    ("{n} light(s)", "{n} 盏灯"),
    (
        "{n} curve(s) or NURBS surface(s)",
        "{n} 条曲线或 NURBS 曲面",
    ),
    ("Not imported: {parts}.", "没有导入：{parts}。"),
    (
        "Pictures not found: {names}.",
        "找不到贴图：{names}（在项目面板右键这个素材，选“查找缺失的贴图”）。",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_missing_is_said_once_in_a_line() {
        let fonts = |n: usize| (0..n).map(|i| Lack::Font(format!("F{i}")));
        assert_eq!(notice("a.ai", &[]), None);
        let mut lacks: Vec<_> = fonts(8).collect();
        lacks.push(Lack::Content);
        let said = notice("a.ai", &lacks).unwrap();
        assert!(said.starts_with("a.ai — "), "{said}");
        assert!(said.contains("F0, F1, F2, F3, F4, F5, …"), "{said}");
        assert!(
            ZH.iter()
                .all(|(en, zh)| en.contains("{names}") == zh.contains("{names}"))
        );
    }

    #[test]
    fn a_font_that_is_not_in_the_file_is_said_at_import() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.pdf");
        let text = "BT /F 20 Tf (Text) Tj ET";
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Own-Font>>";
        let data = format!(
            "%PDF-1.4\n1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj\n\
             2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj\n\
             3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 60 40.5]/Contents 4 0 R\
             /Resources<</Font<</F {font}>>>>>> endobj\n\
             4 0 obj <</Length {}>> stream\n{text}\nendstream endobj\n\
             trailer <</Root 1 0 R>>\n%%EOF",
            text.len()
        );
        std::fs::write(&file, data).unwrap();
        let probed = super::super::probe(&[file], &Default::default());
        let height = probed.files[0].attrs.get("height");
        assert_eq!(height, Some(&bae_model::Value::Int(41)));
        assert_eq!(probed.notices.len(), 1);
        assert!(
            probed.notices[0].contains("Own-Font"),
            "{}",
            probed.notices[0]
        );
    }
}

#[cfg(test)]
mod layer_tests {
    use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
    use serde_json::json;

    use super::*;
    use crate::{ImportDefaults, probe};

    /// A page of `size` with a square in each of the layers `names`, from the lowest up.
    fn write(file: &std::path::Path, size: u32, names: &[&str]) {
        let mut all = String::from("%PDF-1.7\n");
        let mut add = |n: usize, o: String| all += &format!("{n} 0 obj {o} endobj\n");
        let ids = 10..10 + names.len();
        let refs = |ids: &mut dyn Iterator<Item = usize>| {
            ids.map(|n| format!("{n} 0 R ")).collect::<String>()
        };
        let (groups, order) = (refs(&mut ids.clone()), refs(&mut ids.clone().rev()));
        let config = format!("<</OCGs[{groups}]/D<</Order[{order}]>>>>");
        add(
            1,
            format!("<</Type/Catalog/Pages 2 0 R/OCProperties{config}>>"),
        );
        add(2, "<</Type/Pages/Kids[3 0 R]/Count 1>>".into());
        let marks: String = ids.clone().map(|n| format!("/M{n} {n} 0 R")).collect();
        let area = format!("/MediaBox[0 0 {size} {size}]/Contents 4 0 R");
        let resources = format!("/Resources<</Properties<<{marks}>>>>");
        add(3, format!("<</Type/Page/Parent 2 0 R{area}{resources}>>"));
        let content: String = ids
            .clone()
            .map(|n| format!("/OC /M{n} BDC {n} {n} 5 5 re f EMC\n"))
            .collect();
        let length = content.len();
        add(
            4,
            format!("<</Length {length}>> stream\n{content}\nendstream"),
        );
        for (n, name) in ids.zip(names) {
            add(n, format!("<</Type/OCG/Name({name})>>"));
        }
        all += "trailer <</Root 1 0 R>>\n%%EOF";
        std::fs::write(file, all).unwrap();
    }

    /// Read again, a layer goes by its name, or its place when it was only renamed; one of its
    /// own size stays as large as it was, another is as large as the page is now. Another file
    /// is taken for the layer of that name alone.
    #[test]
    fn a_layer_stays_that_layer() {
        let dir = tempfile::tempdir().unwrap();
        let (file, other) = (dir.path().join("art.pdf"), dir.path().join("other.pdf"));
        write(&file, 100, &["A", "B", "C"]);
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = AuthorId::new("user:test").unwrap();
        let mut stage = Stage::new();
        let layer = ArtLayer {
            index: 1,
            name: "B".into(),
            of: Some(3),
            ..ArtLayer::default()
        };
        let own = ArtLayer {
            area: Some([10.75, 10.75, 16.25, 16.25]),
            ..layer.clone()
        };
        let mut import = |layer: &ArtLayer, size: i64| {
            let mut probed = probe(std::slice::from_ref(&file), &ImportDefaults::default());
            let mut one = probed.files.remove(0);
            for side in ["width", "height"] {
                one.attrs.insert(side.into(), Value::Int(size));
            }
            for (key, value) in layer.attributes() {
                one.attrs.insert(key.into(), value);
            }
            let params = json!({ "files": [one] });
            let out = reg.execute(&mut stage, &author, "item.import", params);
            let item = out.unwrap().output["items"][0].clone();
            PrimPath::new(item.as_str().unwrap()).unwrap()
        };
        let (page, own) = (import(&layer, 100), import(&own, 6));

        let read = |item: &PrimPath, stage: &Stage| {
            let mut probed = probe(std::slice::from_ref(&file), &ImportDefaults::default());
            let mut now = probed.files.remove(0);
            stay_layer(&stage.prim(item).unwrap(), &mut now, &mut probed);
            let is = ArtLayer::read(|key| now.attrs.get(key)).unwrap();
            let Some(Value::Int(width)) = now.attrs.get("width") else {
                panic!("no width")
            };
            (is.index, is.name, *width, probed.notices.len())
        };
        // Another below it, on a larger page.
        write(&file, 120, &["A", "new", "B", "C"]);
        assert_eq!(read(&page, &stage), (2, "B".into(), 120, 0));
        assert_eq!(read(&own, &stage), (2, "B".into(), 6, 0));
        // Renamed.
        write(&file, 100, &["A", "B2", "C"]);
        assert_eq!(read(&page, &stage), (1, "B2".into(), 100, 0));
        // Gone, which is said.
        write(&file, 100, &["A", "C"]);
        assert_eq!(read(&page, &stage), (1, "B".into(), 100, 1));

        write(&other, 50, &["B", "x"]);
        let become_it = |item: &PrimPath| {
            let mut probed = probe(std::slice::from_ref(&other), &ImportDefaults::default());
            let mut now = probed.files.remove(0);
            let found = become_layer(&stage.prim(item).unwrap(), &mut now, &probed);
            let is = ArtLayer::read(|key| now.attrs.get(key));
            (found, is.map(|l| (l.index, l.of)), now.name)
        };
        let name = Some("B/other.pdf".to_owned());
        assert_eq!(become_it(&page), (true, Some((0, Some(2))), name));
        write(&other, 50, &["y", "x", "z"]);
        assert!(!become_it(&page).0);
    }
}
