//! # bae-cep — After Effects CEP extension panels
//!
//! HTML panels written for After Effects' Common Extensibility Platform
//! (CEP 12) run in BAE in the operating system's WebView (WKWebView on
//! macOS, WebView2 on Windows; nothing bundled), docked like BAE's own
//! panels. This crate holds what does not need a window:
//!
//! - [`discover`]: CEP's system and user extension folders, and AE's rules
//!   for what loads (the manifest lists AE at this version; signed with its
//!   files unchanged, or `PlayerDebugMode` on).
//! - [`manifest`]: `CSXS/manifest.xml` (extensions, page, host script,
//!   size, icons, Window ▸ Extensions name).
//! - [`host`]: the answers to `getHostEnvironment()` (with the UI theme),
//!   `getSystemPath()`, `getExtensions()`.
//! - [`bridge`]: the page's `window.__adobe_cep__` (the script injected
//!   before the page's own, with `window.cep` and the Node stand-ins), the
//!   messages it posts, and the calls back.
//! - [`fs`]: `cep.fs` and Node's `fs` on the files themselves.
//! - [`process`]: `cep.process` and Node's `child_process`.
//! - [`menu`]: the flyout and context menus pages set.
//! - [`signature`]: whether a bundle is signed by its certificate and its
//!   files are the ones signed ([`c14n`], [`rsa`]).
//!
//! The app (`bae-shell`) creates the WebViews, runs `evalScript` in the
//! ExtendScript engine (`bae-script`), answers the pages' synchronous host
//! calls (gated by the scripting preference) and routes events.

pub mod aes;
pub mod bridge;
pub mod c14n;
pub mod descriptors;
pub mod discover;
pub mod files;
pub mod fs;
pub mod host;
pub mod manifest;
pub mod menu;
pub mod net;
pub mod node;
pub mod process;
pub mod rsa;
pub mod signature;
pub mod version;

pub use discover::{Found, Rules, Skipped};
pub use manifest::{Bundle, Extension, UiKind};

/// After Effects' host id in manifests (`<Host Name="AEFT">`).
pub const HOST: &str = "AEFT";
