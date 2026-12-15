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
        use std::os::windows::io::AsHandle;
        // Save the pipe before _dup2 closes descriptor 1. The Windows CRT
        // updates the Win32 handle too; SetStdHandle alone leaves printf
        // writing into the protocol pipe (Deep Glow 2's OpenGL diagnostics).
        let pipe = io::stdout().as_handle().try_clone_to_owned()?;
        // SAFETY: redirect the helper's standard descriptors before loading plug-ins.
        if unsafe { libc::dup2(2, 1) } != 0 {
            return Err(io::Error::other("cannot redirect plug-in stdout to stderr"));
        }
        Ok(File::from(pipe))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn plugin_output_stays_off_the_protocol_pipe() {
        // Redirect only in the child. The test harness shares stdout across tests.
        const CHILD: &str = "BAE_IPC_STDOUT_TEST";
        if std::env::var_os(CHILD).is_some() {
            let mut pipe = protocol_output().unwrap();
            // SAFETY: a static C string, then a flush of the CRT output streams.
            unsafe {
                assert!(libc::puts(c"CRT diagnostic".as_ptr()) >= 0);
                assert_eq!(libc::fflush(std::ptr::null_mut()), 0);
            }
            writeln!(io::stdout().lock(), "Rust diagnostic").unwrap();
            write_message(&mut pipe, &"Rendered").unwrap();
            return;
        }
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::plugin_output_stays_off_the_protocol_pipe",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let logs = String::from_utf8_lossy(&child.stderr);
        assert!(child.status.success(), "{logs}");
        let pipe = String::from_utf8_lossy(&child.stdout);
        assert!(!pipe.contains("diagnostic"), "{pipe}");
        assert!(
            logs.contains("CRT diagnostic") && logs.contains("Rust diagnostic"),
            "{logs}"
        );
        assert!(pipe.contains("\"Rendered\""), "{pipe}");
    }
}
