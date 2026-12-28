//! From an old version to a new one and back, with real programs, a real curl and releases on
//! this computer.

use std::collections::HashMap;
#[cfg(any(windows, target_os = "macos"))]
use std::io::Read as _;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bae_update::signature::{Statement, measure, public_key, to_hex};
use bae_update::{Problem, Product, Status, Then, Updater, Version};

const SEED: [u8; 32] = [7; 32];
const EXE: &str = std::env::consts::EXE_SUFFIX;

/// GitHub's releases page, as far as BAE sees of it.
struct Releases {
    url: String,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    /// The next answer with a package ends after so many bytes.
    cut: Arc<Mutex<Option<usize>>>,
    /// What was asked for.
    asked: Arc<Mutex<Vec<String>>>,
}

impl Releases {
    fn new(latest: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://127.0.0.1:{}/releases",
            listener.local_addr().unwrap().port()
        );
        let this = Releases {
            url: url.clone(),
            files: Arc::default(),
            cut: Arc::default(),
            asked: Arc::default(),
        };
        let (files, cut, asked) = (this.files.clone(), this.cut.clone(), this.asked.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (files, cut, asked, url) =
                    (files.clone(), cut.clone(), asked.clone(), url.clone());
                std::thread::spawn(move || answer(stream, latest, &url, &files, &cut, &asked));
            }
        });
        this
    }

    /// Publishes `package` as the one of `version`, signed.
    fn publish(&self, package: &Path, version: &str) {
        self.publish_as(package, version, version, SEED);
    }

    fn publish_as(&self, package: &Path, version: &str, says: &str, seed: [u8; 32]) {
        let ending = package.extension().unwrap().to_str().unwrap();
        let file = format!("BAE-{version}.{ending}");
        self.publish_named(
            package,
            (version, &file),
            (says, &format!("BAE-{says}.{ending}")),
            seed,
        );
    }

    /// Publishes what differs from another version, under its own name.
    fn publish_delta(&self, package: &Path, version: &str) {
        let file = package.file_name().unwrap().to_str().unwrap();
        self.publish_named(package, (version, file), (version, file), SEED);
    }

    fn publish_named(
        &self,
        package: &Path,
        (version, file): (&str, &str),
        (says, says_file): (&str, &str),
        seed: [u8; 32],
    ) {
        let (size, sha256) = measure(package).unwrap();
        let statement = Statement {
            product: "BAE".into(),
            version: says.into(),
            file: says_file.into(),
            size,
            sha256,
        };
        let mut files = self.files.lock().unwrap();
        let name = format!("v{version}/{file}");
        files.insert(format!("{name}.sig"), statement.sign(seed).into_bytes());
        files.insert(name, std::fs::read(package).unwrap());
    }

    fn change(&self, name: &str, change: impl FnOnce(&mut Vec<u8>)) {
        change(self.files.lock().unwrap().get_mut(name).unwrap());
    }
}

fn answer(
    stream: TcpStream,
    latest: &str,
    url: &str,
    files: &Mutex<HashMap<String, Vec<u8>>>,
    cut: &Mutex<Option<usize>>,
    asked: &Mutex<Vec<String>>,
) {
    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
    let mut stream = stream;
    let mut head = Vec::new();
    while let Some(Ok(line)) = lines.next() {
        if line.is_empty() {
            break;
        }
        head.push(line);
    }
    let Some(request) = head.first() else { return };
    asked.lock().unwrap().push(head.join("\n"));
    let path = request.split(' ').nth(1).unwrap().to_owned();
    if path == "/releases/latest" {
        // GitHub sends on to the page of `v0.2.7`; another place has a file with `0.2.7`.
        let _ = match latest.starts_with('v') {
            true => write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {url}/tag/{latest}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
            false => write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{latest}\n",
                latest.len() + 1
            ),
        };
        return;
    }
    let files = files.lock().unwrap();
    let Some(body) = path
        .strip_prefix("/releases/download/")
        .and_then(|name| files.get(name))
    else {
        let _ = write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        return;
    };
    let from = head.iter().find_map(|line| {
        let range = line.to_lowercase();
        range
            .strip_prefix("range: bytes=")?
            .trim_end_matches('-')
            .parse::<usize>()
            .ok()
    });
    let part = &body[from.unwrap_or(0).min(body.len())..];
    let status = match from {
        Some(from) => format!(
            "206 Partial Content\r\nContent-Range: bytes {from}-{}/{}",
            body.len() - 1,
            body.len()
        ),
        None => "200 OK".into(),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        part.len()
    );
    let end = match path.ends_with(".sig") {
        true => None,
        false => cut.lock().unwrap().take(),
    };
    let _ = stream.write_all(&part[..end.unwrap_or(part.len()).min(part.len())]);
}

/// A computer with BAE on it.
struct Computer {
    folder: tempfile::TempDir,
}

impl Computer {
    fn new() -> Self {
        Computer {
            folder: tempfile::tempdir().unwrap(),
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// The files of a version as they are in its package, in the folder `to`.
    fn files(&self, to: &Path, version: &str, behave: &str) {
        std::fs::create_dir_all(to.join("ThirdPartyNotices")).unwrap();
        std::fs::create_dir_all(to.join("shaders/v1")).unwrap();
        let exe = to.join(format!("bae{EXE}"));
        std::fs::copy(env!("CARGO_BIN_EXE_update-probe"), &exe).unwrap();
        // (Every version is another program.)
        let mut more = std::fs::OpenOptions::new().append(true).open(exe).unwrap();
        more.write_all(version.as_bytes()).unwrap();
        for (name, text) in [
            ("LICENSE", &*format!("licence {version}")),
            ("version.txt", version),
            ("behave.txt", behave),
            ("ThirdPartyNotices/a.txt", "notice"),
            ("shaders/v1/a.dxbc", version),
            (&format!("shaders/v1/only-{version}.dxbc"), version),
        ] {
            std::fs::write(to.join(name), text).unwrap();
        }
        // Something large enough to be cut, and mostly the same in every version.
        let mut data = noise("data", 300_000);
        data[150_000..150_100].copy_from_slice(&noise(version, 100));
        std::fs::write(to.join("data.bin"), data).unwrap();
    }

    fn install(&self, version: &str) -> PathBuf {
        let folder = self.at("Programs/BAE 程序");
        self.files(&folder, version, "");
        // What the user put there.
        std::fs::create_dir_all(folder.join("Plug-ins/Mine")).unwrap();
        std::fs::write(folder.join("Plug-ins/Mine/a.aex"), "mine").unwrap();
        folder
    }

    fn package(&self, version: &str, behave: &str) -> PathBuf {
        // (Windows has no names that end in a space.)
        let folder = self.at(format!("package {version} {behave}").trim_end());
        self.files(&folder, version, behave);
        let to = self.at(&format!("package {version} {behave}.zip"));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&to).unwrap());
        let mut names = Vec::new();
        list(&folder, &mut names);
        for path in names {
            let name = path
                .strip_prefix(&folder)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(if name.starts_with("bae") {
                    0o755
                } else {
                    0o644
                });
            zip.start_file(name, options).unwrap();
            zip.write_all(&std::fs::read(path).unwrap()).unwrap();
        }
        zip.finish().unwrap();
        to
    }

    /// The old BAE looks for a new version, and what comes of it; what it said.
    fn update(&self, program: &Path, releases: &Releases, then: &str) -> String {
        let key = to_hex(&public_key(SEED));
        self.run(
            program,
            &[
                "update",
                &releases.url,
                &key,
                self.at("downloads").to_str().unwrap(),
                then,
            ],
        )
    }

    fn run(&self, program: &Path, arguments: &[&str]) -> String {
        let out = Command::new(program)
            .args(arguments)
            .env("PROBE_LOG", self.at("log"))
            .env_remove("https_proxy")
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.at("log")).unwrap_or_default()
    }

    /// Waits for `text` in the log.
    fn hears(&self, text: &str) -> String {
        let began = Instant::now();
        loop {
            let log = self.log();
            if log.contains(text) {
                return log;
            }
            assert!(
                began.elapsed() < Duration::from_secs(60),
                "no “{text}” in:\n{log}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn list(folder: &Path, to: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            list(&path, to)
        } else {
            to.push(path)
        }
    }
}

/// Bytes that do not compress.
fn noise(of: &str, count: usize) -> Vec<u8> {
    let mut x = of
        .bytes()
        .fold(9_u64, |x, b| x.wrapping_mul(31) + u64::from(b));
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u8
    };
    (0..count).map(|_| next()).collect()
}

/// Every file of an installation and what is in it, without what waits in it.
fn contents(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut names = Vec::new();
    list(folder, &mut names);
    let mut all: Vec<_> = names
        .into_iter()
        .map(|p| {
            (
                p.strip_prefix(folder).unwrap().to_str().unwrap().to_owned(),
                std::fs::read(&p).unwrap(),
            )
        })
        .filter(|(name, _)| !name.starts_with(".update"))
        .collect();
    all.sort();
    all
}

fn program(folder: &Path) -> PathBuf {
    folder.join(format!("bae{EXE}"))
}

/// The whole way, with the project open before being open after.
#[test]
fn a_new_version_takes_the_place_of_the_old_one() {
    let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
    releases.publish(&computer.package("0.2.7", ""), "0.2.7");
    let folder = computer.install("0.2.6");
    let said = computer.update(&program(&folder), &releases, "start");
    assert!(
        said.contains("Downloading") && said.contains("Checking") && !said.contains("problem"),
        "{said}"
    );
    computer.hears("step: it works");
    assert!(
        computer.log().contains(r#"0.2.7 First ["a project.bae"]"#),
        "{}",
        computer.log()
    );
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
    assert_eq!(read("version.txt"), "0.2.7");
    assert_eq!(read("shaders/v1/only-0.2.7.dxbc"), "0.2.7");
    assert_eq!(read("Plug-ins/Mine/a.aex"), "mine");
    // Nothing of the user or the computer is asked along.
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or("no name".into());
    for request in releases.asked.lock().unwrap().iter() {
        let agent = request
            .lines()
            .find(|l| l.to_lowercase().starts_with("user-agent"))
            .unwrap();
        assert_eq!(agent.split_once(": ").unwrap().1, "BAE-update");
        assert!(user.len() < 4 || !request.contains(&user), "{request}");
    }
    // The next start finds nothing to do, and nothing is left beside the program.
    computer.run(&program(&folder), &[]);
    assert!(
        computer.log().trim_end().ends_with("0.2.7 Nothing []"),
        "{}",
        computer.log()
    );
    let began = Instant::now();
    while folder.join(".update").exists() && began.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(200));
        computer.run(&program(&folder), &[]);
    }
    assert!(!folder.join(".update").exists());
    // And it is the newest now.
    assert_eq!(
        computer
            .update(&program(&folder), &releases, "start")
            .trim(),
        "newest"
    );
}

/// It ends before it has a window: the old one is back at once, and says so.
#[test]
fn a_version_that_crashes_makes_room_for_the_old_one() {
    let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
    releases.publish(&computer.package("0.2.7", "crash"), "0.2.7");
    let folder = computer.install("0.2.6");
    let before = contents(&folder);
    computer.update(&program(&folder), &releases, "start");
    let log = computer.hears("0.2.6 WentBack");
    assert!(
        log.contains("0.2.7 First") && log.contains(r#"version: "0.2.7""#),
        "{log}"
    );
    assert_eq!(contents(&folder), before);
}

/// Closed and opened later: it is there at the next start, and the one after a crash is the
/// old one.
#[test]
fn a_version_is_put_in_place_when_bae_is_closed() {
    for behave in ["", "crash"] {
        let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
        releases.publish(&computer.package("0.2.7", behave), "0.2.7");
        let folder = computer.install("0.2.6");
        let before = contents(&folder);
        computer.update(&program(&folder), &releases, "nothing");
        let began = Instant::now();
        // (Windows may not let it be read while it is replaced.)
        while !std::fs::read_to_string(folder.join(".update/state.json"))
            .unwrap_or_default()
            .contains("trying")
        {
            assert!(began.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(50));
        }
        computer.run(&program(&folder), &["x.bae"]);
        computer.hears(r#"0.2.7 First ["x.bae"]"#);
        computer.run(&program(&folder), &["x.bae"]);
        if behave.is_empty() {
            computer.hears("0.2.7 Nothing");
        } else {
            let log = computer.hears("0.2.6 WentBack");
            assert!(
                log.contains("0.2.7 End") && log.trim_end().ends_with(r#"["x.bae"]"#),
                "{log}"
            );
            assert_eq!(contents(&folder), before);
        }
    }
}

/// The power is cut while the files are exchanged, at the first, one in the middle and the
/// last one: whatever is started then brings the old version back.
#[cfg(debug_assertions)]
#[test]
fn a_power_cut_leaves_the_old_version() {
    for at in ["LICENSE", "shaders/v1/a.dxbc", &format!("bae{EXE}")] {
        let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
        releases.publish(&computer.package("0.2.7", ""), "0.2.7");
        let folder = computer.install("0.2.6");
        let before = contents(&folder);
        let key = to_hex(&public_key(SEED));
        let downloads = computer.at("downloads");
        Command::new(program(&folder))
            .args([
                "update",
                &releases.url,
                &key,
                downloads.to_str().unwrap(),
                "start",
            ])
            .env("PROBE_LOG", computer.at("log"))
            .env("BAE_UPDATE_TEST_CUT", at)
            .output()
            .unwrap();
        let state =
            || std::fs::read_to_string(folder.join(".update/state.json")).unwrap_or_default();
        let began = Instant::now();
        while !state().contains("swapping") {
            assert!(began.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(300));
        computer.run(&program(&folder), &["x.bae"]);
        let log = computer.hears("0.2.6 WentBack");
        assert!(
            log.contains("End") && log.contains("Interrupted"),
            "{at}: {log}"
        );
        assert_eq!(contents(&folder), before, "{at}");
    }
}

/// A file that nobody can put back. BAE is there all the same, and says it once it gave up.
#[test]
fn a_file_that_cannot_be_put_back_does_not_keep_bae_from_starting() {
    let computer = Computer::new();
    let folder = computer.install("0.2.6");
    // (`LICENSE` is a file: there is no folder of that name to put anything into.)
    std::fs::create_dir_all(folder.join(".update/old/LICENSE")).unwrap();
    std::fs::write(folder.join(".update/old/LICENSE/x"), "x").unwrap();
    std::fs::write(
        folder.join(".update/state.json"),
        r#"{"from":"0.2.6","to":"0.2.7","phase":"swapping","files":["LICENSE/x"]}"#,
    )
    .unwrap();
    std::fs::copy(
        program(&folder),
        folder.join(".update/old").join(format!("bae{EXE}")),
    )
    .unwrap();
    computer.run(&program(&folder), &["x.bae"]);
    let log = computer.hears(r#"0.2.6 Incomplete ["x.bae"]"#);
    assert_eq!(log.matches(r#"0.2.6 End ["x.bae"]"#).count(), 2, "{log}");
}

/// The step cannot begin (here: its lock cannot be opened). The BAE that ended for it is there
/// again, with the project, and nothing was changed.
#[test]
fn a_step_that_cannot_begin_leaves_nobody_without_bae() {
    let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
    releases.publish(&computer.package("0.2.7", ""), "0.2.7");
    let folder = computer.install("0.2.6");
    let before = contents(&folder);
    std::fs::create_dir_all(folder.join(".update/lock")).unwrap();
    computer.update(&program(&folder), &releases, "start");
    let log = computer.hears(r#"0.2.6 Waiting"#);
    assert!(log.contains(r#"["a project.bae"]"#), "{log}");
    assert!(!log.contains("becomes"), "{log}");
    assert_eq!(contents(&folder), before);
}

/// Started while the files are being exchanged: it waits for that and does not begin to undo it.
#[test]
fn a_start_in_the_middle_waits() {
    let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
    releases.publish(&computer.package("0.2.7", ""), "0.2.7");
    let folder = computer.install("0.2.6");
    computer.update(&program(&folder), &releases, "wait");
    let state = folder.join(".update/state.json");
    let ready = std::fs::read_to_string(&state).unwrap();
    let lock = std::fs::File::create(folder.join(".update/lock")).unwrap();
    lock.lock().unwrap();
    // (In one step, as BAE writes it.)
    let write = |text: &str| {
        let new = state.with_extension("new");
        std::fs::write(&new, text).unwrap();
        std::fs::rename(&new, &state).unwrap();
    };
    write(&ready.replace("ready", "swapping"));
    std::thread::scope(|scope| {
        scope.spawn(|| computer.run(&program(&folder), &["x.bae"]));
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(computer.log(), "", "it waits");
        write(&ready);
    });
    let log = computer.log();
    assert!(
        log.contains("0.2.6 Waiting") && !log.contains("End"),
        "{log}"
    );
}

#[test]
fn only_what_bae_signed_is_installed() {
    let computer = Computer::new();
    let folder = computer.install("0.2.6");
    let before = contents(&folder);
    let package = computer.package("0.2.7", "");
    let sig = "v0.2.7/BAE-0.2.7.zip.sig";
    type Change<'a> = Box<dyn Fn(&Releases) + 'a>;
    let cases: [(&str, &str, Change<'_>); 7] = [
        (
            "somebody else's key",
            "NotSigned",
            Box::new(|r| r.publish_as(&package, "0.2.7", "0.2.7", [8; 32])),
        ),
        (
            "an old version as the new one",
            "NotSigned",
            Box::new(|r| r.publish_as(&package, "0.2.7", "0.2.1", SEED)),
        ),
        (
            "another size in the statement",
            "NotSigned",
            Box::new(|r| {
                r.change(sig, |s| {
                    *s = String::from_utf8(s.clone())
                        .unwrap()
                        .replace("size ", "size 1")
                        .into_bytes()
                });
            }),
        ),
        (
            "no signature",
            "NoPackage",
            Box::new(|r| {
                r.files.lock().unwrap().remove(sig);
            }),
        ),
        (
            "an empty one",
            "NotSigned",
            Box::new(|r| r.change(sig, |s| s.clear())),
        ),
        (
            "another package of the same size",
            "Damaged",
            Box::new(|r| {
                r.change("v0.2.7/BAE-0.2.7.zip", |z| {
                    let middle = z.len() / 2;
                    z[middle] ^= 1;
                });
            }),
        ),
        (
            "a longer one",
            "Damaged",
            Box::new(|r| {
                r.change("v0.2.7/BAE-0.2.7.zip", |z| z.extend([0; 5000]));
            }),
        ),
    ];
    for (what, problem, change) in cases {
        let releases = Releases::new("v0.2.7");
        releases.publish(&package, "0.2.7");
        change(&releases);
        let said = computer.update(&program(&folder), &releases, "start");
        assert!(
            said.trim_end().ends_with(&format!("problem {problem}")),
            "{what}: {said}"
        );
        assert_eq!(contents(&folder), before, "{what}");
        let left = std::fs::read_dir(computer.at("downloads")).into_iter();
        let left = left.flatten().flatten().filter(|f| f.file_name() != "lock");
        let left = left.count();
        assert_eq!(left, 0, "{what}");
    }
    assert_eq!(computer.log(), "");
}

/// What differs is enough where it was made for what is installed; the whole package comes
/// where it was not, and either way it is the new version to the byte.
#[test]
fn a_small_package_is_enough_where_it_fits() {
    let releases = Releases::new("v0.2.7");
    let maker = Computer::new();
    let whole = maker.package("0.2.7", "");
    releases.publish(&whole, "0.2.7");
    let small = maker.at("BAE-0.2.7-from-0.2.6.zip");
    let (old, new) = (maker.install("0.2.6"), maker.at("package 0.2.7"));
    bae_delta::make(("0.2.6", &old), ("0.2.7", &new), &small).unwrap();
    let asked = |what: &str| {
        let asked = releases.asked.lock().unwrap();
        asked
            .iter()
            .filter(|a| a.contains(&format!("GET {what} ")))
            .count()
    };
    let paths = ["BAE-0.2.7-from-0.2.6.zip", "BAE-0.2.7.zip"]
        .map(|file| format!("/releases/download/v0.2.7/{file}"));
    type Change = fn(&Path);
    let cases: [(&str, bool, Change, [usize; 2]); 4] = [
        ("none was made", false, |_| {}, [0, 1]),
        ("as it was installed", true, |_| {}, [1, 0]),
        (
            "the user changed a file",
            true,
            |at| std::fs::write(at.join("data.bin"), "x").unwrap(),
            [1, 1],
        ),
        (
            "a file is gone",
            true,
            |at| std::fs::remove_file(at.join("ThirdPartyNotices/a.txt")).unwrap(),
            [1, 1],
        ),
    ];
    for (what, made, change, [small_ones, whole_ones]) in cases {
        if made {
            releases.publish_delta(&small, "0.2.7");
        }
        releases.asked.lock().unwrap().clear();
        let computer = Computer::new();
        let folder = computer.install("0.2.6");
        change(&folder);
        let said = computer.update(&program(&folder), &releases, "start");
        assert!(!said.contains("problem"), "{what}: {said}");
        computer.hears("step: it works");
        assert_eq!(
            paths.each_ref().map(|p| asked(p)),
            [small_ones, whole_ones],
            "{what}"
        );
        let mut files = Vec::new();
        list(&new, &mut files);
        for file in files {
            let there = folder.join(file.strip_prefix(&new).unwrap());
            assert!(
                std::fs::read(&there).unwrap() == std::fs::read(&file).unwrap(),
                "{what}: {there:?}"
            );
        }
        assert_eq!(
            std::fs::read(folder.join("Plug-ins/Mine/a.aex")).unwrap(),
            b"mine"
        );
    }
}

/// While BAE plays, renders or saves no package is asked for; then it goes on by itself.
/// A version that waits and is skipped is gone, so it is not there when BAE is closed.
#[test]
fn it_makes_room_while_bae_is_busy() {
    let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
    releases.publish(&computer.package("0.2.7", ""), "0.2.7");
    let exe = program(&computer.install("0.2.6"));
    let new = Version(0, 2, 7);
    let product = Product {
        name: "BAE".into(),
        version: Version(0, 2, 6),
        releases: vec![releases.url.clone()],
        package: "BAE-{version}.zip".into(),
        inside: None,
        program: "bae".into(),
        keys: vec![public_key(SEED)],
    };
    let dirs = bae_platform::AppDirs::under_root(computer.at("home"));
    let updater = Updater::new(product, exe.clone(), &dirs, || {});
    // `bae update`, meanwhile.
    let (key, downloads) = (to_hex(&public_key(SEED)), dirs.cache.join("updates"));
    let other = || {
        let downloads = downloads.to_str().unwrap();
        computer.run(&exe, &["update", &releases.url, &key, downloads, "wait"])
    };
    let asked = || releases.asked.lock().unwrap().join("\n");
    let until = |there: &dyn Fn(&Status) -> bool| {
        let began = Instant::now();
        while !there(&updater.status()) {
            assert!(
                began.elapsed() < Duration::from_secs(60),
                "{:?}",
                updater.status()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    updater.hold(true);
    updater.look(false, true);
    until(&|status| matches!(status, Status::Downloading { .. }));
    std::thread::sleep(Duration::from_millis(500));
    let package = "GET /releases/download/v0.2.7/BAE-0.2.7.zip ";
    assert!(!asked().contains(package));
    assert!(other().contains("problem Elsewhere"));
    updater.hold(false);
    until(&|status| *status == Status::Ready(new));
    // It is there for the other one, too.
    assert_eq!(other(), "");
    assert_eq!(asked().matches(package).count(), 1);
    updater.skip(new);
    assert_eq!(updater.status(), Status::Idle);
    assert!(updater.install(&Then::Nothing).is_err());
    // It is not named again by itself, but where the user asks for it.
    updater.look(false, true);
    until(&|status| *status == Status::Idle);
    updater.look(true, false);
    until(&|status| *status == Status::Found(new));
}

/// BPR, BAI and BPS have this code and folders like BAE's. There is a new BAE, and it is no new
/// version of theirs: nobody is asked for one, by itself or by “Check for Updates…”, and nothing
/// is downloaded or put into their folder.
#[test]
fn another_program_is_never_updated_to_bae() {
    let releases = Releases::new("v0.2.7");
    let maker = Computer::new();
    releases.publish(&maker.package("0.2.7", ""), "0.2.7");
    for name in ["bpr", "bai", "bps", "bae-cli"] {
        let computer = Computer::new();
        let folder = computer.install("0.1.0");
        let exe = folder.join(format!("{name}{EXE}"));
        std::fs::rename(program(&folder), &exe).unwrap();
        // (Somebody put them into one folder with BAE.)
        for beside in [false, true] {
            if beside {
                std::fs::copy(&exe, program(&folder)).unwrap();
            }
            let before = contents(&folder);
            let product = Product {
                version: Version(0, 1, 0),
                releases: vec![releases.url.clone()],
                package: "BAE-{version}.zip".into(),
                keys: vec![public_key(SEED)],
                ..Product::bae("0.1.0")
            };
            assert_eq!(
                bae_update::newest(&product, &exe),
                Err(Problem::NotAPackage)
            );
            let dirs = bae_platform::AppDirs::under_root(computer.at("home"));
            let updater = Updater::new(product, exe.clone(), &dirs, || {});
            for (asked, says) in [
                (false, Status::Idle),
                (
                    true,
                    Status::Failed {
                        version: None,
                        problem: Problem::NotAPackage,
                    },
                ),
            ] {
                updater.look(asked, true);
                let began = Instant::now();
                while updater.status() == Status::Looking {
                    assert!(began.elapsed() < Duration::from_secs(60));
                    std::thread::sleep(Duration::from_millis(10));
                }
                assert_eq!(updater.status(), says, "{name}, asked: {asked}");
            }
            assert_eq!(contents(&folder), before, "{name}");
            assert!(!folder.join(".update").exists(), "{name}");
        }
    }
    let asked = releases.asked.lock().unwrap();
    assert!(asked.is_empty(), "{asked:?}");
}

/// A place that does not answer, and one that has other files: the next one is asked.
#[test]
fn another_place_is_asked_when_one_does_not_have_it() {
    let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
    releases.publish(&computer.package("0.2.7", ""), "0.2.7");
    // (Signed by somebody else.)
    let false_one = Releases::new("v0.2.7");
    false_one.publish_as(&computer.package("0.2.7", ""), "0.2.7", "0.2.7", [8; 32]);
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = nobody.local_addr().unwrap().port();
    drop(nobody);
    let nobody = format!("http://127.0.0.1:{port}/releases");
    let folder = computer.install("0.2.6");
    let mut all = Releases::new("v0.2.7");
    all.url = format!("{nobody} {} {}", false_one.url, releases.url);
    let said = computer.update(&program(&folder), &all, "start");
    assert!(!said.contains("problem"), "{said}");
    computer.hears("step: it works");
}

/// In the middle of a download the first place is gone: the second goes on with the same file.
/// It says what is newest in a file.
#[test]
fn another_place_goes_on_where_one_stopped() {
    let computer = Computer::new();
    let package = computer.package("0.2.7", "");
    let (first, second) = (Releases::new("v0.2.7"), Releases::new("0.2.7"));
    for place in [&first, &second] {
        place.publish(&package, "0.2.7");
    }
    *first.cut.lock().unwrap() = Some(100_000);
    let folder = computer.install("0.2.6");
    let mut both = Releases::new("");
    both.url = format!("{} {}", first.url, second.url);
    let said = computer.update(&program(&folder), &both, "wait");
    assert!(!said.contains("problem"), "{said}");
    let asked = second.asked.lock().unwrap().join("\n").to_lowercase();
    assert!(asked.contains("range: bytes=100000-"), "{asked}");
}

/// The first place takes the call and says nothing: that costs ten seconds, once.
#[test]
fn a_place_that_says_nothing_is_left_soon() {
    let (computer, second) = (Computer::new(), Releases::new("0.2.7"));
    second.publish(&computer.package("0.2.7", ""), "0.2.7");
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let folder = computer.install("0.2.6");
    let mut both = Releases::new("");
    both.url = format!("http://127.0.0.1:{port}/releases {}", second.url);
    let began = Instant::now();
    let said = computer.update(&program(&folder), &both, "wait");
    assert!(!said.contains("problem"), "{said}");
    let took = began.elapsed();
    assert!(took < Duration::from_secs(19), "{took:?}");
}

/// What was there already is not asked for again.
#[test]
fn a_download_goes_on_where_it_stopped() {
    let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
    releases.publish(&computer.package("0.2.7", ""), "0.2.7");
    let folder = computer.install("0.2.6");
    // (curl tries a few times by itself what could be better the next time; not this.)
    *releases.cut.lock().unwrap() = Some(100_000);
    let said = computer.update(&program(&folder), &releases, "wait");
    if said.contains("problem") {
        assert!(said.contains("NoConnection"), "{said}");
        let said = computer.update(&program(&folder), &releases, "wait");
        assert!(!said.contains("problem"), "{said}");
    }
    let asked = releases.asked.lock().unwrap().join("\n").to_lowercase();
    assert!(asked.contains("range: bytes=100000-"), "{asked}");
}

#[test]
fn what_is_in_the_way_is_said() {
    let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
    releases.publish(&computer.package("0.2.7", "does not start"), "0.2.7");
    let folder = computer.install("0.2.6");
    let before = contents(&folder);
    let program = program(&folder);
    let said = computer.update(&program, &releases, "start");
    assert!(said.contains("problem DoesNotStart"), "{said}");
    // Nobody answers.
    let nobody = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let said = computer.run(
        &program,
        &[
            "update",
            &format!("http://127.0.0.1:{nobody}/releases"),
            "",
            "x",
            "start",
        ],
    );
    assert!(said.contains("problem NoConnection"), "{said}");
    // Not https, and not on this computer.
    let said = computer.run(
        &program,
        &["update", "http://example.com/releases", "", "x", "start"],
    );
    assert!(said.contains("problem NoConnection"), "{said}");
    // A page that names something else than a release.
    let other = Releases::new("nightly");
    assert!(
        computer
            .update(&program, &other, "start")
            .contains("problem NoRelease")
    );
    // Another BAE runs.
    #[cfg(any(windows, target_os = "macos"))]
    {
        let good = Releases::new("v0.2.7");
        good.publish(&computer.package("0.2.7", ""), "0.2.7");
        let mut other = Command::new(&program)
            .arg("sleep")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = other.stdout.as_mut().unwrap().read(&mut [0; 8]);
        let said = computer.update(&program, &good, "start");
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(said.contains("problem InUse(\"bae"), "{said}");
        // Closed while the other one runs, BAE says the next time why it was not installed.
        assert_eq!(computer.log(), "");
        computer.run(&program, &["x.bae"]);
        assert!(computer.log().contains("why: None"), "{}", computer.log());
        let mut other = Command::new(&program)
            .arg("sleep")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = other.stdout.as_mut().unwrap().read(&mut [0; 8]);
        computer.update(&program, &good, "nothing");
        other.kill().unwrap();
        other.wait().unwrap();
        for (said, times) in [("why: Some(InUse(\"bae", 1), ("why: None", 2)] {
            computer.run(&program, &["x.bae"]);
            let log = computer.log();
            assert_eq!(log.matches(said).count(), times, "{log}");
        }
    }
    assert_eq!(contents(&folder), before);
    // A folder of somebody else's.
    #[cfg(unix)]
    if !Command::new("id")
        .arg("-u")
        .output()
        .unwrap()
        .stdout
        .starts_with(b"0")
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::remove_dir_all(folder.join(".update"));
        let set = |mode| {
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        set(0o555);
        let said = computer.update(&program, &releases, "start");
        set(0o755);
        assert!(said.contains("problem NoPermission"), "{said}");
    }
    // A build that nobody installed.
    std::fs::remove_file(folder.join("LICENSE")).unwrap();
    let said = computer.update(&program, &releases, "start");
    assert!(said.contains("problem NotAPackage"), "{said}");
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;

    /// `BAE.app` as it is in a disk image.
    fn bundle(at: &Path, version: &str, behave: &str) {
        let contents = at.join("Contents");
        for folder in ["MacOS", "Resources"] {
            std::fs::create_dir_all(contents.join(folder)).unwrap();
        }
        std::fs::copy(
            env!("CARGO_BIN_EXE_update-probe"),
            contents.join("MacOS/bae"),
        )
        .unwrap();
        std::fs::write(contents.join("Resources/version.txt"), version).unwrap();
        std::fs::write(contents.join("Resources/behave.txt"), behave).unwrap();
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleExecutable</key><string>bae</string>\n<key>CFBundleIdentifier</key><string>test.bae.update</string>\n<key>CFBundlePackageType</key><string>APPL</string>\n<key>CFBundleShortVersionString</key>\n<string>{version}</string>\n</dict></plist>\n"
        );
        std::fs::write(contents.join("Info.plist"), plist).unwrap();
        run(
            "/usr/bin/codesign",
            &["--force", "--sign", "-", at.to_str().unwrap()],
        );
    }

    fn run(program: &str, arguments: &[&str]) {
        let out = Command::new(program).args(arguments).output().unwrap();
        assert!(
            out.status.success(),
            "{program}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn image(computer: &Computer, version: &str, behave: &str) -> PathBuf {
        let folder = computer.at(format!("image {version} {behave}").trim_end());
        bundle(&folder.join("BAE.app"), version, behave);
        let to = computer.at(&format!("image {version} {behave}.dmg"));
        run(
            "/usr/bin/hdiutil",
            &[
                "create",
                "-quiet",
                "-fs",
                "HFS+",
                "-volname",
                "BAE",
                "-srcfolder",
                folder.to_str().unwrap(),
                to.to_str().unwrap(),
            ],
        );
        to
    }

    #[test]
    fn a_bundle_is_exchanged_as_a_whole() {
        let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
        releases.publish(&image(&computer, "0.2.7", ""), "0.2.7");
        // (The user called it something else.)
        let app = computer.at("Applications/BAE 我的.app");
        bundle(&app, "0.2.6", "");
        let program = app.join("Contents/MacOS/bae");
        let said = computer.update(&program, &releases, "start");
        assert!(!said.contains("problem"), "{said}");
        let log = computer.hears("step: it works");
        assert!(log.contains(r#"0.2.7 First ["a project.bae"]"#), "{log}");
        let version = std::fs::read_to_string(app.join("Contents/Resources/version.txt"));
        assert_eq!(version.unwrap(), "0.2.7");
        run(
            "/usr/bin/codesign",
            &["--verify", "--deep", "--strict", app.to_str().unwrap()],
        );
        let marks = Command::new("/usr/bin/xattr")
            .arg("-r")
            .arg(&app)
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&marks.stdout).contains("quarantine"));
        computer.run(&program, &[]);
        let names: Vec<_> = std::fs::read_dir(computer.at("Applications"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["BAE 我的.app"]);
    }

    #[test]
    fn a_bundle_that_crashes_is_put_back() {
        let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
        releases.publish(&image(&computer, "0.2.7", "crash"), "0.2.7");
        let app = computer.at("Applications/BAE.app");
        bundle(&app, "0.2.6", "");
        computer.update(&app.join("Contents/MacOS/bae"), &releases, "start");
        computer.hears("0.2.6 WentBack");
        run(
            "/usr/bin/codesign",
            &["--verify", "--deep", "--strict", app.to_str().unwrap()],
        );
    }

    /// Opened from the disk image, or from a disk without room.
    #[test]
    fn a_bundle_that_cannot_be_exchanged_is_left() {
        let (computer, releases) = (Computer::new(), Releases::new("v0.2.7"));
        let new = image(&computer, "0.2.7", "");
        releases.publish(&new, "0.2.7");
        let old = image(&computer, "0.2.6", "");
        let at = computer.at("mounted");
        std::fs::create_dir(&at).unwrap();
        let mount = |image: &Path, how: &[&str]| {
            let mut all = vec![
                "attach",
                "-quiet",
                "-nobrowse",
                "-mountpoint",
                at.to_str().unwrap(),
                image.to_str().unwrap(),
            ];
            all.extend(how);
            run("/usr/bin/hdiutil", &all);
        };
        let unmount = || {
            run(
                "/usr/bin/hdiutil",
                &["detach", "-quiet", "-force", at.to_str().unwrap()],
            )
        };
        mount(&old, &["-readonly"]);
        let said = computer.update(&at.join("BAE.app/Contents/MacOS/bae"), &releases, "start");
        unmount();
        assert!(said.contains("problem NotInstalled"), "{said}");
        // (A few MB are left on it.)
        let small = computer.at("small.dmg");
        run(
            "/usr/bin/hdiutil",
            &[
                "create",
                "-quiet",
                "-size",
                "24m",
                "-fs",
                "HFS+",
                "-volname",
                "small",
                small.to_str().unwrap(),
            ],
        );
        mount(&small, &[]);
        bundle(&at.join("BAE.app"), "0.2.6", "");
        let said = computer.update(&at.join("BAE.app/Contents/MacOS/bae"), &releases, "start");
        unmount();
        assert!(said.contains("problem NoSpace"), "{said}");
    }
}
