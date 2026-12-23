//! Vector artwork on the system clipboard: the PDF that Illustrator and other vector
//! programs copy. Text and pictures are read through `arboard` where they are pasted.

/// A number that changes whenever any program copies something. `None`: the system has none.
pub fn sequence() -> Option<u64> {
    imp::sequence()
}

/// The clipboard for the caller's thread alone, while it uses it through another library
/// (`arboard`, egui). Windows lets two threads of one program have it open at once, and one then
/// frees what the other reads. What is in this module sees to that itself, and is not to be
/// called meanwhile.
pub fn alone() -> Alone {
    Alone {
        #[cfg(windows)]
        _lock: imp::alone(),
    }
}

/// See [`alone`]; ends when dropped.
#[must_use]
pub struct Alone {
    #[cfg(windows)]
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Alone {
    /// Something to end on every system, so that ending it early reads the same.
    fn drop(&mut self) {}
}

/// Whether artwork is on the clipboard; asks for its kinds only, not for the data.
pub fn has_artwork() -> bool {
    imp::has_artwork()
}

/// The PDF on the clipboard. Programs make each kind of what they copied when it is asked for,
/// which takes Illustrator longer than [`illustrator`].
pub fn pdf() -> Option<Vec<u8>> {
    let head = |d: &Vec<u8>| d[..d.len().min(1024)].windows(5).any(|w| w == b"%PDF-");
    imp::read(Kind::Pdf).filter(head)
}

/// Illustrator's own data on the clipboard.
pub fn illustrator() -> Option<Vec<u8>> {
    imp::read(Kind::Illustrator)
}

/// A kind of artwork.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Pdf,
    Illustrator,
}

/// Everything on the clipboard, to put it back later: what another program had to copy for
/// BAE is not to cost the user what they had copied.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// The items, each its data by kind. Windows has one item.
    items: Vec<Vec<(String, Vec<u8>)>>,
}

const SAVED: &[u8; 8] = b"BAECLIP1";

impl Saved {
    /// What is on the clipboard now. Asks the program that copied it for every kind.
    pub fn take() -> Self {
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

#[cfg(target_os = "macos")]
mod imp {
    use super::Kind;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardWriting};
    use objc2_foundation::{NSArray, NSData, NSString, ns_string};

    pub fn all() -> Vec<Vec<(String, Vec<u8>)>> {
        let items = NSPasteboard::generalPasteboard().pasteboardItems();
        let item = |item: &NSPasteboardItem| {
            let kinds = item.types();
            let data = kinds.iter().filter_map(|kind| {
                let data = item.dataForType(&kind)?;
                Some((kind.to_string(), data.to_vec()))
            });
            data.collect()
        };
        items.into_iter().flatten().map(|i| item(&i)).collect()
    }

    pub fn replace(items: &[Vec<(String, Vec<u8>)>]) -> bool {
        let clipboard = NSPasteboard::generalPasteboard();
        clipboard.clearContents();
        let items: Vec<_> = (items.iter())
            .map(|data| {
                let item = NSPasteboardItem::new();
                for (kind, data) in data {
                    item.setData_forType(&NSData::with_bytes(data), &NSString::from_str(kind));
                }
                ProtocolObject::<dyn NSPasteboardWriting>::from_retained(item)
            })
            .collect();
        items.is_empty() || clipboard.writeObjects(&NSArray::from_retained_slice(&items))
    }

    pub fn sequence() -> Option<u64> {
        let count = NSPasteboard::generalPasteboard().changeCount();
        u64::try_from(count).ok()
    }

    pub fn has_artwork() -> bool {
        let kinds = NSArray::from_slice(&[ns_string!("com.adobe.pdf")]);
        NSPasteboard::generalPasteboard()
            .availableTypeFromArray(&kinds)
            .is_some()
    }

    pub fn read(kind: Kind) -> Option<Vec<u8>> {
        let clipboard = NSPasteboard::generalPasteboard();
        let data = match kind {
            Kind::Pdf => clipboard.dataForType(ns_string!("com.adobe.pdf")),
            // (`….pgf.14.0`: the number is the format's, the same since Illustrator CS4.)
            Kind::Illustrator => {
                let own = |kind: &str| kind.starts_with("com.adobe.illustrator.pgf");
                let kind = (clipboard.types()?.iter()).find(|kind| own(&kind.to_string()))?;
                clipboard.dataForType(&kind)
            }
        };
        data.map(|d| d.to_vec())
    }
}

#[cfg(windows)]
mod imp {
    use super::Kind;
    use std::ptr::{null_mut, slice_from_raw_parts};
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
        GetClipboardFormatNameW, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
        OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };

    pub fn sequence() -> Option<u64> {
        // SAFETY: takes nothing and only reads a number.
        Some(u64::from(unsafe { GetClipboardSequenceNumber() }))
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

    /// Windows keeps other programs out while one has the clipboard open, not the other threads
    /// of this one: one would free what another reads.
    pub(super) fn alone() -> MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        ONE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The clipboard while nobody else can change it.
    struct Open(#[allow(dead_code)] MutexGuard<'static, ()>);

    impl Open {
        fn new() -> Option<Open> {
            let alone = alone();
            // Another program can hold it for a moment.
            let open = (0..20).any(|i| {
                if i > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                // SAFETY: no window owns it; closed on drop.
                unsafe { OpenClipboard(null_mut()) != 0 }
            });
            open.then(|| Open(alone))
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
            // SAFETY: opened in `new`. (The lock is let go after this.)
            unsafe { CloseClipboard() };
        }
    }

    /// Kinds that are handles of drawings, not memory. Windows makes the first four of what it
    /// has as memory (a bitmap of a DIB).
    fn is_drawing(format: u32) -> bool {
        matches!(format, 2 | 3 | 9 | 14 | 0x80..=0x8F | 0x200..=0x3FF)
    }

    pub fn all() -> Vec<Vec<(String, Vec<u8>)>> {
        let Some(open) = Open::new() else {
            return Vec::new();
        };
        let data = kinds().filter(|(format, _)| !is_drawing(*format));
        let data = data.filter_map(|(format, name)| {
            // A kind of Windows itself has a number, a program's a name.
            let name = if name.is_empty() {
                format!("#{format}")
            } else {
                name
            };
            Some((name, open.read(format)?))
        });
        vec![data.collect()]
    }

    pub fn replace(items: &[Vec<(String, Vec<u8>)>]) -> bool {
        let Some(_open) = Open::new() else {
            return false;
        };
        // SAFETY: opened above.
        if unsafe { EmptyClipboard() } == 0 {
            return false;
        }
        for (name, data) in items.iter().flatten() {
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
                    continue;
                }
                bytes.copy_from_nonoverlapping(data.as_ptr(), data.len());
                GlobalUnlock(memory);
                if SetClipboardData(format, memory).is_null() {
                    GlobalFree(memory);
                }
            }
        }
        true
    }

    pub fn read(kind: Kind) -> Option<Vec<u8>> {
        let open = Open::new()?;
        let format = match kind {
            Kind::Pdf => pdf(),
            // (`Adobe Illustrator PGF 14.0`.)
            Kind::Illustrator => {
                kinds()
                    .find(|(_, name)| name.starts_with("Adobe Illustrator PGF"))?
                    .0
            }
        };
        open.read(format)
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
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

    /// Only where nobody is at work: it uses the clipboard.
    #[test]
    fn what_was_copied_is_put_back() {
        if std::env::var_os("CI").is_none() {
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
        let _alone = imp::alone();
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
        if std::env::var_os("CI").is_none() {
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
