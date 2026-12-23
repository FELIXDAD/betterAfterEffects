//! Finding the extensions After Effects would load: every bundle folder in
//! CEP's system and user extension folders whose manifest lists AE (`AEFT`)
//! at the host's version, and is signed or allowed by `PlayerDebugMode`.

use std::path::{Path, PathBuf};

use crate::manifest::{self, Bundle};
use crate::signature::SIGNATURES;

/// CEP's extension folders, system first, the user's last (a bundle there
/// replaces the system one with the same id). `home` is the user's home
/// folder, `app_data` Windows' `%APPDATA%`.
pub fn folders(home: &Path, app_data: Option<&Path>) -> Vec<PathBuf> {
    if cfg!(windows) {
        let mut out = vec![
            PathBuf::from(r"C:\Program Files (x86)\Common Files\Adobe\CEP\extensions"),
            PathBuf::from(r"C:\Program Files\Common Files\Adobe\CEP\extensions"),
        ];
        out.extend(app_data.map(|d| d.join(r"Adobe\CEP\extensions")));
        out
    } else {
        vec![
            PathBuf::from("/Library/Application Support/Adobe/CEP/extensions"),
            home.join("Library/Application Support/Adobe/CEP/extensions"),
        ]
    }
}

/// What decides whether a bundle loads.
#[derive(Clone, Debug)]
pub struct Rules<'a> {
    /// The host version extensions are matched against (`26.2`).
    pub host_version: &'a str,
    /// `PlayerDebugMode` is on: unsigned extensions load too.
    pub debug_mode: bool,
    /// Locale for menu names (`zh_CN`).
    pub locale: &'a str,
}

/// A bundle folder that does not load, and why (CEP writes the same to its
/// log).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub folder: PathBuf,
    pub reason: String,
}

/// The result of [`scan`].
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub bundles: Vec<Bundle>,
    pub skipped: Vec<Skipped>,
}

/// The bundles in `folders` that After Effects would load under `rules`.
pub fn scan(folders: &[PathBuf], rules: &Rules<'_>) -> Found {
    let mut found = Found::default();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join(manifest::MANIFEST).is_file())
            .collect();
        dirs.sort();
        for dir in dirs {
            let skip = |reason: String| Skipped {
                folder: dir.clone(),
                reason,
            };
            let bundle = match manifest::read(&dir, rules.locale) {
                Ok(bundle) => bundle,
                Err(error) => {
                    found.skipped.push(skip(format!("manifest.xml: {error}")));
                    continue;
                }
            };
            let host = bundle.hosts.iter().find(|(name, _)| name == crate::HOST);
            match host {
                None => {
                    found
                        .skipped
                        .push(skip("not an After Effects extension".into()));
                    continue;
                }
                Some((_, range)) if !range.contains(rules.host_version) => {
                    found.skipped.push(skip(format!(
                        "for After Effects {range:?}, not {}",
                        rules.host_version
                    )));
                    continue;
                }
                Some(_) => {}
            }
            // Whether the files match the signature is checked later, off
            // the UI thread (`signature::check`).
            if !rules.debug_mode && !dir.join(SIGNATURES).is_file() {
                found
                    .skipped
                    .push(skip("unsigned, and PlayerDebugMode is off".into()));
                continue;
            }
            // Folder names sort 2.16 before 2.7. Within the same root use
            // the highest manifest version. User installs still win over system ones.
            if found.bundles.iter().any(|b| {
                b.id == bundle.id
                    && b.folder.parent() == bundle.folder.parent()
                    && crate::version::compare(&b.version, &bundle.version).is_gt()
            }) {
                continue;
            }
            found.bundles.retain(|b| b.id != bundle.id);
            found.bundles.push(bundle);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_bundle(root: &Path, name: &str, id: &str, host: &str, signed: bool) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join("CSXS")).unwrap();
        std::fs::write(
            dir.join("CSXS/manifest.xml"),
            format!(
                r#"<ExtensionManifest ExtensionBundleId="{id}" ExtensionBundleVersion="1.0">
  <ExtensionList><Extension Id="{id}.panel"/></ExtensionList>
  <ExecutionEnvironment><HostList><Host Name="{host}" Version="[20.0,99.9]"/></HostList></ExecutionEnvironment>
  <DispatchInfoList><Extension Id="{id}.panel"><DispatchInfo>
    <Resources><MainPath>./index.html</MainPath></Resources>
    <UI><Type>Panel</Type><Menu>{name}</Menu></UI>
  </DispatchInfo></Extension></DispatchInfoList>
</ExtensionManifest>"#
            ),
        )
        .unwrap();
        if signed {
            crate::signature::sign(&dir).unwrap();
        }
        dir
    }

    #[test]
    fn newer_version_wins_in_one_folder_but_a_user_copy_still_overrides_it() {
        let tmp = tempfile::tempdir().unwrap();
        let system = tmp.path().join("system");
        let user = tmp.path().join("user");
        let rules = Rules {
            host_version: "26.0",
            locale: "en_US",
            debug_mode: true,
        };
        for version in ["2.7", "2.16"] {
            let dir = write_bundle(&system, version, "sample", "AEFT", false);
            let file = dir.join(manifest::MANIFEST);
            let xml = std::fs::read_to_string(&file).unwrap();
            std::fs::write(file, xml.replace("1.0", version)).unwrap();
        }
        let found = scan(std::slice::from_ref(&system), &rules);
        assert_eq!(found.bundles.len(), 1);
        assert_eq!(found.bundles[0].version, "2.16");
        let local = write_bundle(&user, "sample", "sample", "AEFT", false);
        let found = scan(&[system, user], &rules);
        assert_eq!(found.bundles[0].folder, local);
    }

    #[test]
    fn ae_rules_decide_what_loads() {
        let tmp = tempfile::tempdir().unwrap();
        let (system, user) = (tmp.path().join("system"), tmp.path().join("user"));
        write_bundle(&system, "Signed", "com.a", "AEFT", true);
        write_bundle(&system, "Unsigned", "com.b", "AEFT", false);
        write_bundle(&system, "Premiere", "com.c", "PPRO", true);
        write_bundle(&user, "Mine", "com.a", "AEFT", false);
        std::fs::create_dir_all(user.join("Broken/CSXS")).unwrap();
        std::fs::write(user.join("Broken/CSXS/manifest.xml"), "<oops").unwrap();
        let folders = [system.clone(), user.clone(), tmp.path().join("missing")];
        let rules = |debug_mode| Rules {
            host_version: "26.2",
            debug_mode,
            locale: "en_US",
        };
        let off = scan(&folders, &rules(false));
        let ids: Vec<_> = off.bundles.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["com.a"]);
        assert_eq!(off.bundles[0].folder, system.join("Signed"));
        let reasons: Vec<_> = off.skipped.iter().map(|s| s.reason.as_str()).collect();
        assert!(
            reasons.contains(&"unsigned, and PlayerDebugMode is off"),
            "{reasons:?}"
        );
        assert!(
            reasons.contains(&"not an After Effects extension"),
            "{reasons:?}"
        );
        assert!(
            reasons.iter().any(|r| r.starts_with("manifest.xml:")),
            "{reasons:?}"
        );
        // Debug mode: unsigned ones too; the user's copy of com.a wins.
        let on = scan(&folders, &rules(true));
        let mut ids: Vec<_> = on.bundles.iter().map(|b| b.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, ["com.a", "com.b"]);
        let a = on.bundles.iter().find(|b| b.id == "com.a").unwrap();
        assert_eq!(a.folder, user.join("Mine"));
        let old = Rules {
            host_version: "19.0",
            ..rules(true)
        };
        assert!(scan(&folders, &old).bundles.is_empty());
    }
}
