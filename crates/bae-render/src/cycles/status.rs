//! One shared render worker serves all preview surfaces. Stop sending it
//! frames after a terminal device or installation error until an explicit retry.
use super::Mutex;
use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Cpu,
    Memory,
    Reinstall,
}

static NOTICE: Mutex<Option<Notice>> = Mutex::new(None);

pub fn notice() -> Option<Notice> {
    *NOTICE.lock()
}

pub fn retry() {
    *NOTICE.lock() = None;
}

pub(super) fn blocked() -> bool {
    matches!(notice(), Some(Notice::Memory | Notice::Reinstall))
}

pub(super) fn record(reason: Notice) {
    *NOTICE.lock() = Some(reason);
}

pub(super) fn started(device: &str) {
    *NOTICE.lock() = (device == "CPU").then_some(Notice::Cpu);
}

pub(super) fn handshake(line: &str) -> io::Result<&str> {
    if let Some(error) = line.strip_prefix("RIM1 ERROR ") {
        return Err(io::Error::other(error.to_owned()));
    }
    if let Some(device @ ("CPU" | "METAL" | "CUDA" | "OPTIX")) = line
        .strip_prefix("RIM1 READY ")
        .and_then(|ready| ready.strip_suffix(" 2047"))
    {
        return Ok(device);
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "incompatible Cycles component",
    ))
}

pub(super) fn failure(message: &str) -> Option<Notice> {
    let text = message.to_ascii_lowercase();
    if [
        "out of gpu memory",
        "out of memory",
        "out_of_memory",
        "memory allocation failed",
        "memory_allocation_failed",
        "bad allocation",
        "std::bad_alloc",
    ]
    .iter()
    .any(|s| text.contains(s))
    {
        Some(Notice::Memory)
    } else if text.contains("kernel")
        && ["not found", "failed to load", "missing", "could not find"]
            .iter()
            .any(|s| text.contains(s))
    {
        Some(Notice::Reinstall)
    } else {
        None
    }
}

#[cfg(any(windows, test))]
pub(super) fn check_windows_files(dir: &std::path::Path) -> io::Result<()> {
    for name in include_str!("windows-runtime.txt").lines() {
        let path = dir.join(name);
        if !path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing {name}"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_mismatched_frames_and_components_before_rendering() {
        assert_eq!(handshake("RIM1 READY CPU 2047").unwrap(), "CPU");
        assert_eq!(handshake("RIM1 READY OPTIX 2047").unwrap(), "OPTIX");
        assert_eq!(
            handshake("RIM1 ERROR device unavailable")
                .unwrap_err()
                .kind(),
            io::ErrorKind::Other
        );
        for bad in [
            "RIM1 READY CPU",
            "RIM1 READY OPTIX 511",
            "RIM2 READY CPU 2047",
            "RIM1 READY unknown 2047",
            "RIM1 READY CPU 2047 extra",
        ] {
            assert!(handshake(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn incomplete_package_is_detected_before_spawning_the_process() {
        let dir = tempfile::tempdir().unwrap();
        for name in include_str!("windows-runtime.txt").lines() {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, [1]).unwrap();
        }
        check_windows_files(dir.path()).unwrap();
        std::fs::remove_file(dir.path().join("embree4.dll")).unwrap();
        assert_eq!(
            check_windows_files(dir.path()).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn device_memory_errors_must_not_retry_on_the_cpu() {
        for message in [
            "System is out of GPU memory",
            "CUDA_ERROR_OUT_OF_MEMORY",
            "OPTIX_ERROR_MEMORY_ALLOCATION_FAILED",
        ] {
            assert_eq!(failure(message), Some(Notice::Memory));
        }
        assert_eq!(
            failure("Failed to load OptiX kernel"),
            Some(Notice::Reinstall)
        );
        assert_eq!(failure("short scene file"), None);
    }
}
