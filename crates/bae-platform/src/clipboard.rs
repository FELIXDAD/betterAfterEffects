//! Vector artwork on the system clipboard: the PDF that Illustrator and other vector
//! programs copy. Text and pictures are read through `arboard` where they are pasted.

/// A number that changes whenever any program copies something. `None`: the system has none.
pub fn sequence() -> Option<u64> {
    imp::sequence()
}

/// Whether artwork is on the clipboard; asks for its kinds only, not for the data.
pub fn has_artwork() -> bool {
    imp::has_artwork()
}

/// The artwork on the clipboard, a PDF.
pub fn artwork() -> Option<Vec<u8>> {
    imp::artwork().filter(|d| d[..d.len().min(1024)].windows(5).any(|w| w == b"%PDF-"))
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::{NSArray, ns_string};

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

    pub fn artwork() -> Option<Vec<u8>> {
        let data = NSPasteboard::generalPasteboard().dataForType(ns_string!("com.adobe.pdf"))?;
        Some(data.to_vec())
    }
}

#[cfg(windows)]
mod imp {
    use std::ptr::{null_mut, slice_from_raw_parts};

    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
        OpenClipboard, RegisterClipboardFormatW,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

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

    pub fn has_artwork() -> bool {
        // SAFETY: takes a format number only.
        unsafe { IsClipboardFormatAvailable(pdf()) != 0 }
    }

    pub fn artwork() -> Option<Vec<u8>> {
        // Another program can hold the clipboard for a moment.
        let open = (0..10).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            // SAFETY: no window owns the clipboard; closed below.
            unsafe { OpenClipboard(null_mut()) != 0 }
        });
        if !open {
            return None;
        }
        // SAFETY: the clipboard is open; its data belongs to it and stays valid while it is
        // locked and the clipboard open. `GlobalSize` bytes are readable from the lock.
        unsafe {
            let data = GetClipboardData(pdf());
            let mut out = None;
            if !data.is_null() {
                let bytes = GlobalLock(data).cast::<u8>();
                if !bytes.is_null() {
                    out = Some((*slice_from_raw_parts(bytes, GlobalSize(data))).to_vec());
                    GlobalUnlock(data);
                }
            }
            CloseClipboard();
            out
        }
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
    pub fn artwork() -> Option<Vec<u8>> {
        None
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
        let before = sequence();
        copy(b"%PDF-1.6 artwork");
        assert_ne!(sequence(), before);
        assert!(has_artwork());
        let read = artwork().unwrap();
        assert!(read.starts_with(b"%PDF-1.6 artwork"));
        copy(b"no PDF at all");
        assert_eq!(artwork(), None);
    }
}
