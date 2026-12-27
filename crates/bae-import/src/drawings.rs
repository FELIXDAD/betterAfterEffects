//! What of an Illustrator or PDF file is not drawn as footage, said when it is imported.

use bae_i18n::tr;
use bae_interop_ai::Lack;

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
        FONTS,
        "少了一些字：这些字体没有嵌在文件里：{names}。请嵌入字体，或者把文字转成轮廓，再存一次。",
    ),
    (PICTURES, "少了一些图片：BAE 读不了它们的存法：{names}。"),
    (PATTERN, "少了一个图案：它的小块太多了。"),
    (
        CONTENT,
        "这个文件存的时候没有带 PDF 内容，所以只能看到 Illustrator 的提示文字。请在 Illustrator 里勾上“创建 PDF 兼容文件”，再存一次。",
    ),
    // Of movies, sequences and 3D models.
    (
        "BAE cannot yet decode H.264 4:2:2 10-bit on Windows. Convert the footage to ProRes or H.264 4:2:0 first.",
        "Windows 版 BAE 暂时无法解码 H.264 4:2:2 10 位素材。可以先转成 ProRes 或 H.264 4:2:0。",
    ),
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
