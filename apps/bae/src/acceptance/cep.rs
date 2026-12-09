//! CEP extension panels (`crate::cep`): an extension in the extension folder
//! is a Window ▸ Extensions item, and its panel docks and reports where it
//! is drawn (the shell puts the WebView there).

use std::fs;

use super::*;

/// A signed AE extension with a panel, in `<home>/data/CEP/extensions`.
fn write_extension(home: &Path) {
    let dir = home.join("data/CEP/extensions/bae.test.panel");
    fs::create_dir_all(dir.join("CSXS")).unwrap();
    fs::create_dir_all(dir.join("META-INF")).unwrap();
    fs::write(dir.join("META-INF/signatures.xml"), "<Signatures/>").unwrap();
    fs::write(dir.join("index.html"), "<p>panel</p>").unwrap();
    fs::write(
        dir.join("CSXS/manifest.xml"),
        r#"<ExtensionManifest ExtensionBundleId="bae.test" ExtensionBundleVersion="1.0">
  <ExtensionList><Extension Id="bae.test.panel"/></ExtensionList>
  <ExecutionEnvironment><HostList><Host Name="AEFT" Version="[18.0,99.9]"/></HostList></ExecutionEnvironment>
  <DispatchInfoList><Extension Id="bae.test.panel"><DispatchInfo>
    <Resources><MainPath>./index.html</MainPath></Resources>
    <UI><Type>Panel</Type><Menu>测试面板</Menu></UI>
  </DispatchInfo></Extension></DispatchInfoList>
</ExtensionManifest>"#,
    )
    .unwrap();
}

#[test]
fn extensions_are_window_extensions_panels() {
    let tmp = tempfile::tempdir().unwrap();
    write_extension(tmp.path());
    let key = format!(
        "cep.{}",
        "bae.test.panel"
            .bytes()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let mut builder = AppBuilder::new();
    builder.insert_resource(bae_platform::AppDirs::under_root(tmp.path()));
    let mut h = gui_with(Gui::with_app(crate::assemble_modules(builder).build()));
    let item = h.state().menu_item(&format!("menu.window.{key}"));
    assert_eq!(item.path, ["Window", "Extensions"]);
    assert_eq!(item.title, "测试面板");
    assert!(item.enabled);
    assert!(h.state_mut().menu(&format!("menu.window.{key}")));
    settle(&mut h);
    assert!(
        h.state()
            .workspace
            .open_panels()
            .iter()
            .any(|p| p.as_str() == key),
        "{:?}",
        h.state().workspace.open_panels()
    );
    let placements = h
        .state()
        .app
        .resource::<Arc<crate::cep::Placements>>()
        .unwrap()
        .take();
    let placed = placements.iter().find(|p| p.key == key).expect("placed");
    assert!(
        placed.rect.width() > 50.0 && placed.rect.height() > 50.0,
        "{placed:?}"
    );
    let extensions = h
        .state()
        .app
        .resource::<Arc<crate::cep::Extensions>>()
        .unwrap();
    let loaded = extensions.by_key(&key).unwrap();
    let page = crate::cep::PageInfo::new(
        extensions.clone(),
        Arc::new(crate::cep::HostCalls::new(h.state().prefs.clone(), || {})),
    )
    .constants(loaded);
    assert_eq!(page.extension_id, "bae.test.panel");
    assert!(page.host_environment.contains("\"appName\":\"AEFT\""));
    assert!(
        page.system_paths["extension"]
            .as_str()
            .unwrap()
            .ends_with("bae.test.panel")
    );
}
