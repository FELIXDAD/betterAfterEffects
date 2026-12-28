//! Vector artwork on the system clipboard: the PDF that Illustrator and other vector
//! programs copy. Text and pictures are read through `arboard` where they are pasted.

use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};

/// One thread at a time uses the clipboard: neither system's is for two.
static ONE: Mutex<()> = Mutex::new(());

/// macOS: the user's clipboard, or one of its own for tests and measurements, which are not to
/// replace what the user copied (`BAE_CLIPBOARD` is its name).
#[cfg(target_os = "macos")]
fn name() -> &'static str {
    static NAME: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        if cfg!(test) {
            return format!("org.bae.tests.{}", std::process::id());
        }
        let own = std::env::var("BAE_CLIPBOARD").ok();
        own.unwrap_or_else(|| "com.apple.pasteboard.clipboard".into())
    });
    &NAME
}

/// The clipboard for the caller's thread alone, while it uses it through another library
/// (`arboard`, egui). Windows lets two threads of one program have it open at once, and one then
/// frees what the other reads; on macOS the program ends. What is in this module sees to that
/// itself, and is not to be called meanwhile.
pub fn alone() -> Alone {
    Alone(ONE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// See [`alone`]; ends when dropped.
#[must_use]
pub struct Alone(#[expect(dead_code, reason = "held")] MutexGuard<'static, ()>);

/// A number that changes whenever any program copies something. `None`: the system has none.
pub fn sequence() -> Option<u64> {
    let _alone = alone();
    imp::sequence()
}

/// For the interface, which looks at every frame: that number, and whether artwork is on the
/// clipboard. While another thread is reading, which may take a while, it is what it was before.
pub fn glance() -> (Option<u64>, bool) {
    static LAST: Mutex<(Option<u64>, bool)> = Mutex::new((None, false));
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let free = match ONE.try_lock() {
        Ok(alone) => Some(alone),
        Err(TryLockError::Poisoned(alone)) => Some(alone.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    };
    if free.is_some() {
        *last = (imp::sequence(), imp::has_artwork());
    }
    *last
}

/// What the system does when BAE reads the clipboard and the user did not just paste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Nothing.
    Free,
    /// It asks the user (macOS, as a user or a version of it has it).
    Asks,
    Denied,
}

/// On the main thread: `NSPasteboard` tells it, which is not for others.
pub fn access() -> Access {
    imp::access()
}

/// Whether artwork is on the clipboard; asks for its kinds only, not for the data.
pub fn has_artwork() -> bool {
    let _alone = alone();
    imp::has_artwork()
}

/// Windows: Illustrator emptied the clipboard to copy, and put nothing there. It opens it twice, a
/// millisecond apart, and gives up when one of the programs that watch the clipboard (remote
/// desktops, clipboard histories, cloud drives) has it open the second time. Asked without
/// opening it: BAE is not to be that program.
pub fn interrupted() -> bool {
    imp::interrupted()
}

/// Windows: the program that has the clipboard open right now, if it is neither Illustrator nor
/// BAE and says who it is.
pub fn holder() -> Option<String> {
    imp::holder()
}

/// Windows: whether what is on the clipboard is Illustrator's. It makes each kind when a program asks
/// for it, and BAE may ask before the user pastes. (macOS can ask the user then, so there it is
/// `false`.)
pub fn copied_in_illustrator() -> bool {
    imp::copied_in_illustrator()
}

/// Windows: whether a window of BAE is in front.
pub fn is_in_front() -> bool {
    imp::is_in_front()
}

/// Windows: [`illustrator`] for a paste that may come, with the clipboard's number while it is read.
/// `None` where another program goes on having the clipboard open: that one is not waited for.
pub fn illustrator_ahead() -> Option<(u64, Vec<u8>)> {
    let _alone = alone();
    imp::illustrator_ahead()
}

/// Whether some thread of BAE reads the clipboard right now: [`alone`] would wait for it.
pub fn busy() -> bool {
    matches!(ONE.try_lock(), Err(TryLockError::WouldBlock))
}

/// The PDF on the clipboard. Programs make each kind of what they copied when it is asked for,
/// which takes Illustrator longer than [`illustrator`].
pub fn pdf() -> Option<Vec<u8>> {
    let head = |d: &Vec<u8>| d[..d.len().min(1024)].windows(5).any(|w| w == b"%PDF-");
    let _alone = alone();
    imp::read(Kind::Pdf).filter(head)
}

/// Illustrator's own data on the clipboard.
pub fn illustrator() -> Option<Vec<u8>> {
    let _alone = alone();
    imp::read(Kind::Illustrator)
}

/// Puts artwork on the clipboard as Illustrator does: its own data (`native`) and a PDF for every
/// other program, unless something was copied since its number was `at`. The new number.
pub fn put_artwork(native: Vec<u8>, pdf: Vec<u8>, at: Option<u64>) -> Option<u64> {
    let _alone = alone();
    if imp::sequence() != at {
        return None;
    }
    let kinds = [(ILLUSTRATOR, native), (PDF, pdf)];
    let item = kinds.map(|(kind, data)| (kind.to_owned(), data)).to_vec();
    imp::replace(&[item]).then(imp::sequence)?
}

/// What Illustrator itself calls the two on the clipboard. The number is the format's, the same
/// since Illustrator CS4.
#[cfg(windows)]
const ILLUSTRATOR: &str = "Adobe Illustrator PGF 14.0";
#[cfg(windows)]
const PDF: &str = "Portable Document Format";
#[cfg(not(windows))]
const ILLUSTRATOR: &str = "com.adobe.illustrator.pgf.14.0";
#[cfg(not(windows))]
const PDF: &str = "com.adobe.pdf";

/// The plain text on the clipboard.
pub fn text() -> Option<String> {
    let data = {
        let _alone = alone();
        imp::read(Kind::Text)?
    };
    // Windows has UTF-16 up to a zero.
    let text = if cfg!(windows) {
        let units = data.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c));
        String::from_utf16_lossy(&units.take_while(|u| *u != 0).collect::<Vec<_>>())
    } else {
        String::from_utf8_lossy(&data).into_owned()
    };
    Some(text).filter(|t| !t.is_empty())
}

/// What can be read.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Pdf,
    Illustrator,
    Text,
}

/// Everything on the clipboard, to put it back later: what another program had to copy for
/// BAE is not to cost the user what they had copied.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// The items, each its data by kind. Windows has one item.
    items: Vec<Vec<(String, Vec<u8>)>>,
}

const SAVED: &[u8; 8] = b"BAECLIP1";

/// Whether a kind is worth saving beside the others.
#[cfg(any(target_os = "macos", windows, test))]
fn worth(kind: &str, all: &[String]) -> bool {
    let own = |k: &str| {
        k.starts_with("com.adobe.illustrator.pgf") || k.starts_with("Adobe Illustrator PGF")
    };
    let text = matches!(kind, "public.utf8-plain-text" | "#13");
    own(kind) || text || !all.iter().any(|k| own(k))
}

impl Saved {
    /// What is on the clipboard now. Asks the program that copied it for every kind, but
    /// Illustrator only for its own data and the text: it can paste from these, and makes the
    /// others when asked for them, which takes up to minutes.
    pub fn take() -> Self {
        let _alone = alone();
        Self { items: imp::all() }
    }

    pub fn is_empty(&self) -> bool {
        self.items.iter().all(Vec::is_empty)
    }

    /// Whether the program that copied it asks others not to keep it (password managers).
    pub fn is_secret(&self) -> bool {
        const MARKS: [&str; 4] = [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "ExcludeClipboardContentFromMonitorProcessing",
            "Clipboard Viewer Ignore",
        ];
        let kinds = self.items.iter().flatten();
        kinds.into_iter().any(|(kind, _)| MARKS.contains(&&**kind))
    }

    /// Puts it back in place of what is there. False: another program keeps the clipboard.
    pub fn put_back(&self) -> bool {
        let _alone = alone();
        imp::replace(&self.items)
    }

    /// For a file, should BAE end before it is put back.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = SAVED.to_vec();
        let number = |out: &mut Vec<u8>, n: usize| out.extend((n as u64).to_le_bytes());
        number(&mut out, self.items.len());
        for item in &self.items {
            number(&mut out, item.len());
            for (kind, data) in item {
                number(&mut out, kind.len());
                out.extend(kind.as_bytes());
                number(&mut out, data.len());
                out.extend(data);
            }
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        struct Reader<'a>(&'a [u8]);
        impl<'a> Reader<'a> {
            fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
                let (now, later) = self.0.split_at_checked(n)?;
                self.0 = later;
                Some(now)
            }
            fn number(&mut self) -> Option<usize> {
                let n = u64::from_le_bytes(self.bytes(8)?.try_into().ok()?);
                usize::try_from(n).ok()
            }
            fn data(&mut self) -> Option<Vec<u8>> {
                let n = self.number()?;
                Some(self.bytes(n)?.to_vec())
            }
        }
        let mut r = Reader(bytes.strip_prefix(SAVED)?);
        let mut items = Vec::new();
        for _ in 0..r.number()? {
            let mut item = Vec::new();
            for _ in 0..r.number()? {
                item.push((String::from_utf8(r.data()?).ok()?, r.data()?));
            }
            items.push(item);
        }
        Some(Self { items })
    }
}

/// Through Pasteboard Manager. `NSPasteboard` is one object for the whole program, and the system
/// uses it on the main thread whenever it likes: BAE ended when another thread did meanwhile.
/// (Pasteboard Manager is not for two threads either; [`super::ONE`] sees to that.)
#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::{Mutex, PoisonError};

    use objc2::rc::{Retained, autoreleasepool};
    use objc2_foundation::{NSArray, NSData, NSString, ns_string};

    use super::{Access, Kind};

    type Status = i32;
    /// `PasteboardSynchronize`: somebody changed it since the last time.
    const MODIFIED: u32 = 1;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn PasteboardCreate(name: *const NSString, out: *mut *mut c_void) -> Status;
        fn PasteboardSynchronize(board: *mut c_void) -> u32;
        fn PasteboardClear(board: *mut c_void) -> Status;
        fn PasteboardGetItemCount(board: *mut c_void, out: *mut usize) -> Status;
        fn PasteboardGetItemIdentifier(
            board: *mut c_void,
            index: isize,
            out: *mut *mut c_void,
        ) -> Status;
        fn PasteboardCopyItemFlavors(
            board: *mut c_void,
            item: *mut c_void,
            out: *mut *mut NSArray<NSString>,
        ) -> Status;
        fn PasteboardCopyItemFlavorData(
            board: *mut c_void,
            item: *mut c_void,
            kind: *const NSString,
            out: *mut *mut NSData,
        ) -> Status;
        fn PasteboardPutItemFlavor(
            board: *mut c_void,
            item: *mut c_void,
            kind: *const NSString,
            data: *const NSData,
            flags: u32,
        ) -> Status;
        fn CFRelease(object: *const c_void);
    }

    /// The user's clipboard, for one thread at a time.
    struct Board(*mut c_void);

    // SAFETY: it is used through `&mut`; nothing in it belongs to a thread.
    unsafe impl Send for Board {}

    impl Drop for Board {
        fn drop(&mut self) {
            // SAFETY: made by `PasteboardCreate`, released once.
            unsafe { CFRelease(self.0) };
        }
    }

    impl Board {
        fn new() -> Option<Board> {
            let mut board = null_mut();
            let name = NSString::from_str(super::name());
            // SAFETY: a string is a `CFString`; `board` is written on success.
            let status = unsafe { PasteboardCreate(&*name, &mut board) };
            (status == 0 && !board.is_null()).then_some(Board(board))
        }

        /// Takes notice of what others copied; whether anybody did since the last time.
        fn look(&mut self) -> bool {
            // SAFETY: a board of ours.
            unsafe { PasteboardSynchronize(self.0) & MODIFIED != 0 }
        }

        fn items(&mut self) -> Vec<*mut c_void> {
            let mut count = 0;
            // SAFETY: as above; the items are numbered from 1.
            unsafe {
                if PasteboardGetItemCount(self.0, &mut count) != 0 {
                    return Vec::new();
                }
                let item = |i: usize| {
                    let mut item = null_mut();
                    let status = PasteboardGetItemIdentifier(self.0, i as isize, &mut item);
                    (status == 0).then_some(item)
                };
                (1..=count).filter_map(item).collect()
            }
        }

        fn kinds(&mut self, item: *mut c_void) -> Vec<Retained<NSString>> {
            let mut kinds = null_mut();
            // SAFETY: `item` is of this board since it was last looked at; the array is ours
            // to release.
            let kinds = unsafe {
                match PasteboardCopyItemFlavors(self.0, item, &mut kinds) {
                    0 => Retained::from_raw(kinds),
                    _ => None,
                }
            };
            kinds.map_or(Vec::new(), |k| k.to_vec())
        }

        /// The program that copied it makes it now, if it has not yet.
        fn data(&mut self, item: *mut c_void, kind: &NSString) -> Option<Vec<u8>> {
            let mut data = null_mut();
            // SAFETY: as above.
            let data = unsafe {
                match PasteboardCopyItemFlavorData(self.0, item, kind, &mut data) {
                    0 => Retained::from_raw(data),
                    _ => None,
                }
            };
            data.map(|d| d.to_vec())
        }
    }

    pub fn all() -> Vec<Vec<(String, Vec<u8>)>> {
        autoreleasepool(|_| {
            let Some(mut board) = Board::new() else {
                return Vec::new();
            };
            board.look();
            let mut out = Vec::new();
            for item in board.items() {
                let kinds = board.kinds(item);
                let names: Vec<String> = kinds.iter().map(|k| k.to_string()).collect();
                let mut data = Vec::new();
                for (kind, name) in kinds.iter().zip(&names) {
                    if super::worth(name, &names) {
                        data.extend(board.data(item, kind).map(|d| (name.clone(), d)));
                    }
                }
                out.push(data);
            }
            out
        })
    }

    pub fn replace(items: &[Vec<(String, Vec<u8>)>]) -> bool {
        autoreleasepool(|_| {
            let Some(mut board) = Board::new() else {
                return false;
            };
            // SAFETY: a board of ours.
            if unsafe { PasteboardClear(board.0) } != 0 {
                return false;
            }
            board.look();
            let mut done = true;
            for (i, data) in items.iter().enumerate() {
                // An item's identifier is any number but 0.
                let item = std::ptr::without_provenance_mut(i + 1);
                for (kind, data) in data {
                    let (kind, data) = (NSString::from_str(kind), NSData::with_bytes(data));
                    // SAFETY: the board keeps what it needs of both.
                    done &=
                        unsafe { PasteboardPutItemFlavor(board.0, item, &*kind, &*data, 0) } == 0;
                }
            }
            done
        })
    }

    /// The board that is only looked at, and how often it had changed.
    fn watched<T>(f: impl FnOnce(&mut Board, u64) -> T) -> Option<T> {
        static WATCHED: Mutex<Option<(Board, u64)>> = Mutex::new(None);
        autoreleasepool(|_| {
            let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
            if watched.is_none() {
                *watched = Board::new().map(|b| (b, 0));
            }
            let (board, changes) = watched.as_mut()?;
            if board.look() {
                *changes += 1;
            }
            Some(f(board, *changes))
        })
    }

    pub fn access() -> Access {
        use objc2::runtime::NSObjectProtocol as _;
        use objc2_app_kit::{NSPasteboard, NSPasteboardAccessBehavior as Behavior};
        if objc2::MainThreadMarker::new().is_none() {
            return Access::Free;
        }
        let clipboard = NSPasteboard::generalPasteboard();
        // (Since macOS 15.4.)
        if !clipboard.respondsToSelector(objc2::sel!(accessBehavior)) {
            return Access::Free;
        }
        match clipboard.accessBehavior() {
            Behavior::AlwaysAllow => Access::Free,
            Behavior::AlwaysDeny => Access::Denied,
            _ => Access::Asks,
        }
    }

    pub fn interrupted() -> bool {
        false
    }

    pub fn holder() -> Option<String> {
        None
    }

    pub fn copied_in_illustrator() -> bool {
        false
    }

    pub fn is_in_front() -> bool {
        false
    }

    pub fn illustrator_ahead() -> Option<(u64, Vec<u8>)> {
        None
    }

    pub fn sequence() -> Option<u64> {
        watched(|_, changes| changes)
    }

    pub fn has_artwork() -> bool {
        let artwork = |board: &mut Board, _| {
            let items = board.items();
            let mut kinds = items.into_iter().flat_map(|i| board.kinds(i));
            kinds.any(|k| k.isEqualToString(ns_string!("com.adobe.pdf")))
        };
        watched(artwork).unwrap_or(false)
    }

    pub fn read(kind: Kind) -> Option<Vec<u8>> {
        let wanted = |k: &str| match kind {
            Kind::Pdf => k == "com.adobe.pdf",
            // (`….pgf.14.0`: the number is the format's, the same since Illustrator CS4.)
            Kind::Illustrator => k.starts_with("com.adobe.illustrator.pgf"),
            Kind::Text => k == "public.utf8-plain-text",
        };
        autoreleasepool(|_| {
            // One of its own: it may wait long for the program that copied.
            let mut board = Board::new()?;
            board.look();
            board.items().into_iter().find_map(|item| {
                let kinds = board.kinds(item);
                let kind = kinds.iter().find(|k| wanted(&k.to_string()))?;
                board.data(item, kind)
            })
        })
    }
}

#[cfg(windows)]
mod imp {
    use super::{Access, Kind};
    use std::ptr::{null, null_mut, slice_from_raw_parts};

    use windows_sys::Win32::Foundation::{CloseHandle, GlobalFree, HWND};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, CountClipboardFormats, EmptyClipboard, EnumClipboardFormats,
        GetClipboardData, GetClipboardFormatNameW, GetClipboardOwner, GetClipboardSequenceNumber,
        GetOpenClipboardWindow, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowThreadProcessId, HWND_MESSAGE,
    };

    pub fn access() -> Access {
        Access::Free
    }

    pub fn sequence() -> Option<u64> {
        // SAFETY: takes nothing and only reads a number.
        Some(u64::from(unsafe { GetClipboardSequenceNumber() }))
    }

    /// The name of the program `window` is of.
    fn program(window: HWND) -> Option<String> {
        let mut process = 0;
        let mut name = [0_u16; 1024];
        let mut length = name.len() as u32;
        // SAFETY: a window that is gone gives no process; the handle is closed, and `name` is as
        // long as said.
        unsafe {
            GetWindowThreadProcessId(window, &mut process);
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
            if process == 0 || process == std::process::id() || handle.is_null() {
                return None;
            }
            let done = QueryFullProcessImageNameW(handle, 0, name.as_mut_ptr(), &mut length);
            CloseHandle(handle);
            if done == 0 {
                return None;
            }
        }
        let path = String::from_utf16_lossy(&name[..length as usize]);
        let file = std::path::Path::new(&path).file_stem()?;
        Some(file.to_string_lossy().into_owned())
    }

    const ILLUSTRATOR: &str = "Illustrator";

    pub fn interrupted() -> bool {
        // SAFETY: both only read; no window owns a clipboard nobody copied to.
        let (kinds, owner) = unsafe { (CountClipboardFormats(), GetClipboardOwner()) };
        kinds == 0 && !owner.is_null() && program(owner).as_deref() == Some(ILLUSTRATOR)
    }

    pub fn holder() -> Option<String> {
        // SAFETY: only reads; null where nobody has it open, or without a window.
        let window = unsafe { GetOpenClipboardWindow() };
        (!window.is_null())
            .then(|| program(window))
            .flatten()
            .filter(|p| p != ILLUSTRATOR)
    }

    /// The number Windows gives the kind that Illustrator and Acrobat copy.
    fn pdf() -> u32 {
        let name: Vec<u16> = "Portable Document Format\0".encode_utf16().collect();
        // SAFETY: `name` ends in a NUL and lives through the call.
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    }

    /// The registered kinds on the open clipboard, with their names.
    fn kinds() -> impl Iterator<Item = (u32, String)> {
        // SAFETY: the caller has the clipboard open; 0 after the last.
        let next = |last: &u32| Some(unsafe { EnumClipboardFormats(*last) }).filter(|f| *f != 0);
        std::iter::successors(next(&0), next).map(|format| {
            let mut name = [0_u16; 128];
            // SAFETY: writes at most the length given.
            let n = unsafe { GetClipboardFormatNameW(format, name.as_mut_ptr(), 128) };
            let n = usize::try_from(n).unwrap_or(0);
            (format, String::from_utf16_lossy(&name[..n]))
        })
    }

    pub fn has_artwork() -> bool {
        // SAFETY: takes a format number only.
        unsafe { IsClipboardFormatAvailable(pdf()) != 0 }
    }

    /// The clipboard while nobody else can change it: opened for a window. Windows lets two
    /// programs that open it without one have it at once, and closes it for both when the first
    /// is done; remote desktops do that whenever something is copied.
    struct Open(HWND);

    impl Open {
        /// Another program can have it open for a moment, and several one after the other:
        /// `tries` times, 5 ms apart.
        fn new(tries: u32) -> Option<Open> {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            // SAFETY: a class of Windows itself; its name ends in a NUL and lives through the
            // call. The window is for messages only: nobody sees it.
            let window = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    null_mut(),
                    null_mut(),
                    null(),
                )
            };
            let open = (0..tries).any(|i| {
                if i > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                // SAFETY: the window is this thread's; closed on drop.
                unsafe { OpenClipboard(window) != 0 }
            });
            if !open {
                // SAFETY: made above.
                unsafe { DestroyWindow(window) };
            }
            open.then_some(Open(window))
        }

        fn read(&self, format: u32) -> Option<Vec<u8>> {
            // SAFETY: the clipboard is open; its data belongs to it and stays valid while it is
            // locked and the clipboard open. `GlobalSize` bytes are readable from the lock.
            unsafe {
                let data = GetClipboardData(format);
                if data.is_null() {
                    return None;
                }
                let bytes = GlobalLock(data).cast::<u8>();
                if bytes.is_null() {
                    return None;
                }
                let out = (*slice_from_raw_parts(bytes, GlobalSize(data))).to_vec();
                GlobalUnlock(data);
                Some(out)
            }
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: opened and made in `new`, on this thread.
            unsafe {
                CloseClipboard();
                DestroyWindow(self.0);
            }
        }
    }

    /// Kinds that are handles of drawings, not memory. Windows makes the first four of what it
    /// has as memory (a bitmap of a DIB).
    fn is_drawing(format: u32) -> bool {
        matches!(format, 2 | 3 | 9 | 14 | 0x80..=0x8F | 0x200..=0x3FF)
    }

    /// `work` on the open clipboard, again where it says `None`: Illustrator can refuse what it
    /// has only just copied.
    fn with<T>(tries: u32, mut work: impl FnMut(&Open) -> Option<T>) -> Option<T> {
        for _ in 0..100 {
            let open = Open::new(tries)?;
            if let Some(done) = work(&open) {
                return Some(done);
            }
            drop(open);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        None
    }

    pub fn all() -> Vec<Vec<(String, Vec<u8>)>> {
        // A kind of Windows itself has a number, a program's a name.
        let named = |(format, name): (u32, String)| match name.is_empty() {
            true => (format, format!("#{format}")),
            false => (format, name),
        };
        let saved = with(400, |open| {
            let there: Vec<_> = kinds().collect();
            // SAFETY: only reads a number.
            if there.is_empty() && unsafe { CountClipboardFormats() } > 0 {
                return None;
            }
            let kinds = there.into_iter().filter(|(f, _)| !is_drawing(*f));
            let kinds: Vec<_> = kinds.map(named).collect();
            let names: Vec<String> = kinds.iter().map(|(_, name)| name.clone()).collect();
            let worth: Vec<_> = (kinds.into_iter())
                .filter(|(_, n)| super::worth(n, &names))
                .collect();
            let wanted = worth.len();
            let data = worth
                .into_iter()
                .filter_map(|(format, name)| Some((name, open.read(format)?)));
            let data: Vec<_> = data.collect();
            (wanted == 0 || !data.is_empty()).then_some(data)
        });
        saved.into_iter().collect()
    }

    pub fn replace(items: &[Vec<(String, Vec<u8>)>]) -> bool {
        let put = with(20, |_| {
            // SAFETY: the clipboard is open.
            if unsafe { EmptyClipboard() } == 0 {
                return None;
            }
            let put = items.iter().flatten().filter(|(name, data)| {
                let format = match name.strip_prefix('#').and_then(|n| n.parse().ok()) {
                    Some(number) => number,
                    None => {
                        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
                        // SAFETY: `name` ends in a NUL and lives through the call.
                        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
                    }
                };
                // SAFETY: the memory is as long as `data`, filled while locked, then the
                // clipboard's, or freed where that does not take it.
                unsafe {
                    let memory = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1));
                    let bytes = GlobalLock(memory).cast::<u8>();
                    if bytes.is_null() {
                        return false;
                    }
                    bytes.copy_from_nonoverlapping(data.as_ptr(), data.len());
                    GlobalUnlock(memory);
                    let taken = !SetClipboardData(format, memory).is_null();
                    if !taken {
                        GlobalFree(memory);
                    }
                    taken
                }
            });
            (put.count() > 0 || items.iter().all(Vec::is_empty)).then_some(())
        });
        put.is_some()
    }

    /// `kind` on the open clipboard. The outer `None`: not yet.
    fn read_open(open: &Open, kind: Kind) -> Option<Option<Vec<u8>>> {
        let there: Vec<_> = kinds().collect();
        // SAFETY: only reads a number.
        if there.is_empty() && unsafe { CountClipboardFormats() } > 0 {
            return None;
        }
        let is_it = |(format, name): &(u32, String)| match kind {
            Kind::Pdf => *format == pdf(),
            // `CF_UNICODETEXT`.
            Kind::Text => *format == 13,
            // (`Adobe Illustrator PGF 14.0`.)
            Kind::Illustrator => name.starts_with("Adobe Illustrator PGF"),
        };
        match there.iter().find(|k| is_it(k)) {
            Some((format, _)) => open.read(*format).map(Some),
            None => Some(None),
        }
    }

    pub fn read(kind: Kind) -> Option<Vec<u8>> {
        // (Seconds where a program has Illustrator make every kind for it.)
        with(2000, |open| read_open(open, kind)).flatten()
    }

    pub fn copied_in_illustrator() -> bool {
        // SAFETY: only reads; null where no window owns it.
        let owner = unsafe { GetClipboardOwner() };
        !owner.is_null() && program(owner).as_deref() == Some(ILLUSTRATOR)
    }

    pub fn is_in_front() -> bool {
        let mut process = 0;
        // SAFETY: only reads; no window, no process.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
        process == std::process::id()
    }

    pub fn illustrator_ahead() -> Option<(u64, Vec<u8>)> {
        let read = with(20, |open| {
            let data = read_open(open, Kind::Illustrator)?;
            // (Nobody can copy anything until it is closed.)
            Some(data.and_then(|d| Some((sequence()?, d))))
        });
        read.flatten()
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    pub fn access() -> super::Access {
        super::Access::Free
    }

    pub fn interrupted() -> bool {
        false
    }
    pub fn holder() -> Option<String> {
        None
    }

    pub fn copied_in_illustrator() -> bool {
        false
    }

    pub fn is_in_front() -> bool {
        false
    }

    pub fn illustrator_ahead() -> Option<(u64, Vec<u8>)> {
        None
    }
    pub fn sequence() -> Option<u64> {
        None
    }
    pub fn has_artwork() -> bool {
        false
    }
    pub fn read(_: super::Kind) -> Option<Vec<u8>> {
        None
    }
    pub fn all() -> Vec<Vec<(String, Vec<u8>)>> {
        Vec::new()
    }
    pub fn replace(_: &[Vec<(String, Vec<u8>)>]) -> bool {
        false
    }
}

/// Whether a test may change the clipboard. (Not the user's: on macOS tests have one of their own.)
#[cfg(test)]
fn may_change() -> bool {
    // (A new one forgets what is put on it until somebody looks at it.)
    let _ = sequence();
    cfg!(target_os = "macos") || cfg!(windows) && std::env::var_os("CI").is_some()
}

/// The tests that use the clipboard take turns.
#[cfg(test)]
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod saved_tests {
    use super::*;

    #[test]
    fn what_was_saved_is_read_from_its_file() {
        let saved = Saved {
            items: vec![
                vec![
                    ("public.text".into(), b"Hi".to_vec()),
                    ("#8".into(), vec![]),
                ],
                vec![],
            ],
        };
        let bytes = saved.to_bytes();
        assert_eq!(Saved::from_bytes(&bytes), Some(saved));
        for end in 0..bytes.len() {
            assert_eq!(Saved::from_bytes(&bytes[..end]), None);
        }
        assert_eq!(Saved::from_bytes(b"something else"), None);
    }

    /// What ended BAE before: one thread reads while the interface looks, and something is
    /// copied.
    #[test]
    fn threads_do_not_get_in_each_others_way() {
        use std::time::{Duration, Instant};
        if !may_change() {
            return;
        }
        let _turn = TURN.lock();
        let end = Instant::now() + Duration::from_secs(3);
        let copied = |n: usize| {
            let kind = |i: usize| (format!("org.bae.kind{i}"), vec![1; 500]);
            Saved {
                items: vec![(0..1 + n % 7).map(kind).collect()],
            }
        };
        let count = |f: fn() -> bool| {
            let going = |_: &usize| Instant::now() < end;
            move || (0..).take_while(going).filter(|_| f()).count()
        };
        let [looks, reads] = std::thread::scope(|scope| {
            scope.spawn(|| {
                let going = |_: &usize| Instant::now() < end;
                (0..).take_while(going).for_each(|n| {
                    copied(n).put_back();
                });
            });
            scope.spawn(count(|| illustrator().is_some() || pdf().is_some()));
            let looks = scope.spawn(count(|| glance().0.is_some()));
            let reads = scope.spawn(count(|| !Saved::take().is_empty()));
            [looks, reads].map(|t| t.join().unwrap())
        });
        assert!(looks > 0 && reads > 0, "{looks} looks, {reads} reads");
    }

    #[test]
    fn illustrator_is_not_asked_for_what_takes_long() {
        let all = |kinds: &[&str]| kinds.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>();
        let saved = |kinds: &[&str]| {
            let all = all(kinds);
            let kinds = all.iter().filter(|k| worth(k, &all));
            kinds.cloned().collect::<Vec<_>>()
        };
        let mac = ["com.adobe.pdf", "public.png", "public.utf8-plain-text"];
        assert_eq!(saved(&mac), mac);
        let own = "com.adobe.illustrator.pgf.14.0";
        assert_eq!(saved(&[&mac[..], &[own]].concat()), [mac[2], own]);
        let windows = ["#13", "#14", "Adobe Illustrator PGF 14.0", "PNG"];
        assert_eq!(saved(&windows), ["#13", "Adobe Illustrator PGF 14.0"]);
    }

    /// Under the names Illustrator looks for, and only where nobody copied anything meanwhile.
    #[test]
    fn artwork_is_put_where_illustrator_finds_it() {
        if !may_change() {
            return;
        }
        let _turn = TURN.lock();
        let (native, page) = (b"%!PS-Adobe-3.0 \0\xff".to_vec(), b"%PDF-1.6 x".to_vec());
        let before = sequence();
        let at = put_artwork(native.clone(), page.clone(), before);
        assert!(at.is_some() && at != before, "{before:?} {at:?}");
        assert_eq!(sequence(), at);
        assert!(has_artwork());
        assert_eq!(illustrator(), Some(native));
        assert_eq!(pdf(), Some(page));
        // (The number is an old one now.)
        assert_eq!(put_artwork(b"%!PS".to_vec(), Vec::new(), before), None);
        assert_eq!(sequence(), at);
    }

    #[test]
    fn what_was_copied_is_put_back() {
        if !may_change() {
            return;
        }
        let _turn = TURN.lock();
        let text = if cfg!(windows) {
            ("#13".into(), b"H\0i\0\0\0".to_vec())
        } else {
            ("public.utf8-plain-text".into(), b"Hi".to_vec())
        };
        let own = ("org.bae.test".to_owned(), b"\x00\x01\x02".to_vec());
        let before = Saved {
            items: vec![vec![text, own.clone()]],
        };
        assert!(before.put_back());
        let saved = Saved::take();
        assert!(saved.items[0].contains(&own), "{saved:?}");
        let other = Saved {
            items: vec![vec![("org.bae.other".into(), b"x".to_vec())]],
        };
        assert!(other.put_back());
        assert!(!Saved::take().items[0].contains(&own));
        assert!(saved.put_back());
        assert_eq!(Saved::take(), saved);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::ptr::null_mut;

    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    use super::*;

    /// Puts `data` on the clipboard as Illustrator does.
    fn copy(data: &[u8]) {
        let _alone = alone();
        let name: Vec<u16> = "Portable Document Format\0".encode_utf16().collect();
        // SAFETY: the memory is `data.len()` bytes, filled while locked, then the clipboard's.
        unsafe {
            assert_ne!(OpenClipboard(null_mut()), 0);
            assert_ne!(EmptyClipboard(), 0);
            let memory = GlobalAlloc(GMEM_MOVEABLE, data.len());
            GlobalLock(memory)
                .cast::<u8>()
                .copy_from_nonoverlapping(data.as_ptr(), data.len());
            GlobalUnlock(memory);
            assert!(!SetClipboardData(RegisterClipboardFormatW(name.as_ptr()), memory).is_null());
            CloseClipboard();
        }
    }

    /// Only where nobody is at work: it replaces what the user copied.
    #[test]
    fn a_copied_pdf_is_read_back() {
        if !may_change() {
            return;
        }
        let _turn = TURN.lock();
        let before = sequence();
        copy(b"%PDF-1.6 artwork");
        assert_ne!(sequence(), before);
        assert!(has_artwork());
        assert!(pdf().unwrap().starts_with(b"%PDF-1.6 artwork"));
        assert_eq!(illustrator(), None);
        copy(b"no PDF at all");
        assert_eq!(pdf(), None);
    }
}
