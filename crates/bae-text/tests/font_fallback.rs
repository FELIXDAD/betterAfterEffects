use bae_model::TextDocument;
use bae_text::{FontMatch, FontSystem, layout_text, render::preview_image};

#[test]
fn missing_runs_find_real_glyphs_even_without_any_generic_family() {
    let mut fonts = FontSystem::without_system_fonts();
    fonts.register_font_data(include_bytes!("fonts/mixed.ttc").to_vec());
    let mut doc = TextDocument::new("A中，", "BAEFixtureExact-Bold", 48.);
    doc.edit_styles(1..2, |s| {
        s.font = "AnotherAbsent-Italic".into();
        s.fill_color = [1., 0., 0., 1.];
    });
    let saved = serde_json::to_vec(&doc).unwrap();
    let layout = layout_text(&mut fonts, &doc);
    assert_eq!(layout.font, FontMatch::Missing);
    let glyphs: Vec<_> = layout.runs.iter().flat_map(|r| &r.glyphs).collect();
    assert_eq!(glyphs.len(), 3);
    assert!(glyphs.iter().all(|g| g.id != 0));
    assert!(layout.runs.iter().any(|r| r.font.index == 1));
    for scale in [1., 1.5, 2.] {
        let (_, image) = preview_image(&layout, scale).unwrap();
        assert!(
            image
                .data_as_u8_slice()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0)
        );
    }
    // Opening a package supplies the exact face to an already warmed provider.
    use bae_render::{CustomContent, SourceProvider};
    use std::sync::Arc;
    let provider = bae_text::render::TextProvider::with_fonts(fonts);
    let content = CustomContent {
        provider: bae_text::TEXT_PROVIDER.into(),
        prim: bae_model::PrimPath::new("/comps/main/layers/title").unwrap(),
        size: None,
        hash: 42,
        data: Arc::new(doc.clone()),
    };
    let before = provider.source(&content).unwrap();
    let key = content.cache_hash();
    let exact = include_bytes!("fonts/exact.ttf");
    let accepted = bae_text::PreparedProjectFonts::new([exact.to_vec()]);
    let duplicate = bae_text::PreparedProjectFonts::new([exact.to_vec()]);
    assert_eq!(key, content.cache_hash());
    accepted.install();
    let installed_key = content.cache_hash();
    duplicate.install();
    assert_eq!(installed_key, content.cache_hash());
    let after = provider.source(&content).unwrap();
    assert_ne!(key, content.cache_hash());
    assert!(!Arc::ptr_eq(&before, &after));
    assert_ne!(
        before.content_hash(bae_model::Time::ZERO),
        after.content_hash(bae_model::Time::ZERO)
    );
    let FontMatch::Found(face) = provider.layout(&doc).font else {
        panic!("expected package font")
    };
    assert_eq!(face.postscript_name, "BAEFixtureExact-Bold");
    assert_eq!(face.weight, 700.);
    assert_eq!(serde_json::to_vec(&doc).unwrap(), saved);
}
