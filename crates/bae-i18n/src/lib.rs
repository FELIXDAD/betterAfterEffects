//! UI language (English / Simplified Chinese).
//!
//! Strings are keyed by their English text, gettext style: `tr("Project")`
//! returns "项目" when the UI language is Chinese. Chinese terms follow the
//! official Adobe After Effects Simplified Chinese UI; see docs/glossary.md.
//! Feature crates add their own tables with [`register`].
//!
//! Apart from the interface (`bae-ui` has its strings in the same table), so that
//! programs and crates without a window word their messages with it too.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Lang {
    #[default]
    En,
    Zh,
}

impl Lang {
    /// Locale exposed to CEP and ExtendScript.
    pub fn locale(self) -> &'static str {
        match self {
            Lang::En => "en_US",
            Lang::Zh => "zh_CN",
        }
    }

    /// Pick the language from a locale string such as `zh_CN.UTF-8` or `zh-Hans`.
    pub fn from_locale(locale: &str) -> Lang {
        if locale.to_ascii_lowercase().starts_with("zh") {
            Lang::Zh
        } else {
            Lang::En
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);
static SYSTEM: AtomicU8 = AtomicU8::new(0);

type Table = HashMap<&'static str, &'static str>;

fn tables() -> &'static RwLock<Table> {
    static TABLE: OnceLock<RwLock<Table>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::Zh,
        _ => Lang::En,
    }
}

/// Records the system's UI language (what Preferences > Appearance > Language
/// "Follow System" picks); the host detects it at startup.
pub fn set_system_lang(lang: Lang) {
    SYSTEM.store(lang as u8, Ordering::Relaxed);
}

pub fn system_lang() -> Lang {
    match SYSTEM.load(Ordering::Relaxed) {
        1 => Lang::Zh,
        _ => Lang::En,
    }
}

/// The language a Preferences > Appearance > Language value picks: `zh-CN`,
/// `en`, otherwise (`system`) the system's.
pub fn lang_for_setting(value: &str) -> Lang {
    match value {
        "zh-CN" => Lang::Zh,
        "en" => Lang::En,
        _ => system_lang(),
    }
}

/// Add (English, Chinese) pairs. Later registrations override earlier ones.
pub fn register(pairs: &[(&'static str, &'static str)]) {
    let mut t = tables().write().unwrap();
    t.extend(pairs.iter().copied());
}

/// [`register`] for the strings everything else builds on: whatever was registered
/// before stays.
pub fn register_base(pairs: impl IntoIterator<Item = (&'static str, &'static str)>) {
    let mut t = tables().write().unwrap();
    for (en, zh) in pairs {
        t.entry(en).or_insert(zh);
    }
}

/// Translate `en` into the current UI language. Unknown strings are returned unchanged.
pub fn tr(en: &str) -> &str {
    if lang() == Lang::En {
        return en;
    }
    let t = tables().read().unwrap();
    t.get(en).copied().unwrap_or(en)
}

/// Whether `en` has a Chinese translation in the registered tables, whatever the
/// current language (for tests that check coverage without switching the global
/// language under other tests).
pub fn has_translation(en: &str) -> bool {
    let t = tables().read().unwrap();
    t.contains_key(en)
}

/// The Chinese for `en`, whatever the current language (`None` when there is none).
/// For tests and tools that check translations without switching the global language.
pub fn translation(en: &str) -> Option<&'static str> {
    let t = tables().read().unwrap();
    t.get(en).copied()
}

/// Every registered (English, Chinese) pair, sorted by the English key.
pub fn all_pairs() -> Vec<(&'static str, &'static str)> {
    let t = tables().read().unwrap();
    let mut pairs: Vec<_> = t.iter().map(|(en, zh)| (*en, *zh)).collect();
    pairs.sort_unstable();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_english() {
        register(&[("Close", "关闭"), ("Project", "项目")]);
        register_base([("Close", "收起"), ("Panel", "面板")]);
        set_lang(Lang::Zh);
        assert_eq!(tr("Close"), "关闭");
        assert_eq!(tr("Panel"), "面板");
        assert_eq!(tr("No such string"), "No such string");
        assert!(has_translation("Close") && !has_translation("No such string"));
        set_lang(Lang::En);
        assert_eq!(tr("Project"), "Project");
    }

    #[test]
    fn locale_detection() {
        assert_eq!(Lang::from_locale("zh_CN.UTF-8"), Lang::Zh);
        assert_eq!(Lang::from_locale("zh-Hans"), Lang::Zh);
        assert_eq!(Lang::from_locale("en_US"), Lang::En);
    }
}
