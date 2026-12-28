//! Node file descriptors are scoped to the requesting WebView, never OS
//! handle numbers. Dropping the view or navigating away closes every file.
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::files::about;
use crate::fs::{base64_decode, base64_encode};

#[derive(Default)]
pub struct Descriptors(Mutex<HashMap<u32, File>>);

fn code(error: io::Error) -> &'static str {
    crate::files::code(&error)
}

fn open(args: &Value) -> Result<File, &'static str> {
    let path = args["path"].as_str().ok_or("EINVAL")?;
    if args["read"] != true && args["write"] != true {
        return Err("EINVAL");
    }
    let mut opts = OpenOptions::new();
    opts.read(args["read"] == true)
        .write(args["write"] == true)
        .create(args["create"] == true)
        .create_new(args["exclusive"] == true)
        .truncate(args["truncate"] == true)
        .append(args["append"] == true);
    #[cfg(unix)]
    if let Some(mode) = args["mode"].as_u64() {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(mode as u32);
    }
    opts.open(path).map_err(code)
}

// Node uses a null position for sequential I/O. Explicit positions must
// leave the cursor untouched, including when the operation fails.
fn at<T>(
    file: &mut File,
    position: &Value,
    f: impl FnOnce(&mut File) -> io::Result<T>,
) -> Result<T, &'static str> {
    if position.is_null() {
        return f(file).map_err(code);
    }
    let pos = position.as_u64().ok_or("EINVAL")?;
    let previous = file.stream_position().map_err(code)?;
    file.seek(SeekFrom::Start(pos)).map_err(code)?;
    let result = f(file);
    file.seek(SeekFrom::Start(previous)).map_err(code)?;
    result.map_err(code)
}

impl Descriptors {
    pub fn call(&self, op: &str, args: &Value) -> Value {
        match self.run(op, args) {
            Ok(data) => json!({"data":data}),
            Err(err) => json!({"err":err}),
        }
    }

    fn run(&self, op: &str, args: &Value) -> Result<Value, &'static str> {
        let mut files = self.0.lock().unwrap();
        if op == "reset" {
            files.clear();
            return Ok(Value::Null);
        }
        if op == "open" {
            let fd = (3..259).find(|n| !files.contains_key(n)).ok_or("EMFILE")?;
            files.insert(fd, open(args)?);
            return Ok(json!(fd));
        }
        let fd = args["fd"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or("EBADF")?;
        if op == "close" {
            files.remove(&fd).ok_or("EBADF")?;
            return Ok(Value::Null);
        }
        let file = files.get_mut(&fd).ok_or("EBADF")?;
        match op {
            "stat" => file.metadata().map(|m| about(&m)).map_err(code),
            "read" => {
                // A read may return fewer bytes than requested. Bound the
                // temporary allocation even for a large caller buffer.
                let length = args["length"].as_u64().ok_or("EINVAL")?.min(1024 * 1024) as usize;
                let mut data = vec![0; length];
                let n = at(file, &args["position"], |f| f.read(&mut data))?;
                Ok(json!(base64_encode(&data[..n])))
            }
            "write" => {
                let data = args["data"]
                    .as_str()
                    .and_then(base64_decode)
                    .ok_or("EINVAL")?;
                at(file, &args["position"], |f| f.write_all(&data))?;
                Ok(json!(data.len()))
            }
            "sync" => file.sync_all().map(|_| Value::Null).map_err(code),
            "truncate" => file
                .set_len(args["length"].as_u64().ok_or("EINVAL")?)
                .map(|_| Value::Null)
                .map_err(code),
            "chmod" => {
                let mode = args["mode"].as_u64().ok_or("EINVAL")?;
                let about = file.metadata().map_err(code)?;
                file.set_permissions(crate::fs::permissions(&about, mode))
                    .map(|_| Value::Null)
                    .map_err(code)
            }
            "utimes" => crate::files::times(&args["atime"], &args["mtime"])
                .and_then(|times| file.set_times(times))
                .map(|_| Value::Null)
                .map_err(code),
            // (As for a path: nothing on Windows.)
            "chown" => {
                #[cfg(unix)]
                {
                    let id = |name: &str| args[name].as_u64().and_then(|id| u32::try_from(id).ok());
                    std::os::unix::fs::fchown(&*file, id("uid"), id("gid")).map_err(code)?;
                }
                Ok(Value::Null)
            }
            _ => Err("ERR_METHOD_NOT_IMPLEMENTED"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn descriptors_are_private_and_positioned_io_preserves_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("中文.bin");
        let page = Descriptors::default();
        let options = json!({"path":path,"read":true,"write":true,"exclusive":true});
        let fd = page.call("open", &options)["data"].clone();
        assert_eq!(fd, 3);
        assert_eq!(page.call("open", &options)["err"], "EEXIST");
        let handle = json!({"fd":fd});
        assert_eq!(Descriptors::default().call("stat", &handle)["err"], "EBADF");
        for (bytes, position) in [(&[1, 2][..], None), (&[8][..], Some(0)), (&[3][..], None)] {
            let args = json!({"fd":fd,"data":base64_encode(bytes),"position":position});
            assert_eq!(page.call("write", &args)["data"], bytes.len());
        }
        assert_eq!(page.call("stat", &handle)["data"]["size"], 3);
        assert_eq!(
            page.call("read", &json!({"fd":fd,"length":10,"position":0}))["data"],
            base64_encode(&[8, 2, 3])
        );
        assert_eq!(page.call("read", &json!({"fd":fd,"length":1}))["data"], "");
        assert!(page.call("close", &handle)["err"].is_null());
        assert_eq!(page.call("close", &handle)["err"], "EBADF");
        let second = page.call("open", &json!({"path":path,"read":true}));
        page.call("reset", &Value::Null);
        assert_eq!(
            page.call("stat", &json!({"fd":second["data"]}))["err"],
            "EBADF"
        );
    }
}
