//! Window ▸ Media Browser ([`bae_ui_panels::media_browser`]): a file is imported as File ▸ Import
//! does.

use bae_ui_panels::media_browser::{self, MediaBrowserPanel};

pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    media_browser::install(app);
    let kind = bae_ui::PanelKind::new("Media Browser", |spawn| {
        let panel = MediaBrowserPanel::from_state(spawn.state);
        Box::new(panel.importing(|cx, file| crate::import::import_paths(cx, &[file], None)))
    });
    crate::register_panel(app, "media_browser", kind);
}

#[cfg(test)]
mod tests {
    #[test]
    fn browser_and_import_read_the_same_media_and_its_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        std::fs::write(&path, crate::tests::PNG_1X1).unwrap();
        std::fs::write(path.with_extension("xmp"), r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:dc="http://purl.org/dc/elements/1.1/"><rdf:Description><dc:title><rdf:Alt><rdf:li>Still</rdf:li></rdf:Alt></dc:title></rdf:Description></rdf:RDF>"#).unwrap();
        let image = bae_ui_panels::thumbnails::read(&path).expect("decoded thumbnail");
        assert_eq!(image.size, [1, 1]);
        let result = crate::import::probe(&[path], &Default::default());
        assert_eq!(
            result.files[0].attrs["dc:title"],
            bae_model::Value::String("Still".into())
        );
    }
}
