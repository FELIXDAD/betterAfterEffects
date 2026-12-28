//! Suites plug-ins offer one another ("SP Suites Suite"), and the general plug-ins
//! (AEGPs) that offer them, started when an effect asks for a suite nobody here has
//! ([`bae_aex_host::general`]).
//!
//! What the functions of "SP Suites Suite" say was asked of AE 26.2.1 with two plug-ins
//! of our own, one that offers a suite and one that asks for it.
//!
//! Each process has its own copy of a general plug-in, there for its suites only: its
//! idle hooks do not run (there is a copy for each effect, and in AE one), its menu
//! commands and panels are taken and shown nowhere.

// Suites are boxed: plug-ins keep where they are.
#![allow(clippy::vec_box)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use after_effects_sys as ae;
use bae_aex_host::binary;
use bae_aex_host::general::{Answer, General, Question};
use bae_aex_host::ipc::{Reply, Request};
use bae_aex_host::pipl::PluginKind;
use bae_aex_host::scan::{ARCH, ae_folders, scan};
use bae_ipc::{read_message, write_message};

use crate::host::{open_library, suites};

/// AE's codes of these functions.
const NOT_FOUND: ae::SPErr = i32::from_be_bytes(*b"S!Fd");
const EXISTS: ae::SPErr = i32::from_be_bytes(*b"SExi");
const RELEASED: ae::SPErr = i32::from_be_bytes(*b"SRel");
const BAD: ae::SPErr = i32::from_be_bytes(*b"Parm");
const OK: ae::SPErr = ae::kSPNoError as ae::SPErr;

// ---------------------------------------------------------------- the line to BAE

/// The pipes to BAE and from it, while a request is worked on.
struct Line {
    pipes: Option<(File, File)>,
    works: bool,
}

static LINE: Mutex<Line> = Mutex::new(Line {
    pipes: None,
    works: false,
});

/// Holds the pipes: whoever asks BAE something reads its answer before another does.
pub struct Turn(MutexGuard<'static, Line>);

/// Waits for the pipes.
pub fn turn() -> Turn {
    Turn(LINE.lock().unwrap_or_else(PoisonError::into_inner))
}

impl Turn {
    /// A request came (`works`), or its reply is about to be written: only in between
    /// BAE answers questions.
    pub fn works(&mut self, works: bool) {
        self.0.works = works;
    }

    /// Questions go to BAE through `output`, answers come from `input`.
    pub fn through(&mut self, output: File, input: File) {
        self.0.pipes = Some((output, input));
    }
}

/// Asks BAE; a runner started by hand looks itself. No answer when BAE is not there for it
/// (a thread of the plug-in's that goes on after its command).
fn ask(question: Question) -> Option<Answer> {
    let mut turn = turn();
    let Line { pipes, works } = &mut *turn.0;
    let Some((output, input)) = pipes else {
        if cfg!(test) {
            return None;
        }
        static OWN: std::sync::OnceLock<General> = std::sync::OnceLock::new();
        let own = OWN.get_or_init(|| {
            let files = scan(&ae_folders()).general.into_iter();
            General::new(files.map(|f| (f, None)).collect(), Box::new(Vec::new))
        });
        drop(turn);
        return Some(own.answer(&question));
    };
    if !*works {
        return None;
    }
    write_message(output, &Reply::Asks(question)).ok()?;
    match serde_json::from_slice(&read_message(input).ok()?).ok()? {
        Request::Answer(answer) => Some(answer),
        _ => None,
    }
}

/// Every effect BAE has: match name, name and category.
pub(crate) fn effects() -> Vec<[String; 3]> {
    match ask(Question::Effects) {
        Some(Answer::Effects(all)) => all
            .into_iter()
            .map(|e| [e.match_name, e.name, e.category])
            .collect(),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------- the suites

/// A suite as "SP Suites Suite" knows it: one a plug-in offers, or one of AE's.
struct Suite {
    name: CString,
    api: i32,
    internal: i32,
    /// The table the plug-in gave (an address); none for AE's, asked for when wanted.
    offered: Option<usize>,
    used: i32,
}

static SUITES: Mutex<Vec<Box<Suite>>> = Mutex::new(Vec::new());

fn all() -> MutexGuard<'static, Vec<Box<Suite>>> {
    SUITES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The suite `name` at `api` that plug-ins get: the newest `internal` version of it, or
/// just this one.
fn find<'a>(
    all: &'a mut [Box<Suite>],
    name: &CStr,
    api: i32,
    internal: Option<i32>,
) -> Option<&'a mut Box<Suite>> {
    all.iter_mut()
        .filter(|s| *s.name == *name && s.api == api && internal.is_none_or(|i| s.internal == i))
        .max_by_key(|s| s.internal)
}

/// The suite `name` at `version` a plug-in offers, used once more.
pub(crate) fn offered(name: &CStr, version: i32) -> Option<*const c_void> {
    let mut all = all();
    let suite = find(&mut all, name, version, None)?;
    let table = suite.offered?;
    suite.used += 1;
    Some(table as *const c_void)
}

/// A plug-in is done with the suite `name` at `version`; `None` when no plug-in offers it.
pub(crate) fn released(name: &CStr, version: i32) -> Option<ae::SPErr> {
    let mut all = all();
    let suite = find(&mut all, name, version, None).filter(|s| s.offered.is_some())?;
    Some(match suite.used {
        0 => RELEASED,
        _ => {
            suite.used -= 1;
            OK
        }
    })
}

/// The suites asked for that no plug-in offers: BAE is asked once in a process.
static NOBODYS: Mutex<Vec<CString>> = Mutex::new(Vec::new());

/// [`offered`], from the general plug-in that has it: it is started first, as AE starts
/// all of them before any effect.
pub(crate) fn offered_by_another(name: &CStr, version: i32) -> Option<*const c_void> {
    // (AE has it, or its own plug-ins have: no other plug-in does.)
    let nobodys = || NOBODYS.lock().unwrap_or_else(PoisonError::into_inner);
    if crate::ae_suites::has(name.to_bytes()) || nobodys().iter().any(|n| **n == *name) {
        return None;
    }
    let suite = name.to_str().ok()?;
    let mut not = None;
    loop {
        let question = Question::WhoOffers {
            from: crate::host::plugin_file().unwrap_or_default(),
            suite: suite.to_owned(),
            not,
        };
        let Answer::Plugin(plugin) = ask(question)? else {
            return None;
        };
        let Some(plugin) = plugin else {
            nobodys().push(name.to_owned());
            return None;
        };
        if let Err(e) = start(&plugin) {
            eprintln!(
                "bae-aex-runner: {} did not start for the suite {suite}: {e}",
                plugin.display()
            );
        }
        if let Some(table) = offered(name, version) {
            ask(Question::Offered);
            eprintln!(
                "bae-aex-runner: suite {suite} v{version} is {}'s",
                plugin.display()
            );
            return Some(table);
        }
        not = Some(plugin);
    }
}

/// The list the functions of "SP Suites Suite" are called with. There is one, which a null
/// one means, too.
type List = *mut c_void;
type Ref = *mut Suite;

/// "SP Suites Suite" 2, as Adobe's plug-in architecture (PICA) documents it.
#[repr(C)]
pub(crate) struct SuitesSuite {
    allocate_list: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut List) -> ae::SPErr,
    free_list: unsafe extern "C" fn(List) -> ae::SPErr,
    add: unsafe extern "C" fn(
        List,
        *mut c_void,
        *const c_char,
        i32,
        i32,
        *const c_void,
        *mut Ref,
    ) -> ae::SPErr,
    acquire: unsafe extern "C" fn(List, *const c_char, i32, i32, *mut *const c_void) -> ae::SPErr,
    release: unsafe extern "C" fn(List, *const c_char, i32, i32) -> ae::SPErr,
    find: unsafe extern "C" fn(List, *const c_char, i32, i32, *mut Ref) -> ae::SPErr,
    new_iterator: unsafe extern "C" fn(List, *mut *mut usize) -> ae::SPErr,
    next: unsafe extern "C" fn(*mut usize, *mut Ref) -> ae::SPErr,
    delete_iterator: unsafe extern "C" fn(*mut usize) -> ae::SPErr,
    host: unsafe extern "C" fn(Ref, *mut *mut c_void) -> ae::SPErr,
    name: unsafe extern "C" fn(Ref, *mut *const c_char) -> ae::SPErr,
    api_version: unsafe extern "C" fn(Ref, *mut i32) -> ae::SPErr,
    internal_version: unsafe extern "C" fn(Ref, *mut i32) -> ae::SPErr,
    procs: unsafe extern "C" fn(Ref, *mut *const c_void) -> ae::SPErr,
    used: unsafe extern "C" fn(Ref, *mut i32) -> ae::SPErr,
}

pub(crate) static SUITES_SUITE: SuitesSuite = SuitesSuite {
    allocate_list,
    free_list,
    add,
    acquire,
    release,
    find: find_suite,
    new_iterator,
    next,
    delete_iterator,
    host: suite_host,
    name: suite_name,
    api_version,
    internal_version,
    procs,
    used,
};

/// [`all`], AE's own among them.
fn with_ae() -> MutexGuard<'static, Vec<Box<Suite>>> {
    let mut all = all();
    if all.iter().all(|s| s.offered.is_some()) {
        for (name, versions) in crate::ae_suites::SUITES {
            let name = CStr::from_bytes_with_nul(name).expect("a C string");
            all.extend(versions.iter().map(|version| {
                Box::new(Suite {
                    name: name.to_owned(),
                    api: *version,
                    internal: 1,
                    offered: None,
                    used: 0,
                })
            }));
        }
    }
    all
}

/// Writes `value` to the plug-in's `out`.
///
/// # Safety
/// `out` is null or the plug-in's out value.
unsafe fn give<T>(out: *mut T, value: T) -> ae::SPErr {
    if out.is_null() {
        return BAD;
    }
    // SAFETY: as the caller accepts.
    unsafe { out.write(value) };
    OK
}

/// What `read` finds of the suite `suite`, to `out`.
///
/// # Safety
/// `out` is null or the plug-in's out value.
unsafe fn tell<T>(suite: Ref, out: *mut T, read: impl FnOnce(&Suite) -> T) -> ae::SPErr {
    let value = {
        let all = with_ae();
        let suite = all.iter().find(|s| std::ptr::eq(&***s, suite));
        suite.map(|s| read(s))
    };
    match value {
        // SAFETY: as the caller accepts.
        Some(value) => unsafe { give(out, value) },
        None => crate::gaps::refused(BAD),
    }
}

/// # Safety
/// `name` is null or a C string.
unsafe fn named<'a>(name: *const c_char) -> Option<&'a CStr> {
    // SAFETY: as the caller accepts.
    (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) })
}

unsafe extern "C" fn allocate_list(_: *mut c_void, _: *mut c_void, out: *mut List) -> ae::SPErr {
    // SAFETY: the plug-in's out value.
    unsafe { give(out, std::ptr::null_mut()) }
}

unsafe extern "C" fn free_list(_: List) -> ae::SPErr {
    OK
}

unsafe extern "C" fn add(
    _: List,
    _: *mut c_void,
    name: *const c_char,
    api: i32,
    internal: i32,
    table: *const c_void,
    out: *mut Ref,
) -> ae::SPErr {
    // SAFETY: the plug-in's C string.
    let Some(name) = (unsafe { named(name) }) else {
        return crate::gaps::refused(BAD);
    };
    let mut all = with_ae();
    if find(&mut all, name, api, Some(internal)).is_some() {
        return EXISTS;
    }
    let mut suite = Box::new(Suite {
        name: name.to_owned(),
        api,
        internal,
        offered: Some(table as usize),
        used: 0,
    });
    if !out.is_null() {
        // SAFETY: the plug-in's out value.
        unsafe { out.write(&raw mut *suite) };
    }
    all.push(suite);
    OK
}

/// The version of a suite that is asked for: 0 is the newest.
fn asked(internal: i32) -> Option<i32> {
    (internal != 0).then_some(internal)
}

unsafe extern "C" fn acquire(
    _: List,
    name: *const c_char,
    api: i32,
    internal: i32,
    out: *mut *const c_void,
) -> ae::SPErr {
    // SAFETY: the plug-in's C string.
    let Some(name) = (unsafe { named(name) }) else {
        return crate::gaps::refused(BAD);
    };
    let offered = {
        let mut all = with_ae();
        let Some(suite) = find(&mut all, name, api, asked(internal)) else {
            return NOT_FOUND;
        };
        suite.used += 1;
        suite.offered
    };
    let table = match offered {
        Some(table) => Some(table as *const c_void),
        None => crate::host::given(name.to_bytes_with_nul(), api),
    };
    match table {
        // SAFETY: the plug-in's out value.
        Some(table) => unsafe { give(out, table) },
        None => NOT_FOUND,
    }
}

unsafe extern "C" fn release(_: List, name: *const c_char, api: i32, internal: i32) -> ae::SPErr {
    // SAFETY: the plug-in's C string.
    let Some(name) = (unsafe { named(name) }) else {
        return crate::gaps::refused(BAD);
    };
    let mut all = with_ae();
    match find(&mut all, name, api, asked(internal)) {
        Some(suite) if suite.used > 0 => {
            suite.used -= 1;
            OK
        }
        Some(_) => RELEASED,
        None => NOT_FOUND,
    }
}

/// Null for a suite there is not, and no error.
unsafe extern "C" fn find_suite(
    _: List,
    name: *const c_char,
    api: i32,
    internal: i32,
    out: *mut Ref,
) -> ae::SPErr {
    // SAFETY: the plug-in's C string.
    let Some(name) = (unsafe { named(name) }) else {
        return crate::gaps::refused(BAD);
    };
    let mut all = with_ae();
    let found = find(&mut all, name, api, asked(internal));
    let found = found.map_or(std::ptr::null_mut(), |s| &raw mut **s);
    // SAFETY: the plug-in's out value.
    unsafe { give(out, found) }
}

unsafe extern "C" fn new_iterator(_: List, out: *mut *mut usize) -> ae::SPErr {
    if out.is_null() {
        return crate::gaps::refused(BAD);
    }
    // SAFETY: the plug-in's out value.
    unsafe { give(out, Box::into_raw(Box::new(0))) }
}

/// Null after the last.
unsafe extern "C" fn next(iterator: *mut usize, out: *mut Ref) -> ae::SPErr {
    // SAFETY: of `new_iterator`, not deleted.
    let Some(at) = (unsafe { iterator.as_mut() }) else {
        return crate::gaps::refused(BAD);
    };
    let mut all = with_ae();
    let suite = all.get_mut(*at);
    let suite = suite.map_or(std::ptr::null_mut(), |s| &raw mut **s);
    *at += 1;
    // SAFETY: the plug-in's out value.
    unsafe { give(out, suite) }
}

unsafe extern "C" fn delete_iterator(iterator: *mut usize) -> ae::SPErr {
    if iterator.is_null() {
        return crate::gaps::refused(BAD);
    }
    // SAFETY: of `new_iterator`, deleted once.
    drop(unsafe { Box::from_raw(iterator) });
    OK
}

/// None is known: plug-ins offer theirs without saying who they are.
unsafe extern "C" fn suite_host(suite: Ref, out: *mut *mut c_void) -> ae::SPErr {
    // SAFETY: the plug-in's out value.
    unsafe { tell(suite, out, |_| std::ptr::null_mut()) }
}

unsafe extern "C" fn suite_name(suite: Ref, out: *mut *const c_char) -> ae::SPErr {
    // SAFETY: the plug-in's out value (the name stays, as the suite does).
    unsafe { tell(suite, out, |s| s.name.as_ptr()) }
}

unsafe extern "C" fn api_version(suite: Ref, out: *mut i32) -> ae::SPErr {
    // SAFETY: the plug-in's out value.
    unsafe { tell(suite, out, |s| s.api) }
}

unsafe extern "C" fn internal_version(suite: Ref, out: *mut i32) -> ae::SPErr {
    // SAFETY: the plug-in's out value.
    unsafe { tell(suite, out, |s| s.internal) }
}

unsafe extern "C" fn procs(suite: Ref, out: *mut *const c_void) -> ae::SPErr {
    // SAFETY: the plug-in's out value.
    unsafe {
        tell(suite, out, |s| match s.offered {
            Some(table) => table as *const c_void,
            None => {
                crate::host::given(s.name.to_bytes_with_nul(), s.api).unwrap_or(std::ptr::null())
            }
        })
    }
}

unsafe extern "C" fn used(suite: Ref, out: *mut i32) -> ae::SPErr {
    // SAFETY: the plug-in's out value.
    unsafe { tell(suite, out, |s| s.used) }
}

// ---------------------------------------------------------------- general plug-ins

/// A plug-in as AE numbers them.
struct Numbered {
    /// Its code; none for an effect that took a number (AEGP_RegisterWithAEGP).
    library: Option<PathBuf>,
    /// What is handed to its hooks.
    refcon: usize,
    /// It is here for its suites ([`start`]).
    guest: bool,
}

/// The first number given is 1: AE's own come first there, and an effect that asks for
/// none passes 0.
static NUMBERED: Mutex<Vec<Numbered>> = Mutex::new(Vec::new());

fn numbered() -> MutexGuard<'static, Vec<Numbered>> {
    NUMBERED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A number for one more plug-in.
fn number(plugin: Numbered) -> ae::AEGP_PluginID {
    let mut all = numbered();
    all.push(plugin);
    all.len() as ae::AEGP_PluginID
}

fn of<T>(id: ae::AEGP_PluginID, read: impl FnOnce(&mut Numbered) -> T) -> Option<T> {
    let at = usize::try_from(id).ok()?.checked_sub(1)?;
    numbered().get_mut(at).map(read)
}

/// A number for an effect, with what its hooks are handed.
pub(crate) fn number_effect(refcon: usize) -> ae::AEGP_PluginID {
    number(Numbered {
        library: None,
        refcon,
        guest: false,
    })
}

/// What the hooks of plug-in `id` are handed.
pub(crate) fn refcon(id: ae::AEGP_PluginID) -> usize {
    of(id, |p| p.refcon).unwrap_or(0)
}

/// Whether plug-in `id` is here for its suites only.
pub(crate) fn is_guest(id: ae::AEGP_PluginID) -> bool {
    of(id, |p| p.guest).unwrap_or(false)
}

/// The code of general plug-in `id`.
pub(crate) fn library_of(id: ae::AEGP_PluginID) -> Option<PathBuf> {
    of(id, |p| p.library.clone())?
}

/// The general plug-ins started here.
static STARTED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Starts the general plug-ins of the file `plugin`, unless they are.
fn start(plugin: &Path) -> Result<(), String> {
    {
        let mut started = STARTED.lock().unwrap_or_else(PoisonError::into_inner);
        if started.iter().any(|p| p == plugin) {
            return Ok(());
        }
        started.push(plugin.to_owned());
    }
    eprintln!("bae-aex-runner: starting {}", plugin.display());
    let asked = crate::gaps::while_of(plugin);
    let file = binary::read_plugin(plugin)?;
    let _doing = crate::crash::doing("the start of a general plug-in");
    // SAFETY: loading a plug-in runs its initialisers; that is what this process is for.
    // It is never unloaded, as effects are not.
    let library = std::mem::ManuallyDrop::new(
        unsafe { open_library(&file.library) }.map_err(|e| e.to_string())?,
    );
    let mut done = Ok(());
    for about in file.effects.iter().filter(|d| d.kind == PluginKind::Aegp) {
        let Some(entry) = about.entry_points.iter().find(|e| e.arch == ARCH) else {
            continue;
        };
        type Entry = unsafe extern "C" fn(
            *mut ae::SPBasicSuite,
            ae::A_long,
            ae::A_long,
            ae::AEGP_PluginID,
            *mut ae::AEGP_GlobalRefcon,
        ) -> ae::A_Err;
        // SAFETY: the PiPL names this symbol as a general plug-in's entry point.
        let entry =
            *unsafe { library.get::<Entry>(entry.symbol.as_bytes()) }.map_err(|e| e.to_string())?;
        let id = number(Numbered {
            library: Some(file.library.clone()),
            refcon: 0,
            guest: true,
        });
        let mut refcon: ae::AEGP_GlobalRefcon = std::ptr::null_mut();
        // SAFETY: the SDK's signature; AE 26.2.1 says it is 126.2.
        let err = unsafe { entry(suites(), 126, 2, id, &mut refcon) };
        of(id, |p| p.refcon = refcon as usize);
        if err != ae::A_Err_NONE as ae::A_Err {
            done = Err(format!("{} failed ({err})", about.name));
        }
    }
    drop(asked);
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &CStr = c"BAE Duck Suite 1";

    /// A suite as a plug-in gets it from the basic suite, and gives it back.
    fn acquired(name: &CStr, version: i32) -> Result<*const c_void, ae::SPErr> {
        let _alone = crate::gaps::alone();
        let mut table = std::ptr::null();
        // SAFETY: the basic suite, a C string and an out value.
        let err = unsafe { (*suites()).AcquireSuite.unwrap()(name.as_ptr(), version, &mut table) };
        if err == OK { Ok(table) } else { Err(err) }
    }

    fn given_back(version: i32) -> ae::SPErr {
        // SAFETY: the basic suite and a C string.
        unsafe { (*suites()).ReleaseSuite.unwrap()(NAME.as_ptr(), version) }
    }

    /// What AE 26.2.1 answered two plug-ins of our own, one after another.
    #[test]
    fn offered_suites_are_as_in_ae() {
        let null: List = std::ptr::null_mut();
        let their = acquired(c"SP Suites Suite", 2).unwrap();
        assert_eq!(acquired(c"SP Suites Suite", 1), Err(NOT_FOUND));
        // SAFETY: the suite of that name.
        let their = unsafe { &*their.cast::<SuitesSuite>() };
        let (first, second) = ([1_usize], [2_usize]);
        let [first, second] = [&first, &second].map(|t| t.as_ptr().cast::<c_void>());
        let at = |api: i32, internal: i32| {
            let (mut table, mut suite) = (std::ptr::null(), null.cast());
            // SAFETY: a C string and out values.
            unsafe {
                let got = (their.acquire)(null, NAME.as_ptr(), api, internal, &mut table);
                let found = (their.find)(null, NAME.as_ptr(), api, internal, &mut suite);
                assert_eq!(found, OK);
                (got, table, suite)
            }
        };
        let offer = |internal: i32, table| {
            let mut suite: Ref = null.cast();
            // SAFETY: a C string, a table that stays and an out value.
            let err =
                unsafe { (their.add)(null, null, NAME.as_ptr(), 1, internal, table, &mut suite) };
            (err, suite)
        };
        let count = |suite: Ref| {
            let mut n = -1;
            // SAFETY: a suite there is, and an out value.
            assert_eq!(unsafe { (their.used)(suite, &mut n) }, OK);
            n
        };

        assert_eq!(acquired(NAME, 1), Err(NOT_FOUND));
        assert_eq!(at(1, 1), (NOT_FOUND, std::ptr::null(), null.cast()));
        let (err, suite) = offer(1, first);
        assert_eq!((err, count(suite)), (OK, 0));
        assert_eq!([0, 2, 3].map(|v| acquired(NAME, v)), [Err(NOT_FOUND); 3]);
        assert_eq!((acquired(NAME, 1), count(suite)), (Ok(first), 1));
        assert_eq!(at(1, 1), (OK, first, suite));
        assert_eq!(at(1, 0), (OK, first, suite));
        for (api, internal) in [(1, 2), (1, -1), (2, 1)] {
            let none = (NOT_FOUND, std::ptr::null(), null.cast());
            assert_eq!(at(api, internal), none, "{api}.{internal}");
        }
        // The same once more is refused; a newer one takes its place.
        assert_eq!(offer(1, second).0, EXISTS);
        assert_eq!(acquired(NAME, 1), Ok(first));
        assert_eq!(count(suite), 4);
        assert_eq!(offer(2, second).0, OK);
        assert_eq!(acquired(NAME, 1), Ok(second));
        assert_eq!([given_back(1), given_back(1)], [OK, RELEASED]);
        assert_eq!((count(suite), acquired(NAME, 1)), (4, Ok(second)));

        // The list has AE's own, too, which come from it as they do else.
        let (mut iterator, mut names) = (std::ptr::null_mut(), Vec::new());
        // SAFETY: out values, and an iterator until it is deleted.
        unsafe {
            assert_eq!((their.new_iterator)(null, &mut iterator), OK);
            loop {
                let mut suite: Ref = null.cast();
                assert_eq!((their.next)(iterator, &mut suite), OK);
                if suite.is_null() {
                    break;
                }
                let (mut name, mut version) = (std::ptr::null(), 0);
                assert_eq!((their.name)(suite, &mut name), OK);
                assert_eq!((their.api_version)(suite, &mut version), OK);
                names.push((CStr::from_ptr(name).to_owned(), version));
            }
            assert_eq!((their.delete_iterator)(iterator), OK);
            let mut handles = std::ptr::null();
            let name = c"PF Handle Suite".as_ptr();
            assert_eq!((their.acquire)(null, name, 2, 0, &mut handles), OK);
            assert_eq!(Ok(handles), acquired(c"PF Handle Suite", 2));
        }
        let versions = |name: &CStr| names.iter().filter(|(n, _)| **n == *name).count();
        assert_eq!((versions(NAME), versions(c"PF World Suite")), (2, 2));
    }

    /// Whoever asks for a number gets another, with what its hooks are handed.
    #[test]
    fn plugins_are_numbered() {
        let [one, two] = [0x11, 0x22].map(number_effect);
        assert_ne!(one, two);
        assert_eq!([refcon(one), refcon(two), refcon(0)], [0x11, 0x22, 0]);
        assert!(!is_guest(one) && library_of(one).is_none());
    }
}
