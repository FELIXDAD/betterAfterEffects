//! Where BAE is on the web. Every address the program opens is made from these.

/// The project: its code, issues and releases.
pub const REPOSITORY: &str = "https://github.com/FELIXDAD/betterAfterEffects";
/// The downloads at the maker's own site.
pub const DOWNLOADS: &str = "https://rimlight.studio/docs/bae/#download";

/// The downloads at GitHub, of `version` or the newest one.
pub fn github_downloads(version: Option<&str>) -> String {
    match version {
        Some(version) => format!("{REPOSITORY}/releases/tag/v{version}"),
        None => format!("{REPOSITORY}/releases/latest"),
    }
}
