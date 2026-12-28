//! Fetching with the system's curl, as the decoder component is: nothing is linked for it. Only
//! https, and nothing of the user or the computer is in what is asked. The proxy of the system
//! counts. For updates, and for whoever else fetches something signed ([`crate::signature`]).

use std::cell::Cell;
use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bae_platform::process::without_console;

use crate::{Problem, Version};

/// Seconds until there is a connection, and without any data: where another place can be asked
/// ([`first`]), and where not.
const QUICK: [&str; 2] = ["4", "10"];
const PATIENT: [&str; 2] = ["20", "30"];

thread_local! {
    /// Whether another place can be asked.
    static ANOTHER: Cell<bool> = const { Cell::new(false) };
}

/// Places that did not answer, and when: for a while the others are asked before them.
static SILENT: Mutex<Vec<(String, Instant, String)>> = Mutex::new(Vec::new());
const SILENT_FOR: Duration = Duration::from_secs(10 * 60);

fn curl(url: &str) -> Command {
    let mut command = if cfg!(windows) {
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Command::new(Path::new(&system).join(r"System32\curl.exe"))
    } else {
        Command::new("/usr/bin/curl")
    };
    // (The tests' pages are on this computer.)
    let only = match url.starts_with("http://127.0.0.1:") {
        true => "=http,https",
        false => "=https",
    };
    let [connects, silent] = if ANOTHER.get() { QUICK } else { PATIENT };
    without_console(&mut command)
        .args(["-q", "--silent", "--show-error", "--fail"])
        .args(["--proto", only, "--proto-redir", only])
        .args(["--user-agent", "BAE-update", "--connect-timeout", connects])
        .args(["--speed-limit", "1", "--speed-time", silent])
        .stdin(Stdio::null());
    if let Some(proxy) = system_proxy() {
        command.args(["--proxy", &proxy]);
    }
    command
}

/// The proxy the user set for the whole system, which curl does not look at. (One in the
/// environment it does, and that goes first.)
fn system_proxy() -> Option<String> {
    let set = ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"];
    if set.iter().any(|name| std::env::var_os(name).is_some()) {
        return None;
    }
    #[cfg(windows)]
    {
        const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
        let on = bae_platform::registry::user_number(KEY, "ProxyEnable") == Some(1);
        proxy_of_windows(&bae_platform::registry::user_text(KEY, "ProxyServer").filter(|_| on)?)
    }
    #[cfg(target_os = "macos")]
    {
        let said = Command::new("/usr/sbin/scutil")
            .arg("--proxy")
            .output()
            .ok()?;
        proxy_of_mac(&String::from_utf8_lossy(&said.stdout))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    None
}

/// `127.0.0.1:7890`, or `http=a:1;https=b:2;socks=c:3`.
#[cfg_attr(not(windows), allow(dead_code))]
fn proxy_of_windows(setting: &str) -> Option<String> {
    let setting = setting.trim();
    if !setting.contains('=') {
        return (!setting.is_empty()).then(|| setting.to_owned());
    }
    let of = |name: &str| setting.split(';').find_map(|p| p.trim().strip_prefix(name));
    of("https=")
        .map(str::to_owned)
        .or_else(|| Some(format!("socks5h://{}", of("socks=")?)))
}

/// `scutil --proxy`: lines `HTTPSEnable : 1`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn proxy_of_mac(said: &str) -> Option<String> {
    let value = |name: &str| {
        said.lines().find_map(|line| {
            let (key, value) = line.split_once(" : ")?;
            (key.trim() == name).then(|| value.trim())
        })
    };
    let of = |kind: &str| {
        (value(&format!("{kind}Enable")) == Some("1"))
            .then(|| {
                let (host, port) = (
                    value(&format!("{kind}Proxy"))?,
                    value(&format!("{kind}Port"))?,
                );
                Some(match host.contains(':') {
                    true => format!("[{host}]:{port}"),
                    false => format!("{host}:{port}"),
                })
            })
            .flatten()
    };
    of("HTTPS").or_else(|| Some(format!("socks5h://{}", of("SOCKS")?)))
}

/// What curl's exit code and its words mean.
fn failed(code: Option<i32>, said: &[u8]) -> Problem {
    let said = String::from_utf8_lossy(said);
    let why = said.trim().strip_prefix("curl: ").unwrap_or(said.trim());
    // (The code is 22, or over HTTP/2 also 56, as where the connection broke. The words are the
    // same: "The requested URL returned error: 404".)
    let status = (why.rsplit_once("returned error: "))
        .and_then(|(_, status)| status.get(..3)?.parse::<u16>().ok());
    match (code, status) {
        // It has no time now, or is broken.
        (_, Some(429 | 500..)) => Problem::NoConnection(why.to_owned()),
        // The page is there, the file is not.
        (_, Some(_)) | (Some(22), None) => Problem::NoPackage,
        // Could not write what came.
        (Some(23), None) => Problem::NoSpace,
        _ => Problem::NoConnection(why.to_owned()),
    }
}

/// What `ask` gets from the first of `places` that has it. For what is signed: the places need
/// not be trusted, one that has something else or nothing is passed over. One that does not
/// answer within seconds is, too, and for a while the others come before it. Where nobody
/// answers at all everyone is asked once more, with patience. Where none has it, the problem is
/// the first one's: where that is silent, that another has nothing says nothing.
pub fn first<T>(
    places: &[String],
    mut ask: impl FnMut(&str) -> Result<T, Problem>,
) -> Result<T, Problem> {
    let silent = |place: &String| {
        let mut silent = SILENT.lock().unwrap();
        silent.retain(|(_, since, _)| since.elapsed() < SILENT_FOR);
        silent.iter().any(|(other, ..)| other == place)
    };
    let mut turns: Vec<&String> = places.iter().collect();
    turns.sort_by_key(|place| silent(place));
    let mut why = None;
    let mut answered = false;
    for patient in [false, true] {
        if !patient && places.len() < 2 || answered {
            continue;
        }
        for place in &turns {
            if answered && silent(place) {
                continue;
            }
            ANOTHER.set(!patient);
            let done = ask(place);
            ANOTHER.set(false);
            match done {
                Ok(there) => return Ok(there),
                // (Those are the same whoever is asked.)
                Err(problem @ (Problem::Stopped | Problem::NoSpace | Problem::NoPermission(_))) => {
                    return Err(problem);
                }
                Err(problem) => {
                    tracing::info!("{place}: {problem:?}");
                    match &problem {
                        Problem::NoConnection(why) => {
                            let since = (place.to_string(), Instant::now(), why.clone());
                            SILENT.lock().unwrap().push(since);
                        }
                        _ => answered = true,
                    }
                    why.get_or_insert(problem);
                }
            }
        }
    }
    let first = places.first().filter(|first| silent(first));
    let of_first = first.and_then(|first| {
        let silent = SILENT.lock().unwrap();
        let found = silent.iter().rev().find(|(place, ..)| place == first);
        found.map(|(_, _, why)| Problem::NoConnection(why.clone()))
    });
    Err(of_first.or(why).unwrap_or(Problem::NoRelease))
}

/// The newest release: what `…/releases/latest` says. GitHub sends on to its page (drafts and
/// versions for trying are never that one, and unlike its API it may be asked at any time);
/// another place has a file there with the version in it.
pub(crate) fn latest(releases: &str) -> Result<Version, Problem> {
    let answer = curl(releases)
        .args(["--write-out", "\n%{redirect_url}", "--max-time", "60"])
        .args(["--max-filesize", "65536"])
        .arg(format!("{releases}/latest"))
        .output()
        .map_err(|e| Problem::NoConnection(e.to_string()))?;
    if !answer.status.success() {
        return Err(match failed(answer.status.code(), &answer.stderr) {
            Problem::NoPackage => Problem::NoRelease,
            problem => problem,
        });
    }
    let said = String::from_utf8_lossy(&answer.stdout);
    let (file, page) = said.rsplit_once('\n').unwrap_or_default();
    let version = match page.trim() {
        "" => Version::parse(file.trim().trim_start_matches('v')),
        page => page
            .rsplit_once("/releases/tag/")
            .and_then(|(_, tag)| Version::of_tag(tag)),
    };
    version.ok_or(Problem::NoRelease)
}

/// The file at `url` as text, of at most `limit` bytes. For something small: it has a minute.
pub fn text(url: &str, limit: u64) -> Result<String, Problem> {
    let answer = curl(url)
        .args(["--location", "--max-time", "60"])
        .args(["--max-filesize", &limit.to_string()])
        .arg(url)
        .output()
        .map_err(|e| Problem::NoConnection(e.to_string()))?;
    match answer.status.success() {
        true => String::from_utf8(answer.stdout).map_err(|_| Problem::NotSigned),
        false => Err(failed(answer.status.code(), &answer.stderr)),
    }
}

/// A download that ends with whoever started it.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `url` as the file `to`, which has to become `size` bytes, going on where an earlier try
/// stopped. Without data for half a minute (or less, see [`first`]) it gives up; `stop` ends it at once, and what is there
/// stays for the next time. `at` hears ten times a second how much is there. What came is not
/// looked at: that is [`crate::signature::measure`]'s.
pub fn file(
    url: &str,
    to: &Path,
    size: u64,
    stop: &AtomicBool,
    at: &dyn Fn(u64),
) -> Result<(), Problem> {
    file_while(url, to, size, &|| !stop.load(Ordering::Relaxed), at)
}

/// [`file`], as long as `go_on` says so.
pub(crate) fn file_while(
    url: &str,
    to: &Path,
    size: u64,
    go_on: &dyn Fn() -> bool,
    at: &dyn Fn(u64),
) -> Result<(), Problem> {
    let there = || std::fs::metadata(to).map_or(0, |m| m.len());
    if there() > size {
        let _ = std::fs::remove_file(to);
    }
    // (Asked for what follows the end of a file, a server says that there is an error.)
    if there() == size {
        return Ok(());
    }
    let mut command = curl(url);
    command
        .args(["--location", "--continue-at", "-", "--retry-delay", "2"])
        // (Another place goes on just as well.)
        .args(["--retry", if ANOTHER.get() { "0" } else { "3" }])
        .args(["--max-filesize", &size.to_string(), "--output"])
        .arg(to)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let other = |e: io::Error| Problem::Other(e.to_string());
    let mut running = Running(command.spawn().map_err(other)?);
    let status = loop {
        if !go_on() {
            return Err(Problem::Stopped);
        }
        if let Some(status) = running.0.try_wait().map_err(other)? {
            break status;
        }
        at(there());
        std::thread::sleep(Duration::from_millis(100));
    };
    if status.success() {
        return Ok(());
    }
    let mut said = Vec::new();
    if let Some(mut errors) = running.0.stderr.take() {
        let _ = io::Read::read_to_end(&mut errors, &mut said);
    }
    // It cannot begin in the middle: from the beginning, then.
    if status.code() == Some(33) && there() > 0 {
        let _ = std::fs::remove_file(to);
        return file_while(url, to, size, go_on, at);
    }
    // More than there should be is not what was signed.
    if status.code() == Some(63) {
        let _ = std::fs::remove_file(to);
        return Err(Problem::Damaged);
    }
    Err(failed(status.code(), &said))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_is_not_there_is_an_answer() {
        let of = |code, said: &str| failed(Some(code), said.as_bytes());
        for code in [22, 56] {
            let said =
                |status| format!("curl: ({code}) The requested URL returned error: {status}\n");
            for status in ["404", "410", "403", "404 Not Found"] {
                assert_eq!(
                    of(code, &said(status)),
                    Problem::NoPackage,
                    "{code} {status}"
                );
            }
            for status in ["429", "500", "503"] {
                assert!(matches!(of(code, &said(status)), Problem::NoConnection(_)));
            }
        }
        assert_eq!(of(22, ""), Problem::NoPackage);
        let broke = "curl: (56) Recv failure: Connection reset by peer";
        assert!(matches!(of(56, broke), Problem::NoConnection(_)));
        assert_eq!(
            of(23, "curl: (23) Failure writing output"),
            Problem::NoSpace
        );
    }

    /// GitHub cannot be reached and the other place has nothing (yet): what is said is that,
    /// the first time and while it is known, and not that there is no new version.
    #[test]
    fn a_silent_first_place_is_the_problem() {
        let places = ["https://first.example", "https://second.example"].map(str::to_owned);
        for again in 0..2 {
            let mut asked = Vec::new();
            let said = first::<()>(&places, |place| {
                asked.push(place.to_owned());
                Err(match place == places[0] {
                    true => Problem::NoConnection("no route".into()),
                    false => Problem::NoRelease,
                })
            });
            assert_eq!(
                said,
                Err(Problem::NoConnection("no route".into())),
                "{again}"
            );
            assert!(asked.contains(&places[1]));
        }
        // It answers again: what it says counts.
        SILENT
            .lock()
            .unwrap()
            .retain(|(place, ..)| *place != places[0]);
        let said = first::<()>(&places, |_| Err(Problem::NoPackage));
        assert_eq!(said, Err(Problem::NoPackage));
    }

    #[test]
    fn the_systems_proxy_is_found() {
        assert_eq!(
            proxy_of_windows("127.0.0.1:7890").unwrap(),
            "127.0.0.1:7890"
        );
        assert_eq!(
            proxy_of_windows("http=a:1;https=b:2;socks=c:3").unwrap(),
            "b:2"
        );
        assert_eq!(
            proxy_of_windows("http=a:1;socks=c:3").unwrap(),
            "socks5h://c:3"
        );
        assert_eq!(proxy_of_windows("http=a:1"), None);
        let mac = "<dictionary> {\n  HTTPEnable : 1\n  HTTPSEnable : 1\n  HTTPSPort : 7890\n  HTTPSProxy : 127.0.0.1\n  SOCKSEnable : 0\n}\n";
        assert_eq!(proxy_of_mac(mac).unwrap(), "127.0.0.1:7890");
        let socks =
            "  HTTPSEnable : 0\n  SOCKSEnable : 1\n  SOCKSPort : 1080\n  SOCKSProxy : ::1\n";
        assert_eq!(proxy_of_mac(socks).unwrap(), "socks5h://[::1]:1080");
        assert_eq!(proxy_of_mac("<dictionary> {\n}\n"), None);
    }
}
