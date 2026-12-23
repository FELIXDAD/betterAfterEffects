//! Other processes this one started.

use std::process::Child;
use std::time::Duration;

/// The CPU time `child` has used so far (user and system, all its
/// threads), where the platform tells: whether a helper process is still
/// working or waits for something that will not come.
pub fn cpu_time(child: &Child) -> Option<Duration> {
    platform::cpu_time(child)
}

/// The most memory `child` ever held that the system could not give to others: on
/// macOS its footprint (what it has on the GPU too), on Windows its private bytes.
pub fn most_memory(child: &Child) -> Option<u64> {
    memory_of(child)
}

#[cfg(target_os = "macos")]
fn memory_of(child: &Child) -> Option<u64> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the flavor and the buffer agree.
    let result = unsafe {
        libc::proc_pid_rusage(
            child.id() as libc::c_int,
            libc::RUSAGE_INFO_V4,
            info.as_mut_ptr().cast(),
        )
    };
    // SAFETY: filled in.
    (result == 0).then(|| unsafe { info.assume_init() }.ri_lifetime_max_phys_footprint)
}

#[cfg(windows)]
fn memory_of(child: &Child) -> Option<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut usage = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..Default::default()
    };
    // SAFETY: the handle is the child's, open while `child` lives; the larger
    // structure begins as the smaller one and says how large it is.
    let done =
        unsafe { K32GetProcessMemoryInfo(child.as_raw_handle(), (&raw mut usage).cast(), size) };
    (done != 0).then_some(usage.PeakPagefileUsage as u64)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn memory_of(child: &Child) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{}/status", child.id())).ok()?;
    let most = status.lines().find_map(|l| l.strip_prefix("VmHWM:"))?;
    let kilobytes: u64 = most.split_whitespace().next()?.parse().ok()?;
    Some(kilobytes << 10)
}

/// Lowers the priority of `child`: it gets the processor time others leave.
pub fn lower_priority(child: &Child) {
    #[cfg(unix)]
    // SAFETY: changes the priority of the child only; if that is refused it
    // keeps the one it has.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, child.id(), 10);
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, SetPriorityClass,
        };
        // SAFETY: the handle is the child's, open while `child` lives.
        unsafe { SetPriorityClass(child.as_raw_handle(), BELOW_NORMAL_PRIORITY_CLASS) };
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::mem::MaybeUninit;
    use std::process::Child;
    use std::time::Duration;

    // libc points to the mach2 crate for mach_timebase_info, which is the
    // same call.
    #[allow(deprecated)]
    pub(super) fn cpu_time(child: &Child) -> Option<Duration> {
        let mut info = MaybeUninit::<libc::proc_taskinfo>::uninit();
        let size = size_of::<libc::proc_taskinfo>() as libc::c_int;
        // SAFETY: the flavor, buffer type and byte count agree.
        let result = unsafe {
            libc::proc_pidinfo(
                child.id() as libc::c_int,
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if result != size {
            return None;
        }
        // SAFETY: proc_pidinfo filled the structure.
        let info = unsafe { info.assume_init() };
        let ticks = info.pti_total_user.saturating_add(info.pti_total_system);
        // The task's times are in Mach absolute time units (nanoseconds on
        // Intel, not on Apple silicon).
        let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: base is writable.
        if unsafe { libc::mach_timebase_info(&mut base) } != 0 || base.denom == 0 {
            return None;
        }
        let nanos = u128::from(ticks) * u128::from(base.numer) / u128::from(base.denom);
        Some(Duration::from_nanos(nanos.min(u128::from(u64::MAX)) as u64))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use std::process::Child;
    use std::time::Duration;

    pub(super) fn cpu_time(child: &Child) -> Option<Duration> {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", child.id())).ok()?;
        // The command can hold spaces and parentheses: the fields start
        // after its last ')'. utime and stime are fields 14 and 15.
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        let ticks: u64 =
            fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?;
        // SAFETY: sysconf has no preconditions.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        (hz > 0).then(|| Duration::from_secs_f64(ticks as f64 / hz as f64))
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetProcessTimes;

    pub(super) fn cpu_time(child: &Child) -> Option<Duration> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is the child's, open while `child` lives; the
        // four outputs are writable.
        let ok = unsafe {
            GetProcessTimes(
                child.as_raw_handle(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        let hundreds =
            |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        (ok != 0).then(|| Duration::from_nanos((hundreds(kernel) + hundreds(user)) * 100))
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    use std::process::Child;
    use std::time::Duration;

    pub(super) fn cpu_time(_child: &Child) -> Option<Duration> {
        None
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_childs_priority_is_lowered() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        // SAFETY: reads the priority of the child.
        let priority = || unsafe { libc::getpriority(libc::PRIO_PROCESS, child.id()) };
        let before = priority();
        lower_priority(&child);
        let after = priority();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(after > before, "{before} to {after}");
    }

    /// A process that works shows its CPU time grow; one that waits does
    /// not.
    #[test]
    fn a_working_child_uses_cpu_time_and_a_waiting_one_does_not() {
        let mut busy = std::process::Command::new("/bin/sh")
            .args(["-c", "while :; do :; done"])
            .spawn()
            .unwrap();
        let mut idle = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let (b0, i0) = (cpu_time(&busy).unwrap(), cpu_time(&idle).unwrap());
        std::thread::sleep(Duration::from_millis(500));
        let (b1, i1) = (cpu_time(&busy).unwrap(), cpu_time(&idle).unwrap());
        let _ = busy.kill();
        let _ = idle.kill();
        let _ = busy.wait();
        let _ = idle.wait();
        assert!(b1 - b0 >= Duration::from_millis(100), "{b0:?} -> {b1:?}");
        assert!(i1 - i0 < Duration::from_millis(20), "{i0:?} -> {i1:?}");
    }
}

/// The processor time the calling thread has had so far. Next to the time
/// that passed it tells how much of a processor the thread gets.
pub fn thread_cpu_time() -> Option<std::time::Duration> {
    #[cfg(unix)]
    {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: writes the time into `time`.
        let got = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
        (got == 0).then(|| std::time::Duration::new(time.tv_sec as u64, time.tv_nsec as u32))
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the pseudo handle of this thread, and four places to write to.
        let got = unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        // In units of 100 ns.
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        (got != 0).then(|| std::time::Duration::from_nanos((ticks(kernel) + ticks(user)) * 100))
    }
}
