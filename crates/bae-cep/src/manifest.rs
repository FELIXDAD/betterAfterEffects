//! `CSXS/manifest.xml`: the extensions of a bundle, the hosts it runs in,
//! and how each extension opens (its page, its host script, its panel).
//!
//! Menu names may be `%KEY%` strings from the bundle's
//! `locale/<locale>/messages.properties` (else `locale/messages.properties`),
//! as CEP resolves them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::version::VersionRange;

/// Where an extension's manifest is, inside its bundle folder.
pub const MANIFEST: &str = "CSXS/manifest.xml";

/// A bundle folder and what its manifest declares.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    pub id: String,
    pub version: String,
    pub folder: PathBuf,
    /// `<Host Name="AEFT" Version="…"/>` and the others.
    pub hosts: Vec<(String, VersionRange)>,
    pub extensions: Vec<Extension>,
    /// `locale/…/messages.properties` for the resolved locale
    /// (`CSInterface.initResourceBundle`).
    pub messages: HashMap<String, String>,
}

/// How an extension shows (`<UI><Type>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiKind {
    Panel,
    Modeless,
    ModalDialog,
    /// No window: an extension that only runs code.
    Invisible,
    Custom,
}

/// The four icons of an extension's panel tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Icons {
    pub normal: Option<PathBuf>,
    pub rollover: Option<PathBuf>,
    pub dark_normal: Option<PathBuf>,
    pub dark_rollover: Option<PathBuf>,
}

/// One extension of a bundle.
#[derive(Clone, Debug, PartialEq)]
pub struct Extension {
    pub id: String,
    pub version: Option<String>,
    pub kind: UiKind,
    /// Window ▸ Extensions title (locale strings resolved).
    pub menu: Option<String>,
    /// The page (`<MainPath>`), absolute.
    pub main_path: Option<PathBuf>,
    /// Query and fragment for navigation only, never part of a disk path.
    pub main_suffix: String,
    /// The host script evaluated in ExtendScript (`<ScriptPath>`), absolute.
    pub script_path: Option<PathBuf>,
    /// Width × height in pixels.
    pub size: Option<[u32; 2]>,
    pub min_size: Option<[u32; 2]>,
    pub max_size: Option<[u32; 2]>,
    pub icons: Icons,
    pub auto_visible: bool,
    /// `<Lifecycle><StartOn><Event>`: events that start an invisible
    /// extension.
    pub start_on: Vec<String>,
    /// `<CEFCommandLine>` parameters (`--enable-nodejs`, `--mixed-context` …).
    pub cef_args: Vec<String>,
}

impl Extension {
    /// Whether the page asked for Node (`--enable-nodejs`).
    pub fn node(&self) -> bool {
        self.cef_args.iter().any(|a| a == "--enable-nodejs")
    }

    /// Whether the page may read local files by `file:` URL (CEP's pages are
    /// `file:` pages; `--allow-file-access-from-files` lets them read others).
    pub fn file_access(&self) -> bool {
        self.cef_args
            .iter()
            .any(|a| a == "--allow-file-access-from-files" || a == "--allow-file-access")
    }
}

/// A manifest that cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError(pub String);

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ManifestError {}

/// Reads `<folder>/CSXS/manifest.xml` with the menu names in `locale`
/// (`zh_CN`, `en_US`).
pub fn read(folder: &Path, locale: &str) -> Result<Bundle, ManifestError> {
    let path = folder.join(MANIFEST);
    let xml = std::fs::read_to_string(&path)
        .map_err(|e| ManifestError(format!("{}: {e}", path.display())))?;
    parse(folder, &xml, &messages(folder, locale), crate::HOST)
}

/// `locale/<locale>/messages.properties` over `locale/messages.properties`.
fn messages(folder: &Path, locale: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for file in [
        folder.join("locale/messages.properties"),
        folder
            .join("locale")
            .join(locale)
            .join("messages.properties"),
    ] {
        if let Ok(text) = std::fs::read_to_string(file) {
            map.extend(parse_properties(&text));
        }
    }
    map
}

/// `key=value` lines; `#` and `!` start comments.
fn parse_properties(text: &str) -> impl Iterator<Item = (String, String)> + '_ {
    text.lines().filter_map(|line| {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            return None;
        }
        let (key, value) = line.split_once('=')?;
        Some((key.trim().to_owned(), value.trim().to_owned()))
    })
}

/// Parses manifest `xml` of the bundle in `folder`; `messages` resolves
/// `%KEY%` names, `host` picks host-specific dispatch info.
pub fn parse(
    folder: &Path,
    xml: &str,
    messages: &HashMap<String, String>,
    host: &str,
) -> Result<Bundle, ManifestError> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| ManifestError(e.to_string()))?;
    let root = doc.root_element();
    if root.tag_name().name() != "ExtensionManifest" {
        return Err(ManifestError(format!(
            "<{}> is not an ExtensionManifest",
            root.tag_name().name()
        )));
    }
    let attr = |n: roxmltree::Node<'_, '_>, name: &str| n.attribute(name).unwrap_or("").to_owned();
    let localized = |text: &str| -> String {
        let text = text.trim();
        match text
            .strip_prefix('%')
            .map(|key| key.strip_suffix('%').unwrap_or(key))
        {
            Some(key) => messages.get(key).cloned().unwrap_or_else(|| key.to_owned()),
            None => text.to_owned(),
        }
    };
    let resolve = |text: &str| -> Option<PathBuf> {
        let text = text.trim();
        (!text.is_empty()).then(|| folder.join(text.trim_start_matches("./")))
    };
    let hosts = root
        .descendants()
        .filter(|n| n.has_tag_name("Host"))
        .map(|n| (attr(n, "Name"), VersionRange::parse(&attr(n, "Version"))))
        .collect();
    let listed: Vec<(String, Option<String>)> = child(root, "ExtensionList")
        .into_iter()
        .flat_map(|list| list.children().filter(|c| c.has_tag_name("Extension")))
        .map(|e| (attr(e, "Id"), e.attribute("Version").map(str::to_owned)))
        .collect();
    let dispatch: Vec<roxmltree::Node<'_, '_>> = child(root, "DispatchInfoList")
        .into_iter()
        .flat_map(|list| list.children().filter(|c| c.has_tag_name("Extension")))
        .collect();
    let mut extensions = Vec::new();
    for (id, version) in listed {
        // A host can override just the window type or geometry. Resolve
        // each field against its own host and the shared dispatch info.
        let infos = || {
            dispatch
                .iter()
                .filter(|e| e.attribute("Id") == Some(id.as_str()))
                .flat_map(|e| e.children().filter(|c| c.has_tag_name("DispatchInfo")))
        };
        let shared = infos().find(|d| d.attribute("Host").is_none());
        let specific = infos().find(|d| d.attribute("Host") == Some(host));
        if specific.is_none() && shared.is_none() {
            continue;
        }
        let field = |path: &[&str]| {
            specific
                .into_iter()
                .chain(shared)
                .find_map(|info| path.iter().try_fold(info, |node, name| child(node, name)))
        };
        let text = |path: &[&str]| -> Option<String> {
            Some(field(path)?.text().unwrap_or("").to_owned())
        };
        let main = text(&["Resources", "MainPath"]);
        let main = main.as_deref().unwrap_or("").trim();
        let (page, suffix) = main.split_at(main.find(['?', '#']).unwrap_or(main.len()));
        let size = |which: &str| -> Option<[u32; 2]> {
            let w = text(&["UI", "Geometry", which, "Width"])?
                .trim()
                .parse()
                .ok()?;
            let h = text(&["UI", "Geometry", which, "Height"])?
                .trim()
                .parse()
                .ok()?;
            Some([w, h])
        };
        let icon = |kind: &str| -> Option<PathBuf> {
            let icons = field(&["UI", "Icons"])?;
            let icon = icons
                .children()
                .find(|c| c.has_tag_name("Icon") && c.attribute("Type") == Some(kind))?;
            resolve(icon.text().unwrap_or(""))
        };
        let kind = match text(&["UI", "Type"]).as_deref().map(str::trim) {
            Some("Panel") => UiKind::Panel,
            Some("Modeless") => UiKind::Modeless,
            Some("ModalDialog") => UiKind::ModalDialog,
            Some("Custom") => UiKind::Custom,
            _ => UiKind::Invisible,
        };
        extensions.push(Extension {
            id,
            version,
            kind,
            menu: text(&["UI", "Menu"])
                .map(|m| localized(&m))
                .filter(|m| !m.is_empty()),
            main_path: resolve(page),
            main_suffix: suffix.to_owned(),
            script_path: text(&["Resources", "ScriptPath"]).and_then(|p| resolve(&p)),
            size: size("Size"),
            min_size: size("MinSize"),
            max_size: size("MaxSize"),
            icons: Icons {
                normal: icon("Normal"),
                rollover: icon("RollOver"),
                dark_normal: icon("DarkNormal"),
                dark_rollover: icon("DarkRollOver"),
            },
            auto_visible: field(&["Lifecycle", "AutoVisible"])
                .and_then(|n| n.text())
                .is_some_and(|t| t.trim() == "true"),
            start_on: field(&["Lifecycle", "StartOn"])
                .into_iter()
                .flat_map(|s| s.children().filter(|c| c.has_tag_name("Event")))
                .filter_map(|e| e.text().map(|t| t.trim().to_owned()))
                .collect(),
            cef_args: field(&["Resources", "CEFCommandLine"])
                .into_iter()
                .flat_map(|c| c.children().filter(|p| p.has_tag_name("Parameter")))
                .filter_map(|p| p.text().map(|t| t.trim().to_owned()))
                .collect(),
        });
    }
    Ok(Bundle {
        id: attr(root, "ExtensionBundleId"),
        version: attr(root, "ExtensionBundleVersion"),
        folder: folder.to_owned(),
        hosts,
        extensions,
        messages: messages.clone(),
    })
}

/// The first child element `name` of `node`.
fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ExtensionManifest Version="7.0" ExtensionBundleId="com.example.tools" ExtensionBundleVersion="1.2.0">
  <ExtensionList>
    <Extension Id="com.example.tools.panel" Version="1.2.0"/>
    <Extension Id="com.example.tools.helper" Version="1.2.0"/>
  </ExtensionList>
  <ExecutionEnvironment>
    <HostList>
      <Host Name="AEFT" Version="[16.0,99.9]"/>
      <Host Name="PPRO" Version="14.0"/>
    </HostList>
    <RequiredRuntimeList><RequiredRuntime Name="CSXS" Version="9.0"/></RequiredRuntimeList>
  </ExecutionEnvironment>
  <DispatchInfoList>
    <Extension Id="com.example.tools.panel">
      <DispatchInfo Host="PPRO">
        <Resources><MainPath>./premiere.html</MainPath></Resources>
        <UI><Type>Panel</Type><Menu>Wrong</Menu></UI>
      </DispatchInfo>
      <DispatchInfo>
        <Resources>
          <MainPath>./client/index.html</MainPath>
          <ScriptPath>./host/index.jsx</ScriptPath>
          <CEFCommandLine>
            <Parameter>--enable-nodejs</Parameter>
            <Parameter>--mixed-context</Parameter>
          </CEFCommandLine>
        </Resources>
        <Lifecycle><AutoVisible>true</AutoVisible></Lifecycle>
        <UI>
          <Type>Panel</Type>
          <Menu>%PANEL_NAME%</Menu>
          <Geometry>
            <Size><Height>500</Height><Width>320</Width></Size>
            <MinSize><Height>200</Height><Width>160</Width></MinSize>
          </Geometry>
          <Icons>
            <Icon Type="Normal">./icons/tab.png</Icon>
            <Icon Type="DarkNormal">./icons/tab_dark.png</Icon>
          </Icons>
        </UI>
      </DispatchInfo>
    </Extension>
    <Extension Id="com.example.tools.helper">
      <DispatchInfo>
        <Resources><MainPath>./helper.html</MainPath></Resources>
        <Lifecycle>
          <AutoVisible>false</AutoVisible>
          <StartOn><Event>applicationActivate</Event></StartOn>
        </Lifecycle>
        <UI><Type>Custom</Type></UI>
      </DispatchInfo>
    </Extension>
  </DispatchInfoList>
</ExtensionManifest>"#;

    #[test]
    fn host_geometry_keeps_the_shared_page_and_navigation_suffix() {
        let xml = r#"<ExtensionManifest>
          <ExtensionList><Extension Id="sample"/></ExtensionList>
          <DispatchInfoList><Extension Id="sample">
            <DispatchInfo>
              <Resources><MainPath>./web/start.html?v=3#list</MainPath>
                <CEFCommandLine><Parameter>--enable-nodejs</Parameter></CEFCommandLine></Resources>
              <UI><Type>Panel</Type><Menu>%TITLE</Menu></UI>
            </DispatchInfo>
            <DispatchInfo Host="ILST"><Resources><MainPath>other.html</MainPath></Resources></DispatchInfo>
            <DispatchInfo Host="AEFT">
              <UI><Type>Modeless</Type><Geometry><Size><Width>512</Width><Height>256</Height></Size></Geometry></UI>
            </DispatchInfo>
          </Extension></DispatchInfoList>
        </ExtensionManifest>"#;
        let folder = Path::new("sample");
        let messages = HashMap::from([("TITLE".to_owned(), "Start".to_owned())]);
        let bundle = parse(folder, xml, &messages, "AEFT").unwrap();
        let ext = &bundle.extensions[0];
        assert_eq!(ext.main_path, Some(folder.join("web/start.html")));
        assert_eq!(ext.main_suffix, "?v=3#list");
        assert_eq!(ext.kind, UiKind::Modeless);
        assert_eq!(ext.size, Some([512, 256]));
        assert_eq!(ext.menu.as_deref(), Some("Start"));
        assert!(ext.node());
        let other = parse(folder, xml, &messages, "ILST").unwrap();
        assert_eq!(
            other.extensions[0].main_path,
            Some(folder.join("other.html"))
        );
        assert!(other.extensions[0].main_suffix.is_empty());
    }

    #[test]
    fn a_bundle_with_a_panel_and_a_helper() {
        let folder = Path::new("/ext/tools");
        let messages = HashMap::from([("PANEL_NAME".to_owned(), "工具".to_owned())]);
        let bundle = parse(folder, SAMPLE, &messages, "AEFT").unwrap();
        assert_eq!(bundle.id, "com.example.tools");
        assert_eq!(bundle.version, "1.2.0");
        assert!(
            bundle
                .hosts
                .iter()
                .any(|(n, r)| n == "AEFT" && r.contains("26.2"))
        );
        let [panel, helper] = bundle.extensions.as_slice() else {
            panic!("{:?}", bundle.extensions)
        };
        assert_eq!(panel.kind, UiKind::Panel);
        assert_eq!(panel.menu.as_deref(), Some("工具"));
        assert_eq!(panel.main_path, Some(folder.join("client/index.html")));
        assert_eq!(panel.script_path, Some(folder.join("host/index.jsx")));
        assert_eq!(panel.size, Some([320, 500]));
        assert_eq!(panel.min_size, Some([160, 200]));
        assert_eq!(panel.max_size, None);
        assert_eq!(panel.icons.normal, Some(folder.join("icons/tab.png")));
        assert_eq!(
            panel.icons.dark_normal,
            Some(folder.join("icons/tab_dark.png"))
        );
        assert!(panel.auto_visible && panel.node());
        assert_eq!(helper.kind, UiKind::Custom);
        assert_eq!(helper.menu, None);
        assert_eq!(helper.start_on, ["applicationActivate"]);
    }

    #[test]
    fn broken_manifests_say_why() {
        let none = HashMap::new();
        assert!(parse(Path::new("/x"), "<Manifest/>", &none, "AEFT").is_err());
        assert!(parse(Path::new("/x"), "<ExtensionManifest", &none, "AEFT").is_err());
        let props: Vec<_> = parse_properties("# c\nA=1\n\u{feff}B = 二 \n!x\nbad").collect();
        assert_eq!(props, [("A".into(), "1".into()), ("B".into(), "二".into())]);
    }
}
