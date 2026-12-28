//! Where BAE is on the web. Every address the program opens is made from these, and the
//! front page (README.md) has the same ones (`the_front_page_has_the_same_links`).

/// The project: its code, issues and releases.
pub const REPOSITORY: &str = "https://github.com/FELIXDAD/betterAfterEffects";
/// Whether rimlight.studio has the downloads. With `false` nothing in BAE names it as a place
/// to get BAE from, and nobody asks it for new versions: this is all there is to change.
const SITE_HAS_DOWNLOADS: bool = false;
/// The downloads at the maker's own site, where it has them.
pub const DOWNLOADS: Option<&str> = match SITE_HAS_DOWNLOADS {
    true => Some("https://rimlight.studio/docs/bae/#download"),
    false => None,
};
/// The same releases as at GitHub, for a BAE that brings itself up to date where GitHub cannot
/// be reached.
pub const OTHER_RELEASES: Option<&str> = match SITE_HAS_DOWNLOADS {
    true => Some("https://rimlight.studio/bae/releases"),
    false => None,
};
/// What BAE is, shown in a few minutes (Bilibili, in Chinese).
pub const VIDEO: &str = "https://www.bilibili.com/video/BV1cbSGz1EgS";
/// The group of users on QQ: its name, its number, and what its picture
/// (`assets/about/qq-group-1.png`) says to a camera.
pub const QQ_GROUP_NAME: &str = "BAE 交流 1 群";
pub const QQ_GROUP: &str = "1141870662";
pub const JOIN_QQ_GROUP: &str = "https://qm.qq.com/q/wgpptdayJM";

/// The downloads at GitHub, of `version` (what is new in it is there, too) or the newest one.
pub fn github_downloads(version: Option<&str>) -> String {
    match version {
        Some(version) => format!("{REPOSITORY}/releases/tag/v{version}"),
        None => format!("{REPOSITORY}/releases/latest"),
    }
}

/// A new issue with `text` in it, for the user to go on with. Nothing is sent before they do.
pub fn new_issue(text: &str) -> String {
    let mut url = format!("{REPOSITORY}/issues/new?body=");
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                url.push(char::from(byte));
            }
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

/// A page of the documentation, `path` in `docs/`.
pub fn docs(path: &str) -> String {
    format!("{REPOSITORY}/blob/dev/docs/{path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_page_has_the_same_links() {
        let page = include_str!("../../../README.md");
        for link in [REPOSITORY, VIDEO, QQ_GROUP, QQ_GROUP_NAME, JOIN_QQ_GROUP] {
            assert!(page.contains(link), "README.md has no {link}");
        }
    }

    #[test]
    fn an_issue_begins_with_its_text() {
        let url = new_issue("a b&c=100 %\n系统");
        let text = url.split_once("?body=").unwrap().1;
        assert_eq!(text, "a%20b%26c%3D100%20%25%0A%E7%B3%BB%E7%BB%9F");
    }
}
