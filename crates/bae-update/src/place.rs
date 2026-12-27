//! Where BAE is installed, and where the new version waits beside it: on the same disk, so
//! that putting it in place is a matter of names.

use std::path::{Path, PathBuf};

use crate::{Problem, Product};

/// How the files of an installation are exchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A folder with the program in it: file by file, what else is there stays.
    Folder,
    /// A Mac's `BAE.app`: as a whole.
    Bundle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub kind: Kind,
    /// The folder, or the bundle.
    pub root: PathBuf,
    /// Where the new version is unpacked and the old one kept.
    pub waiting: PathBuf,
}

/// The program in an installation, or in a new version that waits.
pub(crate) fn program_in(kind: Kind, root: &Path, program: &str) -> PathBuf {
    match kind {
        Kind::Folder => root.join(format!("{program}{}", std::env::consts::EXE_SUFFIX)),
        Kind::Bundle => root.join("Contents/MacOS").join(program),
    }
}

impl Place {
    /// The installation `exe` is the program of.
    pub fn of(product: &Product, exe: &Path) -> Result<Self, Problem> {
        let exe = bae_platform::process::real_path(exe).unwrap_or_else(|| exe.to_owned());
        let folder = exe.parent().ok_or(Problem::NotAPackage)?;
        let bundle = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"));
        let place = match bundle {
            Some(root) => Place {
                kind: Kind::Bundle,
                root: root.to_owned(),
                waiting: root
                    .parent()
                    .ok_or(Problem::NotAPackage)?
                    .join(format!(".{}-update", product.name)),
            },
            // (A build in `target` has no licence beside it.)
            None if folder.join("LICENSE").is_file()
                && folder.join("ThirdPartyNotices").is_dir() =>
            {
                Place {
                    kind: Kind::Folder,
                    root: folder.to_owned(),
                    waiting: folder.join(".update"),
                }
            }
            None => return Err(Problem::NotAPackage),
        };
        if place.program(product) != exe {
            return Err(Problem::NotAPackage);
        }
        // Where macOS runs a program from that was not moved since it was downloaded.
        if exe
            .components()
            .any(|c| c.as_os_str() == "AppTranslocation")
        {
            return Err(Problem::NotInstalled);
        }
        Ok(place)
    }

    pub fn program(&self, product: &Product) -> PathBuf {
        program_in(self.kind, &self.root, &product.program)
    }

    /// The new version, unpacked.
    pub(crate) fn fresh(&self) -> PathBuf {
        self.waiting.join("new")
    }

    /// The files of the old one ([`Kind::Folder`]).
    pub(crate) fn kept(&self) -> PathBuf {
        self.waiting.join("old")
    }

    /// The new version's root in [`Self::new`].
    pub(crate) fn new_root(&self) -> PathBuf {
        match self.kind {
            Kind::Folder => self.fresh(),
            Kind::Bundle => self.fresh().join(self.root.file_name().unwrap_or_default()),
        }
    }

    /// Makes [`Self::waiting`]: whether this user may change the installation.
    pub(crate) fn prepare(&self) -> Result<(), Problem> {
        let in_root = self.root.join(".update-try");
        let tried = std::fs::create_dir_all(&self.waiting).and_then(|()| match self.kind {
            // (Files in it are replaced, not only added.)
            Kind::Folder => {
                std::fs::write(&in_root, b"").and_then(|()| std::fs::remove_file(&in_root))
            }
            Kind::Bundle => Ok(()),
        });
        tried.map_err(|error| {
            Problem::of(
                &error,
                self.root
                    .parent()
                    .filter(|_| self.kind == Kind::Bundle)
                    .unwrap_or(&self.root),
            )
        })
    }
}
