//! `cep.fs`, and the Node `fs` stand-in built on it: the file calls a page
//! makes synchronously (a synchronous request to BAE), answered with CEP's
//! `{err, data}` and error codes. Reading is always allowed; writing only
//! when Preferences ▸ Scripting & Expressions ▸ Allow Scripts to Write Files
//! and Access Network is on, the rule BAE's scripts follow.

use std::io;
use std::path::Path;

use serde_json::{Value, json};

/// CEP's error codes (`cep.fs.ERR_*`).
pub mod err {
    pub const NO_ERROR: i32 = 0;
    pub const UNKNOWN: i32 = 1;
    pub const INVALID_PARAMS: i32 = 2;
    pub const NOT_FOUND: i32 = 3;
    pub const CANT_READ: i32 = 4;
    pub const UNSUPPORTED_ENCODING: i32 = 5;
    pub const CANT_WRITE: i32 = 6;
    pub const OUT_OF_SPACE: i32 = 7;
    pub const NOT_FILE: i32 = 8;
    pub const NOT_DIRECTORY: i32 = 9;
    pub const FILE_EXISTS: i32 = 10;
}

/// `cep.encoding.UTF8` / `cep.encoding.Base64`.
const UTF8: &str = "UTF-8";
const BASE64: &str = "Base64";

fn code(error: &io::Error, writing: bool) -> i32 {
    use io::ErrorKind::*;
    match error.kind() {
        NotFound => err::NOT_FOUND,
        PermissionDenied if writing => err::CANT_WRITE,
        PermissionDenied => err::CANT_READ,
        AlreadyExists => err::FILE_EXISTS,
        IsADirectory => err::NOT_FILE,
        NotADirectory => err::NOT_DIRECTORY,
        StorageFull => err::OUT_OF_SPACE,
        InvalidInput => err::INVALID_PARAMS,
        _ if writing => err::CANT_WRITE,
        _ => err::CANT_READ,
    }
}

fn answer(result: Result<Value, i32>) -> Value {
    match result {
        Ok(data) => json!({"err": err::NO_ERROR, "data": data}),
        Err(code) => json!({"err": code}),
    }
}

/// Runs `cep.fs.<op>` with `args` (`{path, data, encoding, from, to, mode}`).
/// `may_write`: the Preferences permission.
pub fn call(op: &str, args: &Value, may_write: bool) -> Value {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let Some(path) = text("path").or_else(|| text("from")).map(Path::new) else {
        return answer(Err(err::INVALID_PARAMS));
    };
    let encoding = text("encoding").unwrap_or(UTF8);
    let writes = matches!(
        op,
        "writeFile" | "makedir" | "rename" | "deleteFile" | "chmod"
    );
    if writes && !may_write {
        return answer(Err(err::CANT_WRITE));
    }
    let read = |e: io::Error| code(&e, false);
    let write = |e: io::Error| code(&e, true);
    answer(match op {
        "readFile" => std::fs::read(path)
            .map_err(read)
            .and_then(|bytes| match encoding {
                BASE64 => Ok(json!(base64_encode(&bytes))),
                UTF8 => Ok(json!(String::from_utf8_lossy(&bytes))),
                _ => Err(err::UNSUPPORTED_ENCODING),
            }),
        "writeFile" => {
            let data = text("data").unwrap_or("");
            let bytes = match encoding {
                BASE64 => base64_decode(data).ok_or(err::INVALID_PARAMS),
                UTF8 => Ok(data.as_bytes().to_vec()),
                _ => Err(err::UNSUPPORTED_ENCODING),
            };
            bytes.and_then(|b| std::fs::write(path, b).map_err(write).map(|()| Value::Null))
        }
        "makedir" => std::fs::create_dir_all(path)
            .map_err(write)
            .map(|()| Value::Null),
        "rename" => match text("to") {
            Some(to) if Path::new(to).exists() => Err(err::FILE_EXISTS),
            Some(to) => std::fs::rename(path, to)
                .map_err(write)
                .map(|()| Value::Null),
            None => Err(err::INVALID_PARAMS),
        },
        "readdir" => std::fs::read_dir(path).map_err(read).map(|entries| {
            let mut names: Vec<String> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            json!(names)
        }),
        "stat" => std::fs::metadata(path).map_err(read).map(|meta| {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            json!({
                "isFile": meta.is_file(),
                "isDirectory": meta.is_dir(),
                "mtime": mtime,
                "size": meta.len(),
            })
        }),
        "deleteFile" => {
            if path.is_dir() {
                Err(err::NOT_FILE)
            } else {
                std::fs::remove_file(path)
                    .map_err(write)
                    .map(|()| Value::Null)
            }
        }
        "chmod" => chmod(path, args.get("mode").and_then(Value::as_u64)).map_err(write),
        _ => Err(err::INVALID_PARAMS),
    })
}

#[cfg(unix)]
fn chmod(path: &Path, mode: Option<u64>) -> io::Result<Value> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = mode.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode as u32))?;
    Ok(Value::Null)
}

/// Windows has only the read-only flag: set when no owner write bit is.
#[cfg(not(unix))]
fn chmod(path: &Path, mode: Option<u64>) -> io::Result<Value> {
    let mode = mode.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_readonly(mode & 0o200 == 0);
    std::fs::set_permissions(path, permissions)?;
    Ok(Value::Null)
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, &b| (n << 8) | u32::from(b)) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decodes standard base64 (padding optional, whitespace ignored).
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut n, mut bits) = (0u32, 0);
    for c in text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        n = (n << 6) | ALPHABET.iter().position(|&a| a == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_round_trip_with_cep_codes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("子/a.txt");
        let path = |p: &Path| p.to_string_lossy().into_owned();
        let sub = path(&dir.path().join("子"));
        assert_eq!(
            call("makedir", &json!({"path": sub}), false)["err"],
            err::CANT_WRITE
        );
        assert_eq!(
            call("makedir", &json!({"path": sub}), true)["err"],
            err::NO_ERROR
        );
        let write = json!({"path": path(&file), "data": "你好", "encoding": "UTF-8"});
        assert_eq!(call("writeFile", &write, true)["err"], err::NO_ERROR);
        let read = call("readFile", &json!({"path": path(&file)}), false);
        assert_eq!(read, json!({"err": 0, "data": "你好"}));
        let b64 = call(
            "readFile",
            &json!({"path": path(&file), "encoding": "Base64"}),
            false,
        );
        assert_eq!(b64["data"], base64_encode("你好".as_bytes()));
        assert_eq!(
            call("readdir", &json!({"path": sub}), false)["data"],
            json!(["a.txt"])
        );
        let stat = call("stat", &json!({"path": path(&file)}), false);
        assert_eq!(
            (stat["data"]["isFile"].clone(), stat["data"]["size"].clone()),
            (json!(true), json!(6))
        );
        let missing = call(
            "readFile",
            &json!({"path": path(&dir.path().join("x"))}),
            false,
        );
        assert_eq!(missing["err"], err::NOT_FOUND);
        assert_eq!(
            call("deleteFile", &json!({"path": sub}), true)["err"],
            err::NOT_FILE
        );
        let renamed = path(&dir.path().join("b.txt"));
        let rename = json!({"from": path(&file), "to": renamed});
        assert_eq!(call("rename", &rename, true)["err"], err::NO_ERROR);
        assert_eq!(
            call("rename", &json!({"from": renamed, "to": renamed}), true)["err"],
            err::FILE_EXISTS
        );
        assert_eq!(
            call("deleteFile", &json!({"path": renamed}), true)["err"],
            err::NO_ERROR
        );
        assert_eq!(
            call("nope", &json!({"path": sub}), true)["err"],
            err::INVALID_PARAMS
        );
    }

    #[test]
    fn base64_round_trips() {
        for text in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            let encoded = base64_encode(text.as_bytes());
            assert_eq!(
                base64_decode(&encoded).unwrap(),
                text.as_bytes(),
                "{encoded}"
            );
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert!(base64_decode("not*base64").is_none());
    }
}
