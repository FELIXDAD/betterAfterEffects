//! The page side of a panel: the script that gives it `window.__adobe_cep__`
//! ([`bootstrap`], run before the page's own scripts), what the page asks
//! BAE ([`Message`], posted to [`PageConstants::host_origin`]), and the calls back into
//! the page ([`reply`], [`dispatch`], [`set_environment`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The page scripts (bridge.js, cep.js, node.js), kept deflated in the
/// executable (`build.rs`) and inflated when the first panel opens.
fn scripts() -> &'static [String; 3] {
    static TEXT: std::sync::OnceLock<[String; 3]> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| {
        [
            include_bytes!(concat!(env!("OUT_DIR"), "/bridge.js.deflate")).as_slice(),
            include_bytes!(concat!(env!("OUT_DIR"), "/cep.js.deflate")).as_slice(),
            include_bytes!(concat!(env!("OUT_DIR"), "/node.js.deflate")).as_slice(),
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

/// What the page knows from the start (synchronous CSInterface calls).
#[derive(Clone, Debug)]
pub struct PageConstants {
    pub extension_id: String,
    /// [`crate::host::environment`].
    pub host_environment: String,
    /// [`crate::host::system_paths`].
    pub system_paths: Value,
    /// [`crate::host::extension_info`] of every loaded extension.
    pub extensions: Vec<Value>,
    /// The bundle's `messages.properties` (`initResourceBundle`).
    pub resource_bundle: Value,
    /// The panel's title.
    pub title: String,
    /// Background listeners start hidden.
    pub visible: bool,
    /// Where the page's synchronous calls go (`bae-cep://localhost`); the page itself is a
    /// `file:` page, as in CEP.
    pub host_origin: String,
    /// The manifest asks for Node (`--enable-nodejs`): `require`, `module`,
    /// `process`, `Buffer` and the built-in modules' stand-ins (`node.js`).
    pub node: bool,
    /// `--allow-file-access-from-files`: `file:` URLs in XHR and `fetch` are
    /// read through BAE (`<host_origin>/__file/<path>`).
    pub file_access: bool,
    /// `darwin` or `win32` (Node's `process.platform`).
    pub platform: String,
    pub home: String,
    pub temp: String,
    /// The bundle folder, the page file and its folder (`__filename`,
    /// `__dirname`), native paths.
    pub extension_folder: String,
    pub page_file: String,
    pub page_folder: String,
    /// Node's `process.arch` (`arm64`, `x64`), `process.pid`,
    /// `process.execPath` and `process.cwd()`: BAE's.
    pub arch: String,
    pub pid: u32,
    pub exec_path: String,
    pub cwd: String,
}

/// The script to run in the page before its own scripts.
pub fn bootstrap(page: &PageConstants) -> String {
    let constants = json!({
        "extensionId": page.extension_id,
        "hostEnvironment": page.host_environment,
        "systemPaths": page.system_paths,
        "extensions": page.extensions,
        "resourceBundle": page.resource_bundle,
        "apiVersion": crate::host::api_version(),
        "title": page.title,
        "visible": page.visible,
        "hostOrigin": page.host_origin,
        "node": page.node,
        "fileAccess": page.file_access,
        "platform": page.platform,
        "home": page.home,
        "temp": page.temp,
        "extensionFolder": page.extension_folder,
        "pageFile": page.page_file,
        "pageFolder": page.page_folder,
        "arch": page.arch,
        "pid": page.pid,
        "execPath": page.exec_path,
        "cwd": page.cwd,
    })
    .to_string();
    let [bridge, cep, node] = scripts();
    let node = if page.node { node.as_str() } else { "" };
    format!("{bridge}\n{cep}\n{node}").replace("BAE_CONSTANTS", &constants)
}

/// A CSXS event (`CSEvent`), between panels and from the host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    #[serde(rename = "type")]
    pub kind: String,
    pub scope: String,
    pub app_id: String,
    pub extension_id: String,
    pub data: String,
}

/// The theme changed (`CSInterface.THEME_COLOR_CHANGED_EVENT`).
pub const THEME_COLOR_CHANGED: &str = "com.adobe.csxs.events.ThemeColorChanged";

/// The page of [`PageConstants::host_origin`] that posts [`Message::Stored`].
pub const STORED_PAGE: &str = r#"<!doctype html><script>
var items = {};
try { for (var i = 0; i < localStorage.length; i++) items[localStorage.key(i)] = localStorage.getItem(localStorage.key(i)); } catch (error) {}
window.ipc.postMessage(JSON.stringify({op: "stored", items: items}));
</script>"#;

/// What a page asks BAE.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Message {
    /// `evalScript(script, callback)`: run `script` in ExtendScript, answer
    /// [`reply`] `id` (0: no callback).
    Eval { id: u64, script: String },
    /// `dispatchEvent(event)`: to every panel listening for its type.
    Event { event: Event },
    /// `requestOpenExtension(id, params)`.
    Open { extension: String, params: String },
    /// What pages kept in the storage of [`PageConstants::host_origin`], where they were up
    /// to 0.2.4 ([`STORED_PAGE`]).
    Stored { items: BTreeMap<String, String> },
    /// `closeExtension()`.
    Close,
    /// `setWindowTitle(title)`.
    Title { title: String },
    /// `setPanelFlyoutMenu(xml)`.
    Flyout { xml: String },
    /// `updatePanelMenuItem(label, enabled, checked)`.
    FlyoutItem {
        label: String,
        enabled: bool,
        checked: bool,
    },
    /// `setContextMenu(xml)` / `setContextMenuByJSON(json)`.
    ContextMenu { menu: String, json: bool },
    /// `updateContextMenuItem(id, enabled, checked)`.
    ContextItem {
        id: String,
        enabled: bool,
        checked: bool,
    },
    /// A right-click with a context menu set: show it at the mouse.
    ShowContextMenu,
    /// `resizeContent(width, height)`: the panel's content size in pixels.
    Resize { width: f64, height: f64 },
    /// An uncaught error or unhandled rejection in the page.
    PageError { message: String },
    /// The page's focus went into (`on`) or out of a text field or dropdown.
    TextFocus { on: bool },
    /// A key pressed or released in the page outside a text field, not one
    /// the page registered interest in: for BAE's shortcuts.
    Key(KeyPress),
}

/// A key a page passes on ([`Message::Key`]).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeyPress {
    /// DOM `KeyboardEvent.code` (`KeyV`, `Space`, `Numpad1` …).
    pub code: String,
    pub down: bool,
    pub repeat: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub meta: bool,
}

impl Message {
    /// Parses what the page posted.
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

/// The result of an `evalScript` as the callback gets it: ExtendScript's
/// string conversion of the script's value, or `EvalScript error.` when it
/// failed.
pub fn eval_result(value: Result<&Value, ()>) -> String {
    match value {
        Err(()) => "EvalScript error.".to_owned(),
        Ok(Value::String(text)) => text.clone(),
        Ok(Value::Null) => "undefined".to_owned(),
        Ok(Value::Bool(b)) => b.to_string(),
        Ok(Value::Number(n)) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e21 => format!("{}", f as i64),
            _ => n.to_string(),
        },
        Ok(Value::Array(items)) => items
            .iter()
            .map(|v| eval_result(Ok(v)))
            .collect::<Vec<_>>()
            .join(","),
        Ok(Value::Object(_)) => "[object Object]".to_owned(),
    }
}

/// Script answering `evalScript` callback `id` with `result`.
pub fn reply(id: u64, result: &str) -> String {
    format!("window.__bae_cep.reply({id}, {});", json!(result))
}

/// Script delivering `event` to the page's listeners.
pub fn dispatch(event: &Event) -> String {
    format!("window.__bae_cep.dispatch({});", json!(event))
}

/// The flyout menu was opened, closed or clicked
/// (`com.adobe.csxs.events.flyoutMenu…`).
pub const FLYOUT_OPENED: &str = "com.adobe.csxs.events.flyoutMenuOpened";
pub const FLYOUT_CLOSED: &str = "com.adobe.csxs.events.flyoutMenuClosed";
pub const FLYOUT_CLICKED: &str = "com.adobe.csxs.events.flyoutMenuClicked";

/// Script delivering a host event of `kind` from `app_id` with `data` (any
/// JSON value) to the page's listeners.
fn host_event(kind: &str, app_id: &str, data: Value) -> String {
    format!(
        "window.__bae_cep.hostEvent({}, {}, {});",
        json!(kind),
        json!(app_id),
        data
    )
}

/// Script telling the page its flyout menu opened (`true`) or closed.
pub fn flyout_shown(open: bool) -> String {
    let kind = if open { FLYOUT_OPENED } else { FLYOUT_CLOSED };
    host_event(kind, crate::HOST, Value::Null)
}

/// Script telling the page its flyout item `id` (labelled `name`) was
/// chosen; the event's data is `{menuId, menuName}`.
pub fn flyout_clicked(id: &str, name: &str) -> String {
    host_event(
        FLYOUT_CLICKED,
        crate::HOST,
        json!({ "menuId": id, "menuName": name }),
    )
}

/// The panel was shown or hidden (its tab chosen or another one, its frame
/// or panel closed).
pub const WINDOW_VISIBILITY_CHANGED: &str = "com.adobe.csxs.events.WindowVisibilityChanged";

/// Script telling the page its panel is now shown or hidden. As AE 26.2
/// sends it: `appId` "CSXS", `data` a boolean.
pub fn visibility_changed(visible: bool) -> String {
    host_event(WINDOW_VISIBILITY_CHANGED, "CSXS", json!(visible))
}

/// Script calling the context menu's callback with the chosen item's id.
pub fn context_clicked(id: &str) -> String {
    format!("window.__bae_cep.contextMenu({});", json!(id))
}

/// Script giving the page a new host environment (the theme changed), then
/// the theme event.
pub fn set_environment(environment: &str, extension_id: &str) -> String {
    let event = Event {
        kind: THEME_COLOR_CHANGED.to_owned(),
        scope: "APPLICATION".to_owned(),
        app_id: crate::HOST.to_owned(),
        extension_id: extension_id.to_owned(),
        data: String::new(),
    };
    format!(
        "window.__bae_cep.environment({});{}",
        json!(environment),
        dispatch(&event)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_from_the_page() {
        assert_eq!(
            Message::parse(r#"{"op":"eval","id":3,"script":"1+1"}"#).unwrap(),
            Message::Eval {
                id: 3,
                script: "1+1".into()
            }
        );
        let event = Message::parse(
            r#"{"op":"event","event":{"type":"my.ping","scope":"APPLICATION","appId":"","extensionId":"a","data":"{\"n\":1}"}}"#,
        )
        .unwrap();
        let Message::Event { event } = event else {
            panic!()
        };
        assert_eq!(
            (event.kind.as_str(), event.data.as_str()),
            ("my.ping", r#"{"n":1}"#)
        );
        assert_eq!(Message::parse(r#"{"op":"close"}"#).unwrap(), Message::Close);
        assert_eq!(
            Message::parse(r#"{"op":"pageError","message":"x is not defined (app.js:3)"}"#)
                .unwrap(),
            Message::PageError {
                message: "x is not defined (app.js:3)".into()
            }
        );
        let Message::Key(key) = Message::parse(
            r#"{"op":"key","code":"Space","down":true,"repeat":false,"alt":false,"ctrl":false,"shift":true,"meta":false}"#,
        )
        .unwrap() else {
            panic!()
        };
        assert!(key.code == "Space" && key.down && key.shift);
        assert_eq!(
            Message::parse(r#"{"op":"flyoutItem","label":"A","enabled":false,"checked":true}"#)
                .unwrap(),
            Message::FlyoutItem {
                label: "A".into(),
                enabled: false,
                checked: true
            }
        );
        assert_eq!(
            Message::parse(r#"{"op":"showContextMenu"}"#).unwrap(),
            Message::ShowContextMenu
        );
        assert!(Message::parse(r#"{"op":"nope"}"#).is_err());
    }

    #[test]
    fn eval_results_convert_like_extendscript() {
        assert_eq!(eval_result(Ok(&json!("hi"))), "hi");
        assert_eq!(eval_result(Ok(&json!(3.0))), "3");
        assert_eq!(eval_result(Ok(&json!(0.5))), "0.5");
        assert_eq!(eval_result(Ok(&json!(true))), "true");
        assert_eq!(eval_result(Ok(&json!(null))), "undefined");
        assert_eq!(eval_result(Ok(&json!([1, "a"]))), "1,a");
        assert_eq!(eval_result(Ok(&json!({"a": 1}))), "[object Object]");
        assert_eq!(eval_result(Err(())), "EvalScript error.");
    }

    #[test]
    fn bootstrap_and_calls_are_javascript_strings() {
        let page = PageConstants {
            extension_id: "com.a.panel".into(),
            host_environment: r#"{"appName":"AEFT"}"#.into(),
            system_paths: json!({"extension": "file:///x"}),
            extensions: vec![json!({"id": "com.a.panel"})],
            resource_bundle: json!({}),
            title: "面板 \"A\"".into(),
            host_origin: "bae-cep://localhost".into(),
            visible: true,
            node: true,
            file_access: true,
            platform: "darwin".into(),
            home: "/Users/me".into(),
            temp: "/tmp".into(),
            extension_folder: "/ext".into(),
            page_file: "/ext/index.html".into(),
            page_folder: "/ext".into(),
            arch: "arm64".into(),
            pid: 7,
            exec_path: "/Applications/BAE.app/Contents/MacOS/bae".into(),
            cwd: "/".into(),
        };
        let script = bootstrap(&page);
        assert!(!script.contains("BAE_CONSTANTS"));
        assert!(script.contains("window.cep") && script.contains("window.require"));
        // Only pages with Node get node.js.
        let plain = bootstrap(&PageConstants {
            node: false,
            ..page.clone()
        });
        assert!(plain.contains("window.cep") && !plain.contains("cep_node"));
        assert!(script.contains(r#""extensionId":"com.a.panel""#));
        assert_eq!(
            reply(7, "a\"b\n"),
            r#"window.__bae_cep.reply(7, "a\"b\n");"#
        );
        assert!(set_environment("{}", "com.a.panel").contains(THEME_COLOR_CHANGED));
        assert_eq!(
            flyout_clicked("one", "First"),
            r#"window.__bae_cep.hostEvent("com.adobe.csxs.events.flyoutMenuClicked", "AEFT", {"menuId":"one","menuName":"First"});"#
        );
        assert_eq!(
            visibility_changed(false),
            r#"window.__bae_cep.hostEvent("com.adobe.csxs.events.WindowVisibilityChanged", "CSXS", false);"#
        );
        assert_eq!(
            context_clicked("a\""),
            r#"window.__bae_cep.contextMenu("a\"");"#
        );
    }
}
