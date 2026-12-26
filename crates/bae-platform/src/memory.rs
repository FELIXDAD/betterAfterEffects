//! Physical memory exposed by the OS, in bytes.

use std::sync::atomic::{AtomicU64, Ordering};

/// Total usable physical memory of this machine.
pub fn total_bytes() -> Option<u64> {
    static TOTAL: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *TOTAL.get_or_init(platform::total_bytes)
}

pub use platform::{available_bytes, resident_bytes, under_pressure};

/// Memory the system can give to a program that needs it for a moment: on macOS programs'
/// memory that has not been used for a while too, which it compresses then
/// ([`available_bytes`] leaves that out: what is to be kept, as the preview's frames, goes by
/// that).
pub fn reclaimable_bytes() -> Option<u64> {
    #[cfg(target_os = "macos")]
    return platform::reclaimable_bytes();
    #[cfg(not(target_os = "macos"))]
    available_bytes()
}

/// Memory of its own that all programs together hold of the graphics card, of the one
/// that has most in use: Windows' counter, as the Task Manager shows it. (DXGI's
/// budget does not say it: 15.2 GB of a card of 16 of which others held 12.5.)
/// None where the system does not tell.
pub fn graphics_card_used() -> Option<u64> {
    #[cfg(windows)]
    return platform::graphics_card_used();
    #[cfg(not(windows))]
    None
}

/// Asks for it once on a thread of its own, for nobody: the first question of a process
/// takes Windows 0.1 to 0.2 seconds, as it reads the names of all its counters, the ones
/// after that a tenth of a millisecond. For while there is something else to wait for.
pub fn ask_ahead() {
    #[cfg(windows)]
    {
        static ASKED: std::sync::Once = std::sync::Once::new();
        ASKED.call_once(|| {
            // (Without a thread the first who asks waits for it.)
            _ = std::thread::Builder::new()
                .name("bae-ask-ahead".into())
                .spawn(|| _ = platform::graphics_card_used());
        });
    }
}

/// [`graphics_card_used`] of the card with this LUID (DXGI's, its high and low part).
pub fn graphics_memory_used_on(luid: (i32, u32)) -> Option<u64> {
    #[cfg(windows)]
    return platform::graphics_memory_used_on(luid);
    #[cfg(not(windows))]
    {
        let _ = luid;
        None
    }
}

/// The processes that hold memory of their own of a graphics card, with the bytes, the
/// largest first. Empty where the system does not tell. Asks for all of them: tens of
/// milliseconds.
pub fn graphics_card_users() -> Vec<(u32, u64)> {
    #[cfg(windows)]
    return platform::graphics_card_users();
    #[cfg(not(windows))]
    Vec::new()
}

/// [`crate::process::graphics_memory`].
#[cfg(windows)]
pub(crate) fn graphics_memory_of(pid: u32) -> Option<[u64; 2]> {
    platform::graphics_memory_of(pid)
}

/// Minimum headroom shared by previews and movie decoders: 2 GiB, 4 GiB on a
/// machine with 64 and more. Only a user-selected reserve asks for more: with
/// a share of a large machine's memory kept free, another large program (a
/// 3D renderer with tens of gigabytes) left the preview nothing.
pub fn reserve(installed: Option<u64>, requested: u64) -> u64 {
    (installed.unwrap_or_default() / 16)
        .clamp(2 << 30, 4 << 30)
        .max(requested)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressure {
    Normal,
    Warning,
    Critical,
}

/// On macOS the kernel accounts for reclaimable and compressed memory.
/// On Windows the available figure also accounts for the commit limit.
pub fn pressure(available: Option<u64>, reserve: u64) -> Pressure {
    #[cfg(target_os = "macos")]
    let level = platform::pressure_level();
    #[cfg(not(target_os = "macos"))]
    let level = 0;
    classify(available, reserve, level, cfg!(windows))
}

fn classify(available: Option<u64>, reserve: u64, level: i32, windows: bool) -> Pressure {
    if level >= 4 || (windows && available.is_some_and(|n| n < 512 << 20)) {
        Pressure::Critical
    } else if level >= 2 || available.is_some_and(|n| n < reserve.div_ceil(2)) {
        Pressure::Warning
    } else {
        Pressure::Normal
    }
}

/// How the memory BAE's helper processes hold goes up and down while they work: an AE
/// plug-in's runner takes up to 2 GB for a frame of 4K and gives most of it back after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swing {
    /// Once all of them work they hold this much more than now.
    pub up: u64,
    /// While none does they hold this much less than now.
    pub down: u64,
}

impl Swing {
    /// What the system has `available`, said the same whatever they do at the moment: with
    /// a `reserve` to be left free that is left while none works, and nothing is short when
    /// all of them take the most they ever did. (They hardly do at the same time: two of
    /// S_Glow's at 4K held 1.9 GB together that had held 1.1 each.)
    pub fn steady(self, available: u64, reserve: u64) -> u64 {
        let working = (available.saturating_add(reserve)).saturating_sub(self.up);
        available.saturating_add(self.down).min(working)
    }
}

/// Memory set aside for BAE's helper processes, the AE plug-ins' runners
/// rendering frames ahead (bae-aex): their share of the machine, and what
/// they hold of it now. The RAM preview counts the part of the share they
/// do not hold yet as taken: a runner starting takes memory the system had
/// free, but from the share, so what the preview may keep stays the same,
/// and the preview does not grow into memory the runners may still need.
#[derive(Debug, Default)]
pub struct HelperMemory {
    share: AtomicU64,
    held: AtomicU64,
    swing: std::sync::OnceLock<fn() -> Swing>,
}

impl HelperMemory {
    /// The helpers' share (0 until a plug-in runner is used).
    pub fn set_share(&self, bytes: u64) {
        self.share.store(bytes, Ordering::Relaxed);
    }

    /// What the helpers hold now (what their charges count).
    pub fn set_held(&self, bytes: u64) {
        self.held.store(bytes, Ordering::Relaxed);
    }

    /// `swing` looks at them for [`Self::swing`].
    pub fn swing_with(&self, swing: fn() -> Swing) {
        let _ = self.swing.set(swing);
    }

    /// How what they hold will change from now.
    pub fn swing(&self) -> Swing {
        self.swing
            .get()
            .map_or_else(Swing::default, |swing| swing())
    }

    /// The part of the share the helpers do not hold now.
    pub fn unused(&self) -> u64 {
        self.share
            .load(Ordering::Relaxed)
            .saturating_sub(self.held.load(Ordering::Relaxed))
    }
}

/// The app's [`HelperMemory`].
pub fn helpers() -> &'static HelperMemory {
    static HELPERS: HelperMemory = HelperMemory {
        share: AtomicU64::new(0),
        held: AtomicU64::new(0),
        swing: std::sync::OnceLock::new(),
    };
    &HELPERS
}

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

    /// Whether the system says memory is short. Windows: not asked; the
    /// available memory ([`available_bytes`]) already counts what is left
    /// of the commit limit.
    pub fn under_pressure() -> bool {
        false
    }

    pub(super) fn graphics_card_used() -> Option<u64> {
        counters(&["\\GPU Adapter Memory(*)\\Dedicated Usage"])?[0].1
    }

    pub(super) fn graphics_memory_used_on((high, low): (i32, u32)) -> Option<u64> {
        let card = format!("luid_0x{high:08X}_0x{low:08X}_phys_0");
        counters(&[&format!("\\GPU Adapter Memory({card})\\Dedicated Usage")])?[0].1
    }

    pub(super) fn graphics_memory_of(pid: u32) -> Option<[u64; 2]> {
        let path = |what| format!("\\GPU Process Memory(pid_{pid}_*)\\{what} Usage");
        let paths = [path("Dedicated"), path("Shared")];
        let found = counters(&paths.each_ref().map(String::as_str))?;
        Some([found[0].0, found[1].0])
    }

    pub(super) fn graphics_card_users() -> Vec<(u32, u64)> {
        let found = instances(&["\\GPU Process Memory(*)\\Dedicated Usage"]);
        let mut users: Vec<(u32, u64)> = Vec::new();
        for (name, bytes) in found.into_iter().flatten().flatten() {
            // pid_1234_luid_0x00000000_0x0001036F_phys_0
            let pid = name.strip_prefix("pid_").and_then(|n| n.split('_').next());
            let Some(pid) = pid.and_then(|p| p.parse().ok()) else {
                continue;
            };
            match users.iter_mut().find(|(p, _)| *p == pid) {
                Some((_, all)) => *all += bytes,
                None => users.push((pid, bytes)),
            }
        }
        users.sort_by_key(|&(_, bytes)| std::cmp::Reverse(bytes));
        users
    }

    /// The sum and the largest of the instances of each of Windows' counters `paths`; none
    /// where there is no such counter.
    fn counters(paths: &[&str]) -> Option<Vec<(u64, Option<u64>)>> {
        let found = instances(paths)?.into_iter().map(|of| {
            let values = || of.iter().map(|(_, value)| *value);
            (values().sum(), values().max())
        });
        Some(found.collect())
    }

    /// The instances of each of Windows' counters `paths`, their names and values; none
    /// where there is no such counter.
    fn instances(paths: &[&str]) -> Option<Vec<Vec<(String, u64)>>> {
        use windows_sys::Win32::System::Performance::{
            PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PDH_MORE_DATA, PdhAddEnglishCounterW,
            PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
        };
        let mut query = std::ptr::null_mut();
        // SAFETY: `query` is writable; no data source means the live system.
        if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != 0 {
            return None;
        }
        let read = |counter| {
            let (mut bytes, mut count) = (0, 0);
            // SAFETY: the counter is of an open query; asked with no room the call only
            // says how much it takes.
            unsafe {
                if PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_LARGE,
                    &mut bytes,
                    &mut count,
                    std::ptr::null_mut(),
                ) != PDH_MORE_DATA
                {
                    return None;
                }
            }
            // Eight bytes at a time, as the items are aligned.
            let mut room = vec![0_u64; (bytes as usize).div_ceil(8)];
            let items = room.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            // SAFETY: `items` has room for `bytes`; the call writes `count` of them, each
            // with a large value as asked for.
            unsafe {
                if PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_LARGE,
                    &mut bytes,
                    &mut count,
                    items,
                ) != 0
                {
                    return None;
                }
                let values = (0..count as usize).filter_map(|i| {
                    let item = &*items.add(i);
                    let value = u64::try_from(item.FmtValue.Anonymous.largeValue).ok()?;
                    // The names are in the same room and end in 0.
                    let length = (0..).take_while(|&n| *item.szName.add(n) != 0).count();
                    let name = std::slice::from_raw_parts(item.szName, length);
                    Some((String::from_utf16_lossy(name), value))
                });
                Some(values.collect::<Vec<(String, u64)>>())
            }
        };
        let found = || {
            let mut added = Vec::new();
            for path in paths {
                let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
                let mut counter = std::ptr::null_mut();
                // SAFETY: the query is open, the path ends in 0, `counter` is writable.
                if unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) } != 0 {
                    return None;
                }
                added.push(counter);
            }
            // SAFETY: the query is open.
            if unsafe { PdhCollectQueryData(query) } != 0 {
                return None;
            }
            Some(
                (added.into_iter())
                    .map(|c| read(c).unwrap_or_default())
                    .collect(),
            )
        };
        let found = found();
        // SAFETY: the query is open, and nothing of it is used after.
        unsafe { PdhCloseQuery(query) };
        found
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

    /// Memory the system can give out without compressing or swapping anything
    /// ([`available_pages`]).
    pub fn available_bytes() -> Option<u64> {
        let (stats, page) = statistics()?;
        Some(available_pages(&stats) * page)
    }

    pub fn reclaimable_bytes() -> Option<u64> {
        let (stats, page) = statistics()?;
        Some(reclaimable_pages(&stats) * page)
    }

    /// The system's memory statistics, and the size of a page.
    fn statistics() -> Option<(libc::vm_statistics64, u64)> {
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
        Some((stats, page))
    }

    /// Free pages, those that hold files and those their programs let go
    /// (purgeable). Not the inactive ones: they are programs' own memory too,
    /// BAE's cached frames after a while. Speculative pages (files read ahead)
    /// are in `free_count`, as Apple's header says, and in the file-backed ones:
    /// file-backed and anonymous pages are together just the active, inactive
    /// and speculative ones.
    pub(super) fn available_pages(stats: &libc::vm_statistics64) -> u64 {
        let files = stats
            .external_page_count
            .saturating_sub(stats.speculative_count);
        u64::from(stats.free_count) + u64::from(files) + u64::from(stats.purgeable_count)
    }

    /// Free pages, inactive ones and purgeable ones.
    pub(super) fn reclaimable_pages(stats: &libc::vm_statistics64) -> u64 {
        u64::from(stats.free_count)
            + u64::from(stats.inactive_count)
            + u64::from(stats.purgeable_count)
    }

    /// Whether the system says memory is short: its memory pressure level
    /// is at warning (2) or critical (4), as Activity Monitor's graph turns
    /// yellow or red.
    pub fn under_pressure() -> bool {
        pressure_level() >= 2
    }

    pub(super) fn pressure_level() -> i32 {
        let mut level: libc::c_int = 0;
        let mut size = size_of::<libc::c_int>();
        // SAFETY: the level is an int and both output pointers are valid.
        let result = unsafe {
            libc::sysctlbyname(
                c"kern.memorystatus_vm_pressure_level".as_ptr(),
                (&raw mut level).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if result == 0 { level } else { 0 }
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

    /// Whether the system says memory is short (not asked here: the
    /// available memory tells).
    pub fn under_pressure() -> bool {
        false
    }
    /// Current resident working set of the BAE process.
    pub fn resident_bytes() -> Option<u64> {
        proc_bytes("/proc/self/status", "VmRSS:")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn preview_reserve_and_pressure_thresholds() {
        use super::{Pressure::*, classify, reserve};
        let gib = 1 << 30;
        for (total, kept) in [(8, 2), (16, 2), (32, 2), (64, 4), (128, 4)] {
            let limit = reserve(Some(total * gib), 0);
            assert_eq!(limit, kept * gib);
            assert_eq!(classify(Some(limit / 2), limit, 0, true), Normal);
            assert_eq!(classify(Some(limit / 2 - 1), limit, 0, true), Warning);
        }
        assert_eq!(reserve(Some(16 * gib), 6 * gib), 6 * gib);
        assert_eq!(classify(Some(gib / 2), 2 * gib, 0, true), Warning);
        assert_eq!(classify(Some(gib / 2 - 1), 2 * gib, 0, true), Critical);
        assert_eq!(classify(Some(6 * gib), 2 * gib, 2, false), Warning);
        assert_eq!(classify(Some(6 * gib), 2 * gib, 4, false), Critical);
    }

    #[test]
    fn available_memory_is_some_of_the_installed_memory() {
        let total = super::total_bytes().unwrap();
        let available = super::available_bytes().unwrap();
        assert!(
            available > 0 && available <= total,
            "{available} of {total}"
        );
        // Asking does not fail (a normal machine is not short).
        let _ = super::under_pressure();
    }

    /// What a Mac with 16 GB said, and the same with GiBs of a program's memory
    /// that went inactive.
    #[cfg(target_os = "macos")]
    #[test]
    fn files_read_ahead_count_once_and_programs_memory_not_at_all() {
        // SAFETY: a structure of numbers.
        let mut stats: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
        stats.speculative_count = 55_218;
        stats.free_count = 102_203 + stats.speculative_count;
        stats.active_count = 313_812;
        stats.inactive_count = 257_931;
        stats.external_page_count = 332_127;
        stats.internal_page_count = 294_834;
        stats.purgeable_count = 6_110;
        assert_eq!(
            stats.external_page_count + stats.internal_page_count,
            stats.active_count + stats.inactive_count + stats.speculative_count
        );
        let available = super::platform::available_pages(&stats);
        assert_eq!(available, 102_203 + 332_127 + 6_110);
        let reclaimable = super::platform::reclaimable_pages(&stats);
        assert_eq!(reclaimable, 102_203 + 55_218 + 257_931 + 6_110);

        stats.internal_page_count += 500_000;
        stats.inactive_count += 500_000;
        assert_eq!(super::platform::available_pages(&stats), available);
        // Which is there for who needs it for a moment.
        let more = super::platform::reclaimable_pages(&stats);
        assert_eq!(more, reclaimable + 500_000);
    }

    /// Two plug-ins' runners of 1.8 GB each on a machine with 16 GB: 4.6 GB are there for
    /// others, whether they work at the moment (2.6 are free) or not (5.9).
    #[test]
    fn what_is_available_does_not_swing_with_the_helpers() {
        let mb = |mb: u64| mb << 20;
        let swing = |up, down| super::Swing {
            up: mb(up),
            down: mb(down),
        };
        let reserve = super::reserve(Some(16 << 30), 0);
        assert_eq!(swing(3400, 0).steady(mb(6000), reserve), mb(4648));
        assert_eq!(swing(0, 3400).steady(mb(2600), reserve), mb(4648));
        assert_eq!(swing(1700, 1700).steady(mb(4300), reserve), mb(4648));
        // Small ones, and none: the whole reserve is left.
        assert_eq!(swing(300, 0).steady(mb(4000), reserve), mb(4000));
        assert_eq!(swing(0, 300).steady(mb(3700), reserve), mb(4000));
        assert_eq!(super::Swing::default().steady(mb(4000), reserve), mb(4000));
        assert_eq!(swing(9000, 0).steady(mb(4000), reserve), 0);
    }

    #[test]
    fn helpers_leave_the_unheld_part_of_their_share() {
        let h = super::HelperMemory::default();
        assert_eq!(h.unused(), 0);
        h.set_share(2 << 30);
        h.set_held(512 << 20);
        assert_eq!(h.unused(), (2 << 30) - (512 << 20));
        h.set_held(3 << 30);
        assert_eq!(h.unused(), 0);
    }
}
