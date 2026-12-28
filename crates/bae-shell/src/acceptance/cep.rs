//! CEP extension panels (`crate::cep`): an extension in the extension folder
//! is a Window ▸ Extensions item, and its panel docks and reports where it
//! is drawn (the shell puts the WebView there).

use std::fs;

use super::*;
use egui_kittest::kittest::Queryable as _;

/// A signed AE extension with a panel, in `<home>/data/CEP/extensions`.
fn write_extension(home: &Path) {
    let dir = home.join("data/CEP/extensions/bae.test.panel");
    fs::create_dir_all(dir.join("CSXS")).unwrap();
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
    bae_cep::signature::sign(&dir).unwrap();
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
    // Without PlayerDebugMode its files are checked against its signature
    // on a thread of their own first.
    let trust = h
        .state()
        .app
        .resource::<Arc<crate::cep::Extensions>>()
        .unwrap()
        .by_key(&key)
        .unwrap()
        .trust
        .clone();
    while trust.get().is_none() {
        std::thread::yield_now();
    }
    assert_eq!(trust.get(), Some(&Ok(())));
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
    let frame = h
        .state()
        .app
        .resource::<Arc<crate::cep::Frame>>()
        .unwrap()
        .clone();
    let drawn = frame.take();
    let placed = drawn
        .placements
        .iter()
        .find(|p| p.key == key)
        .expect("placed");
    assert!(
        placed.rect.width() > 50.0 && placed.rect.height() > 50.0,
        "{placed:?}"
    );

    // The page's flyout menu ends the panel's ☰ menu; a click is reported
    // with the item's id and label.
    let panel = placed.panel.clone();
    let flyout = bae_cep::menu::parse_xml(
        r#"<Menu><MenuItem Id="one" Label="First"/><MenuItem Label="---"/>
           <MenuItem Id="two" Label="Second" Checked="true"/></Menu>"#,
    )
    .unwrap();
    frame.set_flyout(&panel, flyout);
    frame.update_flyout(&panel, "First", false, false);
    let panel_menu = bae_ui::a11y::context(&["测试面板", "Panel Menu"]);
    let button = h.root().get_by_label(&panel_menu).rect().center();
    click_at(&mut h, button);
    assert!(h.query_by_label("First").is_some());
    // The menu lies over a part of the page, which leaves out just that part.
    let drawn = frame.take();
    let under = drawn.placements.iter().rfind(|p| p.key == key).unwrap();
    let menu = h.root().get_by_label("First").rect().center();
    assert!(
        !under.inert && under.over.iter().any(|r| r.contains(menu)),
        "{under:?}"
    );
    let size = [under.rect.width(), under.rect.height()].map(f64::from);
    let holes: Vec<_> = (under.over.iter())
        .map(|r| {
            [
                r.min.x - under.rect.min.x,
                r.min.y - under.rect.min.y,
                r.width(),
                r.height(),
            ]
        })
        .map(|r| r.map(f64::from))
        .collect();
    assert!(!crate::cep::without(size, &holes).is_empty(), "{under:?}");
    let second = h.root().get_by_label("     Second").rect().center();
    click_at(&mut h, second);
    settle(&mut h);
    let drawn = frame.take();
    assert!(drawn.menus.contains(&panel));
    assert_eq!(
        drawn.chosen,
        [(panel.clone(), "two".into(), "Second".into())]
    );

    let key_of_panel = key.clone();
    // Under a modal dialog the page stays in sight, without what the dialog lies over,
    // and takes nothing.
    super::key(&mut h, Modifiers::COMMAND, Key::N);
    assert!(dialog_open(&h));
    let under = frame.take().placements;
    let under = under.iter().rfind(|p| p.key == key_of_panel).unwrap();
    assert!(under.inert, "{under:?}");
    let window = egui::vec2(SIZE[0], SIZE[1]);
    assert!(
        under
            .over
            .iter()
            .all(|r| r.size() != under.rect.size() && r.size() != window),
        "{under:?}"
    );
    super::key(&mut h, Modifiers::NONE, Key::Escape);
    settle(&mut h);
    let after = frame.take().placements;
    let after = after.iter().rfind(|p| p.key == key_of_panel).unwrap();
    assert!(!after.inert && after.over.is_empty(), "{after:?}");

    // setWindowTitle names the tab.
    frame.set_title(&panel, "改过的标题".into());
    settle(&mut h);
    assert!(h.query_all_by_label("改过的标题").next().is_some());
    let extensions = h
        .state()
        .app
        .resource::<Arc<crate::cep::Extensions>>()
        .unwrap();
    let loaded = extensions.by_key(&key).unwrap();
    let page = crate::cep::PageInfo::new(
        extensions.clone(),
        Arc::new(crate::cep::HostCalls::new(|| {})),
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

/// A key a page passes on (outside its text fields) runs BAE's shortcut:
/// Cmd/Ctrl+Z undoes.
#[test]
fn page_keys_run_shortcuts() {
    let mut h = gui();
    h.state_mut().dispatch(Invocation::with_params(
        "prim.create",
        serde_json::json!({ "path": "/KeyTest", "prim_type": "Comp" }),
    ));
    settle(&mut h);
    let made = |h: &Ui| {
        h.state()
            .stage()
            .prim(&"/KeyTest".parse().unwrap())
            .is_some()
    };
    assert!(made(&h));
    let mac = cfg!(target_os = "macos");
    for down in [true, false] {
        let press = bae_cep::bridge::KeyPress {
            code: "KeyZ".into(),
            down,
            repeat: false,
            alt: false,
            ctrl: !mac,
            shift: false,
            meta: mac,
        };
        let events = crate::cep::page_key_events(&press).unwrap();
        send_batch(&mut h, events.to_vec());
    }
    settle(&mut h);
    assert!(!made(&h));
}

/// A `ModalDialog` extension opens as a modal dialog, as in AE: its menu
/// name in the title bar, the page at the manifest's size below it, BAE
/// blocked behind it until it closes.
#[test]
fn modal_dialog_extensions_open_as_modal_dialogs() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data/CEP/extensions/bae.test.modal");
    fs::create_dir_all(dir.join("CSXS")).unwrap();
    fs::write(dir.join("index.html"), "<p>modal</p>").unwrap();
    fs::write(
        dir.join("CSXS/manifest.xml"),
        r#"<ExtensionManifest ExtensionBundleId="bae.test.modal" ExtensionBundleVersion="1.0">
  <ExtensionList><Extension Id="bae.test.modal.dialog"/></ExtensionList>
  <ExecutionEnvironment><HostList><Host Name="AEFT" Version="[18.0,99.9]"/></HostList></ExecutionEnvironment>
  <DispatchInfoList><Extension Id="bae.test.modal.dialog"><DispatchInfo>
    <Resources><MainPath>./index.html</MainPath></Resources>
    <UI><Type>ModalDialog</Type><Menu>模态测试</Menu>
      <Geometry><Size><Height>200</Height><Width>320</Width></Size></Geometry></UI>
  </DispatchInfo></Extension></DispatchInfoList>
</ExtensionManifest>"#,
    )
    .unwrap();
    bae_cep::signature::sign(&dir).unwrap();
    let key = crate::cep::key_of("bae.test.modal.dialog");
    let mut builder = AppBuilder::new();
    builder.insert_resource(bae_platform::AppDirs::under_root(tmp.path()));
    let mut h = gui_with(Gui::with_app(crate::assemble_modules(builder).build()));
    let trust = h
        .state()
        .app
        .resource::<Arc<crate::cep::Extensions>>()
        .unwrap()
        .by_key(&key)
        .unwrap()
        .trust
        .clone();
    while trust.get().is_none() {
        std::thread::yield_now();
    }
    let item = h.state().menu_item(&format!("menu.window.{key}"));
    assert_eq!(item.path, ["Window", "Extensions"]);
    assert!(h.state_mut().menu(&format!("menu.window.{key}")));
    settle(&mut h);
    assert!(h.state().workspace.modal_open(h.state().app.resources()));
    assert!(
        !h.state()
            .workspace
            .open_panels()
            .iter()
            .any(|p| p.as_str() == key),
        "not a panel"
    );
    // The title bar names it (as does its Window ▸ Extensions item).
    assert_eq!(h.query_all_by_label("模态测试").count(), 2);
    let frame = h
        .state()
        .app
        .resource::<Arc<crate::cep::Frame>>()
        .unwrap()
        .clone();
    let drawn = frame.take();
    let placed = drawn
        .placements
        .iter()
        .find(|p| p.key == key)
        .expect("placed");
    assert_eq!(placed.rect.size(), egui::vec2(320.0, 200.0));
    assert!(placed.over.is_empty() && !placed.inert, "{placed:?}");
    assert_eq!(frame.modal_panel(), Some(placed.panel.clone()));

    // The title bar's close button closes it.
    let close = h
        .root()
        .get_by_label(crate::i18n::tr("Close Window"))
        .rect()
        .center();
    click_at(&mut h, close);
    settle(&mut h);
    assert!(!h.state().workspace.modal_open(h.state().app.resources()));
    assert_eq!(frame.modal_panel(), None);
}
