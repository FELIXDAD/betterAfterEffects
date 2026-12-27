//! UI language (English / Simplified Chinese).
//!
//! Strings are keyed by their English text, gettext style: `tr("Project")`
//! returns "项目" when the UI language is Chinese. Chinese terms follow the
//! official Adobe After Effects Simplified Chinese UI; see docs/glossary.md.
//! Feature crates add their own tables with [`register`].
//!
//! Apart from the interface (`bae-ui` has its strings in the same table), so that
//! programs and crates without a window word their messages with it too.

use std::collections::{BTreeMap, HashMap};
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

/// Translate `en` into the current UI language. Unknown strings are returned unchanged, but for
/// the name of the program ([`set_program`]).
pub fn tr(en: &str) -> &str {
    let text = match lang() {
        Lang::En => en,
        Lang::Zh => tables().read().unwrap().get(en).copied().unwrap_or(en),
    };
    match PROGRAM.get() {
        Some(name) if text.contains(BAE) => with_name(text, name),
        _ => text,
    }
}

/// What the texts here call the program.
const BAE: &str = "BAE";

static PROGRAM: OnceLock<&'static str> = OnceLock::new();

/// The program is not BAE but another one made of the same crates, called `name`: so it calls
/// itself in every text.
pub fn set_program(name: &'static str) {
    if name != BAE {
        let _ = PROGRAM.set(name);
    }
}

/// `text` with `name` for the program's. Made once; there are only so many texts.
fn with_name(text: &str, name: &str) -> &'static str {
    static MADE: RwLock<BTreeMap<String, &'static str>> = RwLock::new(BTreeMap::new());
    if let Some(made) = MADE.read().unwrap().get(text) {
        return made;
    }
    let made: &'static str = Box::leak(named(text, name).into_boxed_str());
    MADE.write().unwrap().insert(text.to_owned(), made);
    made
}

/// `text` with `name` where it says BAE and means the program; a BAE project is one whichever
/// of them saves it.
fn named(text: &str, name: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(BAE) {
        let (before, after) = (&rest[..at], &rest[at + BAE.len()..]);
        let word = |c: char| c.is_ascii_alphanumeric();
        let whole = !before.ends_with(word) && !after.starts_with(word);
        let of_all = OF_ALL.iter().any(|what| after.starts_with(what))
            || BEFORE.contains(&before) && out.is_empty();
        out.push_str(before);
        out.push_str(if whole && !of_all { name } else { BAE });
        rest = after;
    }
    out + rest
}

/// After “BAE”: what is not the program's but everybody's.
const OF_ALL: &[&str] = &[
    " Project",
    " project",
    " Package",
    " Interchange",
    " Skin",
    " skin",
    " plug-in",
    " script",
    " 项目",
    " 工程",
    " 打包",
    " 交换",
    " 皮肤",
    " 插件",
    " 导出脚本",
];

/// At the start of a text, before it: BAE itself is meant.
const BEFORE: &[&str] = &["Open in ", "用 "];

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
    fn a_program_calls_itself_by_its_name() {
        for (text, says) in [
            ("Quit BAE", "Quit BPR"),
            ("退出 BAE", "退出 BPR"),
            (
                "Update BAE to open it: BAE is old.",
                "Update BPR to open it: BPR is old.",
            ),
            (
                "“{file}” is not a BAE project. Open it in BAE.",
                "“{file}” is not a BAE project. Open it in BPR.",
            ),
            ("BAE 项目（.bae、.baez）", "BAE 项目（.bae、.baez）"),
            ("用 BAE 打开", "用 BAE 打开"),
            ("Open in BAE", "Open in BAE"),
            ("欢迎使用 BAE", "欢迎使用 BPR"),
            ("BAEX", "BAEX"),
            ("Close", "Close"),
        ] {
            assert_eq!(named(text, "BPR"), says);
            assert_eq!(with_name(text, "BPR"), says);
        }
        // Not said twice what was made once.
        let made = with_name("Quit BAE", "BPR");
        assert!(std::ptr::eq(made, with_name("Quit BAE", "BPR")));
        // BAE itself changes nothing.
        set_program("BAE");
        assert_eq!(tr("About BAE"), "About BAE");
    }

    #[test]
    fn locale_detection() {
        assert_eq!(Lang::from_locale("zh_CN.UTF-8"), Lang::Zh);
        assert_eq!(Lang::from_locale("zh-Hans"), Lang::Zh);
        assert_eq!(Lang::from_locale("en_US"), Lang::En);
    }
}
