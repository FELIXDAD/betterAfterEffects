//! The exported After Effects script (File ▸ Export ▸ AE Script): one
//! self-contained .jsx with `bridges/ae/bae-export.jsx`'s helpers,
//! `bridges/ae/bae-import.jsx` and the interchange document inline. Run in AE
//! (File ▸ Scripts ▸ Run Script File), it rebuilds the project in the open
//! one as a single undo step; footage paths start in the script's folder.

use crate::format::Interchange;

const EXPORT_JS: &str = include_str!("../../../bridges/ae/bae-export.jsx");
const IMPORT_JS: &str = include_str!("../../../bridges/ae/bae-import.jsx");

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

/// The .jsx text for `doc`.
pub fn to_jsx(doc: &Interchange) -> String {
    let json = ascii(&doc.to_json(false));
    let mut out = String::with_capacity(EXPORT_JS.len() + IMPORT_JS.len() + json.len() + 512);
    out.push_str("#target aftereffects\n");
    out.push_str("// Exported by BAE: run in After Effects (File > Scripts > Run Script File).\n");
    out.push_str("// It rebuilds the BAE project in the open AE project (one undo step).\n");
    out.push_str("var BAE_EXPORT_NO_AUTORUN = true;\n");
    out.push_str(EXPORT_JS);
    out.push_str("\nvar BAE_IMPORT_DATA = ");
    out.push_str(&json);
    out.push_str(";\n");
    out.push_str(IMPORT_JS);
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
