//! The files and folders of the page's Node `fs` beyond what `cep.fs` has: Node's rules (an
//! existing file is renamed over, `rm` takes a folder only with `recursive`), and its names
//! for errors.

use std::fs::{self, File, FileTimes, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// Node's name of `error`.
pub fn code(error: &io::Error) -> &'static str {
    use io::ErrorKind::*;
    match error.kind() {
        NotFound => "ENOENT",
        PermissionDenied => "EACCES",
        AlreadyExists => "EEXIST",
        NotADirectory => "ENOTDIR",
        IsADirectory => "EISDIR",
        DirectoryNotEmpty => "ENOTEMPTY",
        CrossesDevices => "EXDEV",
        ReadOnlyFilesystem => "EROFS",
        ResourceBusy => "EBUSY",
        StorageFull => "ENOSPC",
        InvalidInput | InvalidFilename => "EINVAL",
        _ => "EIO",
    }
}

/// Runs `fs.<op>` with `args`: `{data}`, or `{err}` with Node's name of the error.
pub fn call(op: &str, args: &Value) -> Value {
    match run(op, args) {
        Ok(data) => json!({ "data": data }),
        Err(err) => json!({ "err": err }),
    }
}

fn run(op: &str, args: &Value) -> Result<Value, &'static str> {
    let is = |key: &str| args[key] == true;
    let place = |key: &str| args[key].as_str().map(Path::new).ok_or("EINVAL");
    let path = place("path")?;
    let done = |result: io::Result<()>| result.map(|()| Value::Null).map_err(|e| code(&e));
    match op {
        "mkdir" if is("recursive") => made(path).map_err(|e| code(&e)),
        "mkdir" => done(fs::create_dir(path)),
        "mkdtemp" => new_folder(path).map_err(|e| code(&e)),
        "rmdir" => done(fs::remove_dir(path)),
        "rm" => remove(path, is("recursive"), is("force")),
        "rename" => done(fs::rename(path, place("to")?)),
        "copyFile" => copy_file(path, place("to")?, is("exclusive")).map(|()| Value::Null),
        "cp" => {
            let how = Copying {
                recursive: is("recursive"),
                keep: args["force"] == false,
                fail_if_there: is("errorOnExist"),
            };
            copy(path, place("to")?, &how).map(|()| Value::Null)
        }
        "readdir" => {
            let mut entries = Vec::new();
            list(path, "", is("recursive"), &mut entries).map_err(|e| code(&e))?;
            Ok(Value::Array(entries))
        }
        "stat" => fs::metadata(path).map(|m| about(&m)).map_err(|e| code(&e)),
        "lstat" => fs::symlink_metadata(path)
            .map(|m| about(&m))
            .map_err(|e| code(&e)),
        "access" => access(path, args["mode"].as_u64().unwrap_or(0)).map(|()| Value::Null),
        // (Node changes the owner of nothing on Windows, and says it did.)
        "chown" | "lchown" => {
            #[cfg(unix)]
            {
                let id = |name: &str| args[name].as_u64().and_then(|id| u32::try_from(id).ok());
                let change = match op {
                    "chown" => std::os::unix::fs::chown,
                    _ => std::os::unix::fs::lchown,
                };
                done(change(path, id("uid"), id("gid")))
            }
            #[cfg(not(unix))]
            Ok(Value::Null)
        }
        "chmod" => {
            let mode = args["mode"].as_u64();
            crate::fs::chmod(path, mode).map_err(|e| code(&e))
        }
        "utimes" => done(set_times(path, &args["atime"], &args["mtime"])),
        "truncate" => {
            let length = args["length"].as_u64().ok_or("EINVAL")?;
            let file = OpenOptions::new().write(true).open(path);
            done(file.and_then(|file| file.set_len(length)))
        }
        "realpath" => fs::canonicalize(path)
            .map(|p| json!(plain(p)))
            .map_err(|e| code(&e)),
        "readlink" => fs::read_link(path)
            .map(|p| json!(plain(p)))
            .map_err(|e| code(&e)),
        "symlink" => done(link_to(place("target")?, path, args["type"].as_str())),
        "link" => done(fs::hard_link(place("target")?, path)),
        _ => Err("ENOSYS"),
    }
}

/// A path as programs write it: Windows' own prefix for long ones off.
fn plain(path: PathBuf) -> String {
    let text = path.to_string_lossy().into_owned();
    match text.strip_prefix(r"\\?\") {
        Some(share) if share.starts_with(r"UNC\") => format!(r"\\{}", &share[4..]),
        Some(plain) => plain.to_owned(),
        None => text,
    }
}

/// Makes `path` and the folders above it: the first one that was not there.
fn made(path: &Path) -> io::Result<Value> {
    let first = path.ancestors().take_while(|p| !p.exists()).last();
    fs::create_dir_all(path)?;
    // (An empty one is the folder a relative path begins in.)
    let first = first.filter(|p| !p.as_os_str().is_empty());
    Ok(first.map_or(Value::Null, |p| json!(p.to_string_lossy())))
}

/// Makes a folder of a new name that begins like `prefix`.
fn new_folder(prefix: &Path) -> io::Result<Value> {
    use std::hash::{BuildHasher as _, RandomState};
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    loop {
        let mut random = RandomState::new().hash_one(prefix);
        let mut name = prefix.as_os_str().to_owned();
        for _ in 0..6 {
            let letter = LETTERS[(random % LETTERS.len() as u64) as usize];
            name.push(char::from(letter).to_string());
            random /= LETTERS.len() as u64;
        }
        match fs::create_dir(&name) {
            Ok(()) => return Ok(json!(name.to_string_lossy())),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

fn remove(path: &Path, recursive: bool, force: bool) -> Result<Value, &'static str> {
    let about = match fs::symlink_metadata(path) {
        Ok(about) => about,
        Err(e) if force && e.kind() == io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(e) => return Err(code(&e)),
    };
    let done = if about.is_dir() {
        if !recursive {
            return Err("ERR_FS_EISDIR");
        }
        fs::remove_dir_all(path)
    } else {
        // (Windows keeps a link to a folder as a folder.)
        fs::remove_file(path).or_else(|e| match about.is_symlink() {
            true => fs::remove_dir(path),
            false => Err(e),
        })
    };
    done.map(|()| Value::Null).map_err(|e| code(&e))
}

fn copy_file(from: &Path, to: &Path, exclusive: bool) -> Result<(), &'static str> {
    if exclusive && to.exists() {
        return Err("EEXIST");
    }
    if from.is_dir() {
        return Err("EISDIR");
    }
    fs::copy(from, to).map(drop).map_err(|e| code(&e))
}

/// The options of `fs.cp`.
struct Copying {
    recursive: bool,
    /// What is there stays (`force: false`).
    keep: bool,
    fail_if_there: bool,
}

fn copy(from: &Path, to: &Path, how: &Copying) -> Result<(), &'static str> {
    let io = |e: io::Error| code(&e);
    if from.metadata().map_err(io)?.is_dir() {
        if !how.recursive {
            return Err("ERR_FS_EISDIR");
        }
        // A folder is not copied into itself: that has no end.
        let inside = fs::canonicalize(from).map_err(io)?;
        let mut above = to.ancestors().filter_map(|p| fs::canonicalize(p).ok());
        if above.next().is_some_and(|to| to.starts_with(&inside)) {
            return Err("EINVAL");
        }
        fs::create_dir_all(to).map_err(io)?;
        for entry in fs::read_dir(from).map_err(io)? {
            let entry = entry.map_err(io)?;
            copy(&entry.path(), &to.join(entry.file_name()), how)?;
        }
        return Ok(());
    }
    if how.keep && to.exists() {
        return match how.fail_if_there {
            true => Err("ERR_FS_CP_EEXIST"),
            false => Ok(()),
        };
    }
    if let Some(folder) = to.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(folder).map_err(io)?;
    }
    fs::copy(from, to).map(drop).map_err(io)
}

fn kind(kind: fs::FileType) -> &'static str {
    if kind.is_symlink() {
        "link"
    } else if kind.is_dir() {
        "dir"
    } else if kind.is_file() {
        "file"
    } else {
        "other"
    }
}

/// The entries of `folder` by name; with `recursive` those of the folders in it too, after
/// each. `parent` is where they are, from the folder asked for.
fn list(folder: &Path, parent: &str, recursive: bool, to: &mut Vec<Value>) -> io::Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let what = entry.file_type().map_or("other", kind);
        to.push(json!({"name": name, "parent": parent, "kind": what}));
        if recursive && what == "dir" {
            let inside = match parent {
                "" => name,
                parent => format!("{parent}{}{name}", std::path::MAIN_SEPARATOR),
            };
            list(&entry.path(), &inside, true, to)?;
        }
    }
    Ok(())
}

/// Milliseconds since 1970, before it less than 0.
fn ms(time: io::Result<SystemTime>) -> Option<f64> {
    let time = time.ok()?;
    Some(match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_secs_f64() * 1000.0,
        Err(before) => before.duration().as_secs_f64() * -1000.0,
    })
}

/// What `fs.Stats` is made of.
pub(crate) fn about(about: &Metadata) -> Value {
    let modified = ms(about.modified()).unwrap_or(0.0);
    let born = ms(about.created()).unwrap_or(modified);
    #[cfg(unix)]
    let (mode, changed, unix) = {
        use std::os::unix::fs::MetadataExt as _;
        let changed = about.ctime() as f64 * 1000.0 + about.ctime_nsec() as f64 / 1e6;
        let unix = json!({
            "dev": about.dev(), "ino": about.ino(), "nlink": about.nlink(),
            "uid": about.uid(), "gid": about.gid(), "blksize": about.blksize(),
            "blocks": about.blocks(),
        });
        (about.mode(), changed, unix)
    };
    #[cfg(not(unix))]
    let (mode, changed, unix) = {
        let kind = match kind(about.file_type()) {
            "dir" => 0o040_000,
            "link" => 0o120_000,
            _ => 0o100_000,
        };
        let writes = if about.permissions().readonly() {
            0
        } else {
            0o222
        };
        (kind | 0o444 | writes, modified, Value::Null)
    };
    json!({
        "kind": kind(about.file_type()),
        "size": about.len(),
        "mode": mode,
        "atime": ms(about.accessed()).unwrap_or(modified),
        "mtime": modified,
        "ctime": changed,
        "birthtime": born,
        "unix": unix,
    })
}

/// Whether `path` is there and can be written into (2) or run (1), as far as its
/// permissions say.
fn access(path: &Path, mode: u64) -> Result<(), &'static str> {
    let about = path.metadata().map_err(|e| code(&e))?;
    // (A folder's flag says nothing of what is in it on Windows.)
    let may_write = !about.permissions().readonly() || (cfg!(windows) && about.is_dir());
    #[cfg(unix)]
    let may_run = std::os::unix::fs::PermissionsExt::mode(&about.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let may_run = true;
    match (mode & 2 == 0 || may_write) && (mode & 1 == 0 || may_run) {
        true => Ok(()),
        false => Err("EACCES"),
    }
}

/// `atime` and `mtime` in seconds since 1970.
pub(crate) fn times(atime: &Value, mtime: &Value) -> io::Result<FileTimes> {
    let time = |seconds: &Value| {
        let seconds = seconds.as_f64().filter(|s| s.is_finite());
        let seconds = seconds.ok_or(io::ErrorKind::InvalidInput)?;
        let away = Duration::try_from_secs_f64(seconds.abs());
        let away = away.map_err(|_| io::ErrorKind::InvalidInput)?;
        let time = match seconds < 0.0 {
            true => UNIX_EPOCH.checked_sub(away),
            false => UNIX_EPOCH.checked_add(away),
        };
        time.ok_or(io::Error::from(io::ErrorKind::InvalidInput))
    };
    Ok(FileTimes::new()
        .set_accessed(time(atime)?)
        .set_modified(time(mtime)?))
}

fn set_times(path: &Path, atime: &Value, mtime: &Value) -> io::Result<()> {
    let times = times(atime, mtime)?;
    // (A folder is opened to read, which is enough on macOS.)
    let file = match path.is_dir() {
        true => File::open(path)?,
        false => OpenOptions::new().write(true).open(path)?,
    };
    file.set_times(times)
}

#[cfg(unix)]
fn link_to(target: &Path, path: &Path, _: Option<&str>) -> io::Result<()> {
    std::os::unix::fs::symlink(target, path)
}

/// Windows asks which kind of link it is: as Node, what the target is when nobody says.
#[cfg(windows)]
fn link_to(target: &Path, path: &Path, kind: Option<&str>) -> io::Result<()> {
    let folder = match kind {
        Some(kind) => kind != "file",
        None => path.parent().unwrap_or(Path::new("")).join(target).is_dir(),
    };
    match folder {
        true => std::os::windows::fs::symlink_dir(target, path),
        false => std::os::windows::fs::symlink_file(target, path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder with `files`, and what `call` says of paths in it.
    struct In(tempfile::TempDir);

    impl In {
        fn new(files: &[&str]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            for file in files {
                let file = folder.path().join(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, "text").unwrap();
            }
            In(folder)
        }

        fn path(&self, name: &str) -> String {
            self.0.path().join(name).to_string_lossy().into_owned()
        }

        fn has(&self, name: &str) -> bool {
            self.0.path().join(name).exists()
        }

        /// `op` on `name`, `more` added to its arguments.
        fn call(&self, op: &str, name: &str, more: Value) -> Result<Value, String> {
            let mut args = json!({"path": self.path(name)});
            for (key, value) in more.as_object().unwrap() {
                args[key] = value.clone();
            }
            let said = call(op, &args);
            match said["err"].as_str() {
                Some(err) => Err(err.to_owned()),
                None => Ok(said["data"].clone()),
            }
        }
    }

    fn failed(err: &str) -> Result<Value, String> {
        Err(err.to_owned())
    }

    const DONE: Result<Value, String> = Ok(Value::Null);

    #[test]
    fn folders_and_files_are_removed_as_node_removes_them() {
        let it = In::new(&["full/sub/a.txt", "b.txt"]);
        assert_eq!(it.call("rmdir", "none", json!({})), failed("ENOENT"));
        assert_eq!(it.call("rmdir", "full", json!({})), failed("ENOTEMPTY"));
        assert_eq!(it.call("mkdir", "empty", json!({})), DONE);
        assert_eq!(it.call("mkdir", "empty", json!({})), failed("EEXIST"));
        assert_eq!(it.call("rmdir", "empty", json!({})), DONE);
        assert_eq!(it.call("rm", "full", json!({})), failed("ERR_FS_EISDIR"));
        assert_eq!(it.call("rm", "none", json!({})), failed("ENOENT"));
        assert_eq!(it.call("rm", "none", json!({"force": true})), DONE);
        assert_eq!(it.call("rm", "b.txt", json!({})), DONE);
        assert_eq!(it.call("rm", "full", json!({"recursive": true})), DONE);
        assert_eq!(fs::read_dir(it.0.path()).unwrap().count(), 0);
    }

    #[test]
    fn folders_are_made_with_those_above_and_with_new_names() {
        let it = In::new(&["a.txt"]);
        assert_eq!(it.call("mkdir", "x/y", json!({})), failed("ENOENT"));
        let made = it.call("mkdir", "x/y/z", json!({"recursive": true}));
        assert_eq!(made, Ok(json!(it.path("x"))));
        assert_eq!(it.call("mkdir", "x/y", json!({"recursive": true})), DONE);
        let [one, two] = [(); 2].map(|()| it.call("mkdtemp", "tmp-", json!({})).unwrap());
        assert_ne!(one, two);
        for folder in [one, two] {
            let folder = folder.as_str().unwrap();
            assert_eq!(folder.len(), it.path("tmp-").len() + 6);
            assert!(folder.starts_with(&it.path("tmp-")) && Path::new(folder).is_dir());
        }
    }

    #[test]
    fn files_are_copied_and_renamed_over_others() {
        let it = In::new(&["from/a.txt", "from/sub/b.txt", "c.txt"]);
        fs::write(it.path("c.txt"), "other").unwrap();
        let to = |name: &str| json!({"to": it.path(name)});
        let exclusive = json!({"to": it.path("c.txt"), "exclusive": true});
        assert_eq!(
            it.call("copyFile", "from/a.txt", exclusive),
            failed("EEXIST")
        );
        assert_eq!(it.call("copyFile", "from/a.txt", to("c.txt")), DONE);
        assert_eq!(fs::read_to_string(it.path("c.txt")).unwrap(), "text");
        fs::write(it.path("c.txt"), "other").unwrap();
        assert_eq!(it.call("rename", "c.txt", to("from/a.txt")), DONE);
        assert_eq!(fs::read_to_string(it.path("from/a.txt")).unwrap(), "other");

        assert_eq!(it.call("cp", "from", to("copy")), failed("ERR_FS_EISDIR"));
        let all = |to: &str| json!({"to": it.path(to), "recursive": true});
        assert_eq!(it.call("cp", "from", all("from/in")), failed("EINVAL"));
        assert_eq!(it.call("cp", "from", all("copy")), DONE);
        assert!(it.has("copy/a.txt") && it.has("copy/sub/b.txt"));
        fs::write(it.path("copy/a.txt"), "mine").unwrap();
        let kept = json!({"to": it.path("copy"), "recursive": true, "force": false});
        assert_eq!(it.call("cp", "from", kept), DONE);
        assert_eq!(fs::read_to_string(it.path("copy/a.txt")).unwrap(), "mine");
    }

    #[test]
    fn a_folder_lists_what_is_in_it() {
        let it = In::new(&["b.txt", "a/c.txt"]);
        let entry = |name, parent, kind| json!({"name": name, "parent": parent, "kind": kind});
        let (a, b) = (entry("a", "", "dir"), entry("b.txt", "", "file"));
        assert_eq!(it.call("readdir", "", json!({})), Ok(json!([a, b])));
        let c = entry("c.txt", "a", "file");
        let all = it.call("readdir", "", json!({"recursive": true}));
        assert_eq!(all, Ok(json!([a, c, b])));
        assert_eq!(it.call("readdir", "none", json!({})), failed("ENOENT"));
    }

    #[test]
    fn times_sizes_and_permissions_are_read_and_set() {
        let it = In::new(&["a.txt"]);
        let times = json!({"atime": 1_000_000_000.5, "mtime": 1_200_000_000});
        assert_eq!(it.call("utimes", "a.txt", times), DONE);
        assert_eq!(it.call("truncate", "a.txt", json!({"length": 2})), DONE);
        let times = json!({"atime": 1_000_000_000.5, "mtime": 1_200_000_000});
        assert_eq!(it.call("utimes", "a.txt", times), DONE);
        let about = it.call("stat", "a.txt", json!({})).unwrap();
        assert_eq!(about["kind"], "file");
        assert_eq!(
            (&about["size"], &about["mtime"]),
            (&json!(2), &json!(1.2e12))
        );
        assert_eq!(about["mode"].as_u64().unwrap() & 0o170_000, 0o100_000);
        assert_eq!(it.call("access", "a.txt", json!({"mode": 2})), DONE);
        assert_eq!(it.call("chmod", "a.txt", json!({"mode": 0o444})), DONE);
        assert_eq!(it.call("access", "a.txt", json!({"mode": 4})), DONE);
        assert_eq!(
            it.call("access", "a.txt", json!({"mode": 2})),
            failed("EACCES")
        );
        assert_eq!(it.call("chmod", "a.txt", json!({"mode": 0o644})), DONE);
        assert_eq!(it.call("access", "none", json!({})), failed("ENOENT"));
        assert_eq!(it.call("nothing", "a.txt", json!({})), failed("ENOSYS"));
    }

    /// (Windows lets only some users make links.)
    #[cfg(unix)]
    #[test]
    fn links_are_seen_and_removed_without_what_they_point_to() {
        let it = In::new(&["folder/a.txt"]);
        let target = json!({"target": "folder"});
        assert_eq!(it.call("symlink", "link", target), DONE);
        assert_eq!(it.call("readlink", "link", json!({})), Ok(json!("folder")));
        assert_eq!(it.call("lstat", "link", json!({})).unwrap()["kind"], "link");
        assert_eq!(it.call("stat", "link", json!({})).unwrap()["kind"], "dir");
        let real = |name| it.call("realpath", name, json!({})).unwrap();
        assert_eq!(real("link/a.txt"), real("folder/a.txt"));
        assert_eq!(it.call("rm", "link", json!({"recursive": true})), DONE);
        assert!(!it.has("link") && it.has("folder/a.txt"));
    }

    #[test]
    fn paths_are_plain() {
        for (path, is) in [
            (r"\\?\C:\a", r"C:\a"),
            (r"\\?\UNC\server\share\a", r"\\server\share\a"),
            ("/a/b", "/a/b"),
        ] {
            assert_eq!(plain(path.into()), is);
        }
    }
}
