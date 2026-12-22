//! The exported After Effects script (File ▸ Export ▸ AE Script): one
//! self-contained .jsx with `bridges/ae/bae-export.jsx`'s helpers,
//! `bridges/ae/bae-import.jsx` and the interchange document inline. Run in AE
//! (File ▸ Scripts ▸ Run Script File), it rebuilds the project in the open
//! one as a single undo step; footage paths start in the script's folder.

use crate::format::Interchange;

/// `bridges/ae/bae-export.jsx` and `bae-import.jsx`, kept deflated in the
/// executable (`build.rs`) and inflated the first time a script is exported.
fn bridges() -> &'static [String; 2] {
    static TEXT: std::sync::OnceLock<[String; 2]> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| {
        [
            include_bytes!(concat!(env!("OUT_DIR"), "/bae-export.jsx.deflate")).as_slice(),
            include_bytes!(concat!(env!("OUT_DIR"), "/bae-import.jsx.deflate")).as_slice(),
        ]
        .map(|deflated| {
            use std::io::Read as _;
            let mut text = String::new();
            flate2::read::DeflateDecoder::new(deflated)
                .read_to_string(&mut text)
                .expect("build.rs deflates UTF-8 scripts");
            text
        })
    })
}

/// `json` with every non-ASCII character as `\uXXXX` (UTF-16): AE reads a
/// .jsx without a BOM in the system code page, so names such as 标题 only
/// survive escaped. JSON is then also a valid ExtendScript object literal
/// (U+2028 and U+2029 included).
fn ascii(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for u in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

/// The effects of `doc` holding prims of their own (paint strokes): AE's
/// scripts cannot make those, so the script leaves them out. Their paths.
pub fn left_out(doc: &Interchange) -> Vec<String> {
    fn walk(trees: &[bae_model::PrimTree], path: &str, out: &mut Vec<String>) {
        for t in trees {
            let path = format!("{path}/{}", t.name);
            if t.spec.prim_type.as_ref() == Some(&bae_model::PrimType::EFFECT) {
                if !t.children.is_empty() {
                    out.push(path);
                }
            } else {
                walk(&t.children, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(&doc.prims, "", &mut out);
    out
}

/// The .jsx text for `doc`.
pub fn to_jsx(doc: &Interchange) -> String {
    let json = ascii(&doc.to_json(false));
    let [export_js, import_js] = bridges();
    let mut out = String::with_capacity(export_js.len() + import_js.len() + json.len() + 512);
    out.push_str("#target aftereffects\n");
    out.push_str("// Exported by BAE: run in After Effects (File > Scripts > Run Script File).\n");
    out.push_str("// It rebuilds the BAE project in the open AE project (one undo step).\n");
    out.push_str("var BAE_EXPORT_NO_AUTORUN = true;\n");
    out.push_str(export_js);
    out.push_str("\nvar BAE_IMPORT_DATA = ");
    out.push_str(&json);
    out.push_str(";\n");
    out.push_str(import_js);
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_carries_the_runtime_and_the_document() {
        let doc = Interchange::new(crate::format::Generator {
            name: "bae".into(),
            version: "0".into(),
        });
        let js = to_jsx(&doc);
        assert!(js.starts_with("#target aftereffects"));
        assert!(js.contains("BAE.enumConstant"), "bae-export.jsx helpers");
        assert!(js.contains("BAE_IMPORT_DATA = {\"format\":\"bae-interchange\""));
        assert!(js.contains("global.BAE_IMPORT = I"), "bae-import.jsx");
        assert!(
            js.is_ascii(),
            "AE reads a .jsx without a BOM in the system code page"
        );
    }

    #[test]
    fn non_ascii_is_escaped() {
        assert_eq!(
            ascii(r#"{"name":"标题 😀"}"#),
            r#"{"name":"\u6807\u9898 \ud83d\ude00"}"#
        );
    }
}
