//! Physical memory exposed by the OS, in bytes.

/// Total usable physical memory of this machine.
pub fn total_bytes() -> Option<u64> {
    static TOTAL: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *TOTAL.get_or_init(platform::total_bytes)
}

pub use platform::{available_bytes, resident_bytes};

#[cfg(windows)]
mod platform {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetCurrentProcess,
    };

    pub(super) fn total_bytes() -> Option<u64> {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: status is writable and carries its own size as the API requires.
        (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status.ullTotalPhys)
    }

    /// Memory the system can still give out now: the smaller of the free
    /// physical memory and what is left of the commit limit (another
    /// program's commitments use it up even while RAM looks free).
    pub fn available_bytes() -> Option<u64> {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: status is writable and carries its own size as the API requires.
        (unsafe { GlobalMemoryStatusEx(&mut status) } != 0)
            .then(|| status.ullAvailPhys.min(status.ullAvailPageFile))
    }

    /// Current resident working set of the BAE process.
    pub fn resident_bytes() -> Option<u64> {
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let mut usage = PROCESS_MEMORY_COUNTERS {
            cb: size,
            ..Default::default()
        };
        // SAFETY: the pseudo-handle denotes this process and usage has size bytes.
        (unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut usage, size) } != 0)
            .then_some(usage.WorkingSetSize as u64)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::mem::MaybeUninit;
    pub(super) fn total_bytes() -> Option<u64> {
        let mut bytes = 0_u64;
        let mut size = size_of::<u64>();
        // SAFETY: hw.memsize returns a u64 and both output pointers are valid.
        let result = unsafe {
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut bytes).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (result == 0 && size == size_of::<u64>()).then_some(bytes)
    }

    /// Memory the system can give out without swapping: free pages plus the
    /// ones it reclaims first (inactive, purgeable, speculative).
    pub fn available_bytes() -> Option<u64> {
        let mut stats = MaybeUninit::<libc::vm_statistics64>::uninit();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        // SAFETY: the flavor, buffer type and count agree; the host port of
        // this task needs no release. libc points to the mach2 crate for
        // mach_host_self, which is the same call.
        #[allow(deprecated)]
        let result = unsafe {
            libc::host_statistics64(
                libc::mach_host_self(),
                libc::HOST_VM_INFO64,
                stats.as_mut_ptr().cast(),
                &mut count,
            )
        };
        if result != libc::KERN_SUCCESS {
            return None;
        }
        // SAFETY: host_statistics64 filled the structure.
        let stats = unsafe { stats.assume_init() };
        // SAFETY: vm_page_size is set by the system before main.
        let page = unsafe { libc::vm_page_size } as u64;
        let pages = u64::from(stats.free_count)
            + u64::from(stats.inactive_count)
            + u64::from(stats.purgeable_count)
            + u64::from(stats.speculative_count);
        Some(pages * page)
    }

    /// Current resident working set of the BAE process.
    pub fn resident_bytes() -> Option<u64> {
        let mut info = MaybeUninit::<libc::proc_taskinfo>::uninit();
        let size = size_of::<libc::proc_taskinfo>() as libc::c_int;
        // SAFETY: the flavor, buffer type and byte count agree.
        let result = unsafe {
            libc::proc_pidinfo(
                libc::getpid(),
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if result != size {
            return None;
        }
        // SAFETY: proc_pidinfo returned the full byte count.
        Some(unsafe { info.assume_init() }.pti_resident_size)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    fn proc_bytes(file: &str, key: &str) -> Option<u64> {
        std::fs::read_to_string(file)
            .ok()?
            .lines()
            .find_map(|line| {
                line.strip_prefix(key)?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()?
                    .checked_mul(1024)
            })
    }

    pub(super) fn total_bytes() -> Option<u64> {
        proc_bytes("/proc/meminfo", "MemTotal:")
    }

    /// The kernel's estimate of memory available without swapping.
    pub fn available_bytes() -> Option<u64> {
        proc_bytes("/proc/meminfo", "MemAvailable:")
    }
    /// Current resident working set of the BAE process.
    pub fn resident_bytes() -> Option<u64> {
        proc_bytes("/proc/self/status", "VmRSS:")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn available_memory_is_some_of_the_installed_memory() {
        let total = super::total_bytes().unwrap();
        let available = super::available_bytes().unwrap();
        assert!(
            available > 0 && available <= total,
            "{available} of {total}"
        );
    }
}
