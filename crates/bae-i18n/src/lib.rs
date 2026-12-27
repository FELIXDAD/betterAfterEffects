//! UI language (English / Simplified Chinese).
//!
//! Strings are keyed by their English text, gettext style: `tr("Project")`
//! returns "项目" when the UI language is Chinese. Chinese terms follow the
//! official Adobe After Effects Simplified Chinese UI; see docs/glossary.md.
//! Feature crates add their own tables with [`register`].
//!
//! Apart from the interface (`bae-ui` has its strings in the same table), so that
//! programs and crates without a window word their messages with it too.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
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

/// The words of one workspace: BAE says 组 where BAI says 编组, and both can be in one program.
struct Own {
    of: &'static str,
    table: Table,
}

static OWN: RwLock<Vec<Own>> = RwLock::new(Vec::new());

/// Whose words come first: 0 those of all, else one more than the place in [`OWN`].
static FRONT: AtomicUsize = AtomicUsize::new(0);
/// How many workspaces have words of their own.
static OWNERS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Whose table [`register`] fills on this thread now.
    static ADDING: Cell<Option<usize>> = const { Cell::new(None) };
}

/// What `add` registers are the words of the workspace `of`: they come first while it is in
/// front ([`set_front`]), and change nobody else's.
pub fn register_for<R>(of: &'static str, add: impl FnOnce() -> R) -> R {
    let at = {
        let mut own = OWN.write().unwrap();
        own.iter().position(|o| o.of == of).unwrap_or_else(|| {
            own.push(Own {
                of,
                table: Table::new(),
            });
            OWNERS.store(own.len(), Ordering::Release);
            own.len() - 1
        })
    };
    let before = ADDING.replace(Some(at));
    let out = add();
    ADDING.set(before);
    out
}

/// The workspace `of` is in front from now on.
pub fn set_front(of: &str) {
    let own = OWN.read().unwrap();
    let at = own.iter().position(|o| o.of == of);
    FRONT.store(at.map_or(0, |at| at + 1), Ordering::Relaxed);
}

/// The Chinese for `en`: of the workspace in front, else everybody's, else of whichever has it.
fn find(en: &str) -> Option<&'static str> {
    let shared = || tables().read().unwrap().get(en).copied();
    if OWNERS.load(Ordering::Acquire) == 0 {
        return shared();
    }
    let own = OWN.read().unwrap();
    let front = FRONT.load(Ordering::Relaxed).checked_sub(1);
    let front = front.and_then(|at| own.get(at)?.table.get(en).copied());
    front
        .or_else(shared)
        .or_else(|| own.iter().find_map(|o| o.table.get(en).copied()))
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

/// Add (English, Chinese) pairs. Later registrations override earlier ones. (Within
/// [`register_for`] they are that workspace's.)
pub fn register(pairs: &[(&'static str, &'static str)]) {
    if let Some(at) = ADDING.get() {
        OWN.write().unwrap()[at].table.extend(pairs.iter().copied());
        return;
    }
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
        Lang::Zh => find(en).unwrap_or(en),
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
/// language under other tests). Within [`register_for`]: in that workspace's own.
pub fn has_translation(en: &str) -> bool {
    match ADDING.get() {
        Some(at) => OWN.read().unwrap()[at].table.contains_key(en),
        None => find(en).is_some(),
    }
}

/// The Chinese for `en`, whatever the current language (`None` when there is none).
/// For tests and tools that check translations without switching the global language.
pub fn translation(en: &str) -> Option<&'static str> {
    find(en)
}

/// Every registered (English, Chinese) pair that is not a workspace's own, sorted by the
/// English key.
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

    /// Two workspaces of one program can have another word for the same thing.
    #[test]
    fn a_workspace_has_its_own_words() {
        register(&[("Own: Group", "组"), ("Own: File", "文件")]);
        let known = register_for("own-draw", || {
            let known = has_translation("Own: Group");
            register(&[("Own: Group", "编组"), ("Own: Artboard", "画板")]);
            known || !has_translation("Own: Artboard")
        });
        assert!(!known, "a workspace sees only its own while it adds them");
        // Everybody's stay what they were, and what only it has is found, too.
        assert_eq!(translation("Own: Group"), Some("组"));
        assert_eq!(translation("Own: Artboard"), Some("画板"));
        set_front("own-draw");
        let drawn = ["Own: Group", "Own: File"].map(translation);
        set_front("own-motion");
        assert_eq!(drawn, [Some("编组"), Some("文件")]);
        assert_eq!(translation("Own: Group"), Some("组"));
        register(&[("Own: Later", "以后")]);
        assert!(all_pairs().contains(&("Own: Later", "以后")));
        assert!(!all_pairs().iter().any(|(en, _)| *en == "Own: Artboard"));
    }

    #[test]
    fn locale_detection() {
        assert_eq!(Lang::from_locale("zh_CN.UTF-8"), Lang::Zh);
        assert_eq!(Lang::from_locale("zh-Hans"), Lang::Zh);
        assert_eq!(Lang::from_locale("en_US"), Lang::En);
    }
}
