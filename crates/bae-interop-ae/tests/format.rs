//! The exporter's golden files read as interchange documents, and every `ae:`
//! name in them decodes.

use bae_interop_ae::{Interchange, names};

fn golden(name: &str) -> Interchange {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../bridges/ae/examples")
        .join(name);
    Interchange::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn ae_names(tree: &bae_model::PrimTree, out: &mut Vec<String>) {
    out.extend(
        tree.spec
            .attrs
            .keys()
            .filter(|a| a.starts_with("ae:"))
            .map(|a| a.to_string()),
    );
    for c in &tree.children {
        ae_names(c, out);
    }
}

#[test]
fn golden_files_read_and_names_decode() {
    for file in [
        "mock-project.bae-interchange.json",
        "ae26-fixture.bae-interchange.json",
    ] {
        let doc = golden(file);
        assert!(doc.root("comps").is_some(), "{file}");
        let mut all = Vec::new();
        for p in &doc.prims {
            ae_names(p, &mut all);
        }
        assert!(all.len() > 50, "{file}: {}", all.len());
        for a in &all {
            let path = names::decode(a).unwrap_or_else(|| panic!("{file}: {a}"));
            assert_eq!(&names::encode(&path), a);
        }
        // Writing it again keeps it readable.
        Interchange::from_slice(doc.to_json(false).as_bytes()).unwrap();
    }
}

#[test]
fn wrong_files_are_rejected_clearly() {
    let e = Interchange::from_slice(b"{\"format\": \"other\"}").unwrap_err();
    assert!(e.to_string().contains("format"), "{e}");
    let e = Interchange::from_slice(br#"{"format": "bae-interchange", "format_version": "0.1.0"}"#)
        .unwrap_err();
    assert!(e.to_string().contains("0.1.0"), "{e}");
    assert!(Interchange::from_slice(b"not json").is_err());
}
