//! Comps of After Effects projects a timeline shows (Dynamic Link): the
//! project is read and the comp comes over with what it shows, so the clip is
//! a pre-comp that can be opened.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bae_interop_ae::Interchange;
use bae_model::{PrimPath, PrimTree, Value};

use crate::timeline::Source;
use crate::to_comp::references;

/// The projects read so far, and which of their items are wanted.
pub(crate) struct Projects {
    /// The timeline file's folder.
    folder: PathBuf,
    /// By the path the timeline has; `None` where it could not be read.
    read: HashMap<String, Option<usize>>,
    projects: Vec<Project>,
}

struct Project {
    doc: Interchange,
    /// Items (`/comps/main`) that are shown, and what they show.
    wanted: HashSet<String>,
}

/// The containers items are in.
const CONTAINERS: [&str; 3] = ["folders", "assets", "comps"];

impl Projects {
    pub(crate) fn new(file: &Path) -> Self {
        Projects {
            folder: file.parent().unwrap_or(Path::new("")).to_owned(),
            read: HashMap::new(),
            projects: Vec::new(),
        }
    }

    /// The path the comp has in the document the timeline becomes: the one
    /// numbered `id`, or named `name`.
    pub(crate) fn comp(&mut self, source: &Source, name: &str, id: u32) -> Option<PrimPath> {
        let at = source.path.clone()?;
        let number = match self.read.get(&at) {
            Some(n) => *n,
            None => {
                let doc = self.find(source);
                let n = doc.map(|doc| {
                    self.projects.push(Project {
                        doc,
                        wanted: HashSet::new(),
                    });
                    self.projects.len() - 1
                });
                self.read.insert(at, n);
                n
            }
        }?;
        let project = &mut self.projects[number];
        let comps = &project.doc.root("comps")?.children;
        let value = |t: &PrimTree, a: &str| t.spec.attrs.get(a)?.value.clone();
        let numbered =
            |t: &&PrimTree| id > 0 && value(t, bae_model::AE_ID) == Some(Value::Int(i64::from(id)));
        let named = |t: &&PrimTree| value(t, "name").as_ref().and_then(Value::as_str) == Some(name);
        // (Copied into another project, a comp keeps its name, not its number.)
        let both = |t: &&PrimTree| numbered(t) && named(t);
        let comp = comps.iter().find(both).or_else(|| comps.iter().find(named));
        let comp = comp.or_else(|| comps.iter().find(numbered))?.name.clone();
        project.want(format!("/comps/{comp}"));
        PrimPath::new(&format!("/comps/{}", renamed(number, &comp))).ok()
    }

    /// The project's file: where it was, or from the timeline's folder.
    fn find(&self, source: &Source) -> Option<Interchange> {
        let path = source.path.as_deref()?;
        let name = path.rsplit(['/', '\\']).next()?;
        let relative = source.relative.as_deref().map(|r| r.replace('\\', "/"));
        let places = [
            Some(PathBuf::from(path)),
            relative.map(|r| self.folder.join(r)),
            Some(self.folder.join(name)),
        ];
        let mut places = places.into_iter().flatten();
        places.find_map(|p| bae_interop_ae::read_project(&p).ok())
    }

    /// Puts what is wanted next to the timeline's own `folders`, `assets` and
    /// `comps`.
    pub(crate) fn into_document(self, trees: &mut [Vec<PrimTree>; 3], doc: &mut Interchange) {
        for (number, project) in self.projects.into_iter().enumerate() {
            let Project { doc: own, wanted } = project;
            for root in own.prims {
                let Some(i) = CONTAINERS.iter().position(|c| *c == root.name) else {
                    continue;
                };
                for mut t in root.children {
                    if wanted.contains(&format!("/{}/{}", root.name, t.name)) {
                        t.name = renamed(number, &t.name);
                        point_to(&mut t, number);
                        trees[i].push(t);
                    }
                }
            }
            for mut e in own.assets {
                if wanted.contains(&e.prim) {
                    e.prim = moved(number, &e.prim).unwrap_or(e.prim);
                    doc.assets.push(e);
                }
            }
            let kept = own.report.unsupported.into_iter().filter_map(|mut r| {
                let path = r.path.take()?;
                let item: Vec<&str> = path.split('/').take(3).collect();
                if !wanted.contains(&item.join("/")) {
                    return None;
                }
                r.path = moved(number, &path);
                Some(r)
            });
            doc.report.unsupported.extend(kept);
        }
    }
}

impl Project {
    fn want(&mut self, item: String) {
        let mut open = vec![item];
        while let Some(item) = open.pop() {
            if !self.wanted.insert(item.clone()) {
                continue;
            }
            let mut parts = item.split('/').skip(1);
            let (root, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let tree = self.doc.root(root);
            let tree = tree.and_then(|r| r.children.iter().find(|t| t.name == name));
            if let Some(t) = tree {
                let mut found = HashSet::new();
                references(t, &mut found);
                open.extend(found);
            }
        }
    }
}

fn renamed(project: usize, name: &str) -> String {
    format!("ae{}_{name}", project + 1)
}

/// `/comps/main/layers/a` where the comp is now.
fn moved(project: usize, path: &str) -> Option<String> {
    let mut parts: Vec<String> = path.split('/').map(str::to_owned).collect();
    if !CONTAINERS.contains(&parts.get(1)?.as_str()) {
        return None;
    }
    let name = parts.get_mut(2)?;
    *name = renamed(project, name);
    Some(parts.join("/"))
}

fn point_to(t: &mut PrimTree, project: usize) {
    let fix = |v: &mut Value| {
        if let Value::PrimRef(p) | Value::AssetRef(p) = v
            && let Some(m) = moved(project, p.as_str())
            && let Ok(m) = PrimPath::new(&m)
        {
            *p = m;
        }
    };
    for (_, a) in t.spec.attrs.iter_mut() {
        a.value.iter_mut().for_each(fix);
        a.keyframes.values_mut().for_each(|k| fix(&mut k.value));
    }
    for c in &mut t.children {
        point_to(c, project);
    }
}
