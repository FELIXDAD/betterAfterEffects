//! What BAE and its helper processes (plug-in runners) share: control
//! messages as length-prefixed JSON over the child's stdin/stdout, and frames
//! in shared memory both map ([`shm`]).

use std::fs::File;
use std::io::{self, Read, Write};

use serde::Serialize;

pub mod shm;

/// Largest control message accepted (pixels never go through the channel).
pub const MAX_MESSAGE: usize = 64 << 20;

/// Writes `value` as one message.
pub fn write_message(w: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    w.write_all(&(bytes.len() as u32).to_le_bytes())?;
    w.write_all(&bytes)?;
    w.flush()
}

/// Reads one message.
pub fn read_message(r: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message too large",
        ));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

/// In a helper process: the protocol output, the original stdout, after
/// stdout itself was pointed at stderr (so `printf` in a plug-in cannot
/// corrupt the channel).
pub fn protocol_output() -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::fd::FromRawFd;
        // SAFETY: plain descriptor calls; the duplicate is owned by the File.
        unsafe {
            let fd = libc::dup(1);
            if fd < 0 || libc::dup2(2, 1) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(File::from_raw_fd(fd))
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::System::Console::{
            GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
        };
        // SAFETY: plain Win32 calls; the stdout handle is owned by the File.
        unsafe {
            let out = GetStdHandle(STD_OUTPUT_HANDLE);
            let err = GetStdHandle(STD_ERROR_HANDLE);
            if out.is_null() || SetStdHandle(STD_OUTPUT_HANDLE, err) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(File::from_raw_handle(out.cast()))
        }
    }
}
