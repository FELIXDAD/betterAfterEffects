//! Files an agent only names. The commands that take one (`item.import`, a
//! proxy, a file in another's place) want to be told what is in it, as the app
//! reads it before; an agent that gave the path alone got footage of 1 x 1
//! pixels without a length, and was told it had worked. The server reads the
//! file for it, on its own thread.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Map, Value as Json};

/// Reads the file at a path (`true`: with the image sequence it is of) as the
/// commands take it (`ImportFile` as JSON), or says why it cannot be imported.
pub type ReadFootage = Arc<dyn Fn(&Path, bool) -> Result<Json, String> + Send + Sync>;

/// Name schemars gives `bae_motion::ImportFile` in `$defs`.
const FILE_DEF: &str = "ImportFile";

/// Attributes one of which every file has that somebody looked into.
const KNOWN_BY: [&str; 4] = ["width", "duration", "has_audio", "has_video"];

/// Whether `args` may name a file for [`complete`]: asked of every call.
pub(crate) fn may_name_files(args: &Json) -> bool {
    match args {
        Json::Object(o) => {
            let is_file = |key: &str, v: &Json| match key {
                "file" => v.get("path").is_some(),
                "files" | "pictures" => v.get(0).is_some_and(|f| f.get("path").is_some()),
                _ => false,
            };
            o.iter().any(|(k, v)| is_file(k, v) || may_name_files(v))
        }
        Json::Array(all) => all.iter().any(may_name_files),
        _ => false,
    }
}

/// Fills in what is in the files that `params` of a command with this schema
/// only name. What the agent does say about one stays.
pub(crate) fn complete(schema: &Json, params: &mut Json, read: &ReadFootage) -> Result<(), String> {
    crate::timeargs::visit(schema, FILE_DEF, params, &mut |file| {
        let Json::Object(file) = file else {
            return Ok(());
        };
        let Some(path) = file.get("path").and_then(Json::as_str) else {
            return Ok(());
        };
        let empty = Map::new();
        let said = file.get("attrs").and_then(Json::as_object);
        let said = said.unwrap_or(&empty);
        if KNOWN_BY.iter().any(|attr| said.contains_key(*attr)) {
            return Ok(());
        }
        let sequence = said.get("kind").and_then(|kind| kind.get("value"));
        let sequence = sequence.is_some_and(|kind| kind == "sequence");
        let Json::Object(mut found) = read(Path::new(path), sequence)? else {
            return Ok(());
        };
        for (key, value) in std::mem::take(file) {
            match (&*key, found.get_mut(&key), value) {
                ("attrs", Some(Json::Object(attrs)), Json::Object(said)) => attrs.extend(said),
                // As it was found (a sequence by its first frame).
                ("path", Some(_), _) => {}
                (_, _, value) => {
                    found.insert(key, value);
                }
            }
        }
        *file = found;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn schema() -> Json {
        json!({
            "type": "object",
            "properties": {
                "files": {"type": "array", "items": {"$ref": "#/$defs/ImportFile"}},
                "file": {"anyOf": [{"$ref": "#/$defs/ImportFile"}, {"type": "null"}]}
            },
            "$defs": {"ImportFile": {
                "type": "object",
                "properties": {"path": {"type": "string"}, "attrs": {"type": "object"}},
                "required": ["path"]
            }}
        })
    }

    fn reader() -> ReadFootage {
        Arc::new(|path: &Path, sequence| match path.to_str() {
            Some("/gone.mp4") => Err("cannot import /gone.mp4 as footage".into()),
            Some(path) => Ok(json!({
                "path": path, "name": "read",
                "attrs": {"width": 1920, "kind": if sequence { "s" } else { "f" }, "loop": 1},
            })),
            None => unreachable!(),
        })
    }

    fn completed(mut params: Json) -> Result<Json, String> {
        assert!(may_name_files(&params), "{params}");
        complete(&schema(), &mut params, &reader()).map(|()| params)
    }

    #[test]
    fn a_file_that_is_only_named_is_read() {
        let file = json!({"path": "/a.mp4"});
        let read = json!({"path": "/a.mp4", "name": "read", "attrs": {"width": 1920, "kind": "f", "loop": 1}});
        assert_eq!(
            completed(json!({"files": [file]})).unwrap()["files"][0],
            read
        );
        assert_eq!(completed(json!({"file": file})).unwrap()["file"], read);
    }

    #[test]
    fn what_the_agent_says_stays() {
        let kind = json!({"type": "enum", "value": "sequence"});
        let file = json!({"path": "/a.png", "name": "mine", "folder": "in",
            "attrs": {"kind": kind, "loop": 3}});
        let read = completed(json!({"files": [file]})).unwrap();
        assert_eq!(
            read["files"][0],
            json!({"path": "/a.png", "name": "mine", "folder": "in",
                "attrs": {"width": 1920, "kind": kind, "loop": 3}})
        );
        // Told all of it: not read.
        let told = json!({"files": [{"path": "/gone.mp4", "attrs": {"width": 3}}]});
        assert_eq!(completed(told.clone()).unwrap(), told);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error() {
        let error = completed(json!({"files": [{"path": "/a.mp4"}, {"path": "/gone.mp4"}]}));
        assert!(error.unwrap_err().contains("/gone.mp4"));
    }

    #[test]
    fn other_calls_are_left_alone() {
        for args in [
            json!({"path": "/comps/a", "attr": "name"}),
            json!({"file": "/a.psd"}),
            json!({"assets": [{"path": "/assets/a", "file": {"relative": "a.mov"}}]}),
        ] {
            assert!(!may_name_files(&args), "{args}");
        }
    }
}
