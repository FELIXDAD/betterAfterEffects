//! What programs ask about the computer they run on: its name, the system's version, its
//! network addresses (Node's `os`, for extension panels).

use std::net::IpAddr;

/// An address of one of the computer's network connections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// The connection's name (`en0`, `以太网`).
    pub connection: String,
    pub address: IpAddr,
    /// How many bits of it name the network.
    pub prefix: u8,
    /// The hardware's address; zeros where there is none.
    pub hardware: [u8; 6],
    /// Only for the computer itself.
    pub internal: bool,
    /// The connection an address of IPv6 is valid in; 0: anywhere.
    pub scope: u32,
}

/// What does not change while BAE runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct System {
    pub hostname: String,
    /// `27.0.0`, `10.0.26200`.
    pub release: String,
    /// `Darwin Kernel Version …`, `Windows 11 Pro`.
    pub version: String,
    pub processor: String,
}

pub use platform::{addresses, load, system, uptime};

/// The system as its users call it: `Windows 11 Pro 10.0.26200`, `macOS 27.0`.
pub fn name() -> String {
    #[cfg(target_os = "macos")]
    if let Some(version) = platform::macos() {
        return format!("macOS {version}");
    }
    let system = system();
    match cfg!(windows) {
        true => format!("{} {}", system.version, system.release),
        false => format!("Linux {}", system.release),
    }
}

#[cfg(unix)]
mod platform {
    use super::{Address, System};
    use std::ffi::CStr;
    use std::net::IpAddr;

    fn text(chars: &[libc::c_char]) -> String {
        let bytes: Vec<u8> = chars
            .iter()
            .map(|c| c.cast_unsigned())
            .take_while(|c| *c != 0)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    pub fn system() -> System {
        // SAFETY: plain numbers and characters, which may be zero; the call fills it in.
        let names = unsafe {
            let mut names: libc::utsname = std::mem::zeroed();
            libc::uname(&mut names);
            names
        };
        System {
            hostname: text(&names.nodename),
            release: text(&names.release),
            version: text(&names.version),
            processor: processor(),
        }
    }

    #[cfg(target_vendor = "apple")]
    fn processor() -> String {
        kernel(c"machdep.cpu.brand_string").unwrap_or_default()
    }

    /// The version of macOS (`uname` has that of its kernel).
    #[cfg(target_os = "macos")]
    pub(super) fn macos() -> Option<String> {
        kernel(c"kern.osproductversion")
    }

    #[cfg(target_vendor = "apple")]
    fn kernel(value: &CStr) -> Option<String> {
        let mut read = [0 as libc::c_char; 256];
        let mut size = read.len();
        // SAFETY: `read` has `size` characters.
        let done = unsafe {
            libc::sysctlbyname(
                value.as_ptr(),
                read.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (done == 0).then(|| text(&read))
    }

    #[cfg(not(target_vendor = "apple"))]
    fn processor() -> String {
        String::new()
    }

    /// Seconds since the computer started.
    pub fn uptime() -> f64 {
        #[cfg(target_vendor = "apple")]
        let clock = libc::CLOCK_MONOTONIC_RAW;
        #[cfg(not(target_vendor = "apple"))]
        let clock = libc::CLOCK_BOOTTIME;
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `time` is written.
        unsafe { libc::clock_gettime(clock, &mut time) };
        time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
    }

    /// How many programs wanted a processor in the last 1, 5 and 15 minutes.
    pub fn load() -> [f64; 3] {
        let mut load = [0.0; 3];
        // SAFETY: room for three.
        unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
        load
    }

    pub fn addresses() -> Vec<Address> {
        let mut first = std::ptr::null_mut();
        // SAFETY: a list the system makes, read and given back here; an address has the
        // type its family says.
        unsafe {
            if libc::getifaddrs(&mut first) != 0 {
                return Vec::new();
            }
            let all = || {
                std::iter::successors(first.as_ref(), |one| one.ifa_next.as_ref())
                    .filter(|one| !one.ifa_addr.is_null())
            };
            let name =
                |one: &libc::ifaddrs| CStr::from_ptr(one.ifa_name).to_string_lossy().into_owned();
            let up = (libc::IFF_UP | libc::IFF_RUNNING) as u32;
            let mut found = Vec::new();
            for one in all().filter(|one| one.ifa_flags & up == up) {
                let Some((address, scope)) = address(one.ifa_addr) else {
                    continue;
                };
                let mask = one
                    .ifa_netmask
                    .as_ref()
                    .and_then(|_| self::address(one.ifa_netmask));
                let connection = name(one);
                let hardware = all()
                    .filter(|other| name(other) == connection)
                    .find_map(|other| hardware(other.ifa_addr));
                found.push(Address {
                    address,
                    prefix: mask.map_or(0, |(mask, _)| match mask {
                        IpAddr::V4(mask) => mask.to_bits().leading_ones() as u8,
                        IpAddr::V6(mask) => mask.to_bits().leading_ones() as u8,
                    }),
                    hardware: hardware.unwrap_or_default(),
                    internal: one.ifa_flags & libc::IFF_LOOPBACK as u32 != 0,
                    scope,
                    connection,
                });
            }
            libc::freeifaddrs(first);
            found
        }
    }

    /// # Safety
    /// `address` is one of the system's.
    unsafe fn address(address: *const libc::sockaddr) -> Option<(IpAddr, u32)> {
        // SAFETY: as the caller says; the family tells the type.
        unsafe {
            match i32::from((*address).sa_family) {
                libc::AF_INET => {
                    let v4 = &*address.cast::<libc::sockaddr_in>();
                    let bytes = v4.sin_addr.s_addr.to_ne_bytes();
                    Some((IpAddr::from(bytes), 0))
                }
                libc::AF_INET6 => {
                    let v6 = &*address.cast::<libc::sockaddr_in6>();
                    Some((IpAddr::from(v6.sin6_addr.s6_addr), v6.sin6_scope_id))
                }
                _ => None,
            }
        }
    }

    /// # Safety
    /// `address` is one of the system's.
    #[cfg(target_vendor = "apple")]
    unsafe fn hardware(address: *const libc::sockaddr) -> Option<[u8; 6]> {
        // SAFETY: as the caller says; behind the name are `sdl_alen` bytes.
        unsafe {
            if i32::from((*address).sa_family) != libc::AF_LINK {
                return None;
            }
            let link = address.cast::<libc::sockaddr_dl>();
            if (*link).sdl_alen != 6 {
                return None;
            }
            let data = std::ptr::addr_of!((*link).sdl_data).cast::<u8>();
            Some(
                data.add(usize::from((*link).sdl_nlen))
                    .cast::<[u8; 6]>()
                    .read(),
            )
        }
    }

    /// # Safety
    /// `address` is one of the system's.
    #[cfg(not(target_vendor = "apple"))]
    unsafe fn hardware(address: *const libc::sockaddr) -> Option<[u8; 6]> {
        // SAFETY: as the caller says; the family tells the type.
        unsafe {
            if i32::from((*address).sa_family) != libc::AF_PACKET {
                return None;
            }
            let link = &*address.cast::<libc::sockaddr_ll>();
            link.sll_addr.first_chunk().copied()
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::{Address, System};
    use std::net::IpAddr;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6,
    };
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNameDnsHostname, GetComputerNameExW, GetTickCount64,
    };

    pub fn system() -> System {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        // SAFETY: `name` has `length` characters.
        let named =
            unsafe { GetComputerNameExW(ComputerNameDnsHostname, name.as_mut_ptr(), &mut length) };
        let named = if named == 0 { 0 } else { length as usize };
        let about = |value| {
            let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
            crate::registry::text(key, value).unwrap_or_default()
        };
        let build = about("CurrentBuildNumber");
        // (Windows 11 still calls itself 10 there.)
        let version = match build.parse() {
            Ok(22000u32..) => about("ProductName").replace("Windows 10", "Windows 11"),
            _ => about("ProductName"),
        };
        let processor = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
        System {
            hostname: String::from_utf16_lossy(&name[..named]),
            release: format!("10.0.{build}"),
            version,
            processor: crate::registry::text(processor, "ProcessorNameString").unwrap_or_default(),
        }
    }

    /// Seconds since the computer started.
    pub fn uptime() -> f64 {
        // SAFETY: takes nothing.
        unsafe { GetTickCount64() as f64 / 1000.0 }
    }

    /// Windows does not count it.
    pub fn load() -> [f64; 3] {
        [0.0; 3]
    }

    pub fn addresses() -> Vec<Address> {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut bytes = 16 * 1024u32;
        let mut found = Vec::new();
        // (It says how much room it wants; a connection may come in between.)
        for _ in 0..3 {
            // Aligned for what is written into it.
            let mut room = vec![0u64; bytes.div_ceil(8) as usize];
            let first = room.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            // SAFETY: `room` has `bytes` bytes; the list in it is read while it is there.
            unsafe {
                match GetAdaptersAddresses(
                    u32::from(AF_UNSPEC),
                    flags,
                    std::ptr::null(),
                    first,
                    &mut bytes,
                ) {
                    0 => {}
                    // ERROR_BUFFER_OVERFLOW
                    111 => continue,
                    _ => return found,
                }
                let mut next = first.cast_const();
                while let Some(adapter) = next.as_ref() {
                    next = adapter.Next;
                    if adapter.OperStatus == IfOperStatusUp {
                        read(adapter, &mut found);
                    }
                }
            }
            break;
        }
        found
    }

    /// # Safety
    /// `adapter` is one of the system's list, which is still there.
    unsafe fn read(adapter: &IP_ADAPTER_ADDRESSES_LH, found: &mut Vec<Address>) {
        // SAFETY: as the caller says; the name ends in a zero.
        unsafe {
            let name = (0..)
                .take_while(|i| *adapter.FriendlyName.add(*i) != 0)
                .count();
            let name = std::slice::from_raw_parts(adapter.FriendlyName, name);
            let connection = String::from_utf16_lossy(name);
            let mut hardware = [0; 6];
            if adapter.PhysicalAddressLength == 6 {
                hardware.copy_from_slice(&adapter.PhysicalAddress[..6]);
            }
            let mut next = adapter.FirstUnicastAddress.cast_const();
            while let Some(one) = next.as_ref() {
                next = one.Next;
                if let Some((address, scope)) = address(one.Address.lpSockaddr) {
                    found.push(Address {
                        connection: connection.clone(),
                        address,
                        prefix: one.OnLinkPrefixLength,
                        hardware,
                        internal: adapter.IfType == IF_TYPE_SOFTWARE_LOOPBACK,
                        scope,
                    });
                }
            }
        }
    }

    /// # Safety
    /// `address` is one of the system's.
    unsafe fn address(address: *const SOCKADDR) -> Option<(IpAddr, u32)> {
        // SAFETY: as the caller says; the family tells the type.
        unsafe {
            match (*address).sa_family {
                AF_INET => {
                    let v4 = &*address.cast::<SOCKADDR_IN>();
                    let bytes = v4.sin_addr.S_un.S_addr.to_ne_bytes();
                    Some((IpAddr::from(bytes), 0))
                }
                AF_INET6 => {
                    let v6 = &*address.cast::<SOCKADDR_IN6>();
                    let scope = v6.Anonymous.sin6_scope_id;
                    Some((IpAddr::from(v6.sin6_addr.u.Byte), scope))
                }
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_computer_is_known() {
        let system = super::system();
        assert!(!system.hostname.is_empty() && !system.version.is_empty());
        assert!(system.release.split('.').count() >= 3, "{system:?}");
        assert!(super::uptime() > 1.0);
        let name = super::name();
        let system = std::env::consts::OS;
        assert!(name.to_lowercase().starts_with(system), "{name}");
        assert!(name.contains(char::is_numeric), "{name}");
        let addresses = super::addresses();
        let home = addresses.iter().find(|a| a.internal && a.address.is_ipv4());
        let home = home.expect("127.0.0.1");
        assert_eq!(
            (home.address.to_string(), home.prefix),
            ("127.0.0.1".into(), 8)
        );
    }

    #[test]
    fn a_process_is_asked_and_ended() {
        use crate::process::signal;
        signal(std::process::id(), 0).unwrap();
        let program = if cfg!(windows) { "ping" } else { "sleep" };
        let args: &[&str] = if cfg!(windows) {
            &["-n", "60", "127.0.0.1"]
        } else {
            &["60"]
        };
        let mut child = std::process::Command::new(program)
            .args(args)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        signal(child.id(), 15).unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(signal(child.id(), 0).is_err());
    }
}
