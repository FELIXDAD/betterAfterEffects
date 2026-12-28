//! What is brought up to date: a program and where its releases are.

use crate::Version;

/// BAE, BAE-CLI and the packs have one each. (Owned, so that tests can have theirs.)
#[derive(Clone, Debug)]
pub struct Product {
    /// As its packages are named: `BAE`.
    pub name: String,
    /// The version that runs.
    pub version: Version,
    /// Where its releases are, asked in turn until one answers ([`crate::fetch::first`]):
    /// `https://github.com/<owner>/<repository>/releases`, and others that have the same files
    /// in the same places. What they have is signed, so it does not matter whose they are.
    pub releases: Vec<String>,
    /// The package's file name for this system, with `{version}` in it.
    pub package: String,
    /// The folder in the package that the program is in, where it is in one.
    pub inside: Option<String>,
    /// The program's file name, without `.exe`.
    pub program: String,
    /// Whose signatures count.
    pub keys: Vec<[u8; 32]>,
}

/// (Others only in a program that was compiled to try it, see `keys.rs`.)
fn releases() -> Vec<String> {
    use bae_platform::links::{OTHER_RELEASES, REPOSITORY};
    if let Some(others) = option_env!("BAE_UPDATE_RELEASES") {
        return others.split(' ').map(str::to_owned).collect();
    }
    let mut all = vec![format!("{REPOSITORY}/releases")];
    all.extend(OTHER_RELEASES.map(str::to_owned));
    all
}

impl Product {
    /// BAE with its window, as `version`.
    pub fn bae(version: &str) -> Self {
        let package = match cfg!(windows) {
            true => format!("BAE-{{version}}-{}-windows.zip", std::env::consts::ARCH),
            false => format!("BAE-{{version}}-{}-macos.dmg", std::env::consts::ARCH),
        };
        Product {
            name: "BAE".into(),
            version: Version::parse(version).unwrap_or(Version(0, 0, 0)),
            releases: releases(),
            package,
            inside: None,
            program: "bae".into(),
            keys: crate::keys::releases(),
        }
    }

    /// Whether the program `exe` is this one. BPR and the others have the same code in them, and
    /// their own releases: BAE is no new version of those.
    pub(crate) fn is(&self, exe: &std::path::Path) -> bool {
        exe.file_stem()
            .and_then(|name| name.to_str())
            .is_some_and(|name| match cfg!(windows) {
                true => name.eq_ignore_ascii_case(&self.program),
                false => name == self.program,
            })
    }

    pub(crate) fn package_of(&self, version: Version) -> String {
        self.package.replace("{version}", &version.to_string())
    }

    /// The small package that makes `version` of the one that runs.
    pub(crate) fn delta_to(&self, version: Version) -> String {
        let named = format!("{version}-from-{}", self.version);
        let name = self.package.replace("{version}", &named);
        match name.rsplit_once('.') {
            Some((name, _)) => format!("{name}.zip"),
            None => name,
        }
    }

    /// The page of a release, to read what is new and to download it by hand.
    pub fn page_of(&self, version: Option<Version>) -> String {
        let releases = self.releases.first().map_or("", String::as_str);
        match version {
            Some(version) => format!("{releases}/tag/v{version}"),
            None => format!("{releases}/latest"),
        }
    }
}
