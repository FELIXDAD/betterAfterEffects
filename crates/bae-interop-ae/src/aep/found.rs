//! Footage that is not where the `.aep` says and was found all the same: beside the
//! project, which was moved together with it ([`crate::relink`]). Saved in the same
//! folder it is found again. A file in another one has to say where the footage is.

use std::collections::HashMap;
use std::path::Path;

use super::write::{Chunks, children, id_in, string};
use super::{Chunk, Fields, parse_chunks, update::body};
use crate::Interchange;

/// The footage items of a project whose files were found elsewhere, by their ids: where
/// the `.aep` has the file, and where it is.
#[derive(Clone, Debug, Default)]
pub struct FoundFootage(HashMap<u32, (String, String)>);

impl FoundFootage {
    /// Of a project that was read: `file` as its `.aep` has it, `open` as it is open.
    pub fn of(file: &Interchange, open: &Interchange) -> Self {
        let files = |doc: &Interchange| -> HashMap<u32, String> {
            let assets = children(&doc.prims, "assets").iter();
            assets
                .filter_map(|t| {
                    let id = id_in(t, bae_model::AE_ID).or(id_in(t, "ae:id"))?;
                    Some((id, string(t, "file:original")?.to_owned()))
                })
                .collect()
        };
        let recorded = files(file);
        let found = files(open).into_iter().filter_map(|(id, now)| {
            let was = recorded.get(&id)?;
            (place(was) != place(&now)).then(|| (id, (was.clone(), now)))
        });
        FoundFootage(found.collect())
    }

    /// `aep` with these files where they are, to be saved as `project`; `None` when there
    /// is nothing to say. An item whose file is another one by now stays.
    pub fn placed(&self, aep: &[u8], project: &Path) -> Option<Vec<u8>> {
        if self.0.is_empty() {
            return None;
        }
        let inside = body(aep).ok()?;
        let mut out = Chunks(aep[..12].to_vec());
        let mut any = false;
        self.write(
            &parse_chunks(inside, 0).ok()?,
            None,
            project,
            &mut out,
            &mut any,
        );
        let len = u32::try_from(out.0.len() - 8).ok()?;
        out.0[4..8].copy_from_slice(&len.to_be_bytes());
        out.0.extend_from_slice(&aep[12 + inside.len()..]);
        any.then_some(out.0)
    }

    fn write(
        &self,
        chunks: &[Chunk<'_>],
        item: Option<u32>,
        project: &Path,
        out: &mut Chunks,
        any: &mut bool,
    ) {
        for c in chunks {
            let Some(kind) = c.list.as_ref() else {
                out.leaf(&c.id, c.data);
                continue;
            };
            let mut inside = Chunks::default();
            if kind == b"btdk" {
                inside.0.extend_from_slice(c.data);
            } else if kind == b"Pin "
                && let Some((was, now)) = item.and_then(|id| self.0.get(&id))
                && let Some(alias) = alias(c, was, now, project)
            {
                *any = true;
                for c in &c.children {
                    if c.is_list(b"Als2") {
                        let mut list = Chunks::default();
                        for c in &c.children {
                            let data = if c.is(b"alas") { &alias[..] } else { c.data };
                            list.leaf(&c.id, data);
                        }
                        inside.list(b"Als2", list);
                    } else if c.is(b"sspc") && c.data.len() > 115 {
                        // The file is there.
                        let mut record = c.data.to_vec();
                        record[115] = 0;
                        inside.leaf(b"sspc", &record);
                    } else {
                        self.write(std::slice::from_ref(c), item, project, &mut inside, any);
                    }
                }
            } else {
                let own = c.is_list(b"Item").then(|| c.child(b"idta")).flatten();
                let item = own.map_or(item, |d| Fields(d.data).u32(16));
                self.write(&c.children, item, project, &mut inside, any);
            }
            out.list(kind, inside);
        }
    }
}

/// `path` as it is on a Mac, where a share is a volume: the same file seen from another
/// computer is not moved.
fn place(path: &str) -> String {
    let path = path.replace('\\', "/").to_lowercase();
    match path.strip_prefix("//").and_then(|p| p.split_once('/')) {
        Some((_, share)) => format!("/volumes/{share}"),
        None => path,
    }
}

/// AE's record (`alas`) of the source `pin`, of the file `was`, with the file `now`.
fn alias(pin: &Chunk<'_>, was: &str, now: &str, project: &Path) -> Option<Vec<u8>> {
    let record = pin.list_child(b"Als2")?.child(b"alas")?.data;
    let mut json: serde_json::Value = bae_model::read_json(record).ok()?;
    let folder = json["target_is_folder"] == true;
    // Of a sequence it is the folder.
    let target = |path: &str| -> Option<String> {
        let path = path.replace('\\', "/");
        match folder {
            true => Some(path.rsplit_once('/')?.0.to_owned()),
            false => Some(path),
        }
    };
    if place(json["fullpath"].as_str()?) != place(&target(was)?) {
        return None;
    }
    let now = target(now)?;
    let project = project.to_string_lossy().replace('\\', "/");
    let parts = |path: &str| path.split('/').map(str::to_owned).collect::<Vec<_>>();
    let (from, to) = (parts(&project), parts(&now));
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    // How far up from the project's file the folder of both is, and down to the file.
    let ascends = match common {
        // (More than the root.)
        2.. => (from.len() - common, to.len() - common),
        _ => (usize::from(!folder), usize::from(!folder)),
    };
    let windows = now.as_bytes().get(1) == Some(&b':') || now.starts_with("//");
    json["ascendcount_base"] = ascends.0.into();
    json["ascendcount_target"] = ascends.1.into();
    json["platform"] = u8::from(windows).into();
    json["fullpath"] = if windows { now.replace('/', "\\") } else { now }.into();
    Some(json.to_string().into_bytes())
}
