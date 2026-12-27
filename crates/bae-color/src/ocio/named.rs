//! How After Effects projects write a colour space of a configuration down, and a display with a
//! view: JSON with the name a user sees and, in base64, what was picked.

use serde_json::{Value, json};

use super::Config;

/// The name in such a JSON; `None`: nothing was picked.
pub fn named_in(text: &str) -> Option<String> {
    let json: Value = serde_json::from_str(text).ok()?;
    let name = json["baseColorProfile"]["colorProfileName"].as_str()?;
    Some(name.to_owned())
}

fn written(name: &str, picked: Value) -> String {
    json!({
        "baseColorProfile": {
            "colorProfileData": base64(picked.to_string().as_bytes()),
            "colorProfileName": name,
        },
        "baseProfileType": 3,
    })
    .to_string()
}

impl Config {
    /// The JSON of the colour space a project calls `label`: after its family where it was
    /// picked itself, else as what a role or an alias stands for.
    pub fn space_json(&self, label: &str) -> Option<String> {
        let space = self.labelled(label)?;
        Some(match label == self.label(&space.name) {
            true => written(label, json!({"colorSpace1": space.name})),
            false => written(
                label,
                json!({"colorSpace1": label, "ocioColorSpaceType": 2}),
            ),
        })
    }

    /// The JSON of the space a file has that none was chosen for ([`Self::label_of_file`]).
    pub fn json_of_file(&self, path: &str) -> Option<String> {
        let label = self.label_of_file(path)?;
        let Some(ruled) = self.colorspace_for_path(path) else {
            return self.space_json(&label);
        };
        // (Picked itself, even where the rule names a role.)
        Some(written(&label, json!({"colorSpace1": ruled})))
    }

    /// The JSON of `display/view`.
    pub fn view_json(&self, view: &str) -> Option<String> {
        let (display, name) = self.view_called(view)?;
        let picked = json!({"colorSpace1": display, "colorSpace2": name, "ocioColorSpaceType": 1});
        Some(written(view, picked))
    }

    /// The display and the view a project calls `display/view`.
    pub fn view_called(&self, view: &str) -> Option<(&str, &str)> {
        self.displays.iter().find_map(|d| {
            let rest = view.strip_prefix(d.name.as_str())?.strip_prefix('/')?;
            let found = d.views.iter().find(|v| v.name == rest)?;
            Some((d.name.as_str(), found.name.as_str()))
        })
    }
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `data` in base64, filled up with `=`.
pub fn base64(data: &[u8]) -> String {
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = c.iter().fold(0, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..4 {
            let digit = DIGITS[(n >> (18 - 6 * i)) as usize & 63] as char;
            out.push(if i <= c.len() { digit } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As After Effects 26 writes them.
    #[test]
    fn as_projects_have_them() {
        let config = crate::ocio::config("ACES 1.2").unwrap();
        let view = config.view_json("ACES/sRGB").unwrap();
        let picked =
            base64(br#"{"colorSpace1":"ACES","colorSpace2":"sRGB","ocioColorSpaceType":1}"#);
        let wanted = |name: &str, picked: &str| {
            format!(
                r#"{{"baseColorProfile":{{"colorProfileData":"{picked}","colorProfileName":"{name}"}},"baseProfileType":3}}"#
            )
        };
        assert_eq!(view, wanted("ACES/sRGB", &picked));
        let space = config.space_json("ACES/ACES - ACEScg").unwrap();
        let picked = base64(br#"{"colorSpace1":"ACES - ACEScg"}"#);
        assert_eq!(space, wanted("ACES/ACES - ACEScg", &picked));
        let role = config.space_json("ACES - ACEScg").unwrap();
        let picked = base64(br#"{"colorSpace1":"ACES - ACEScg","ocioColorSpaceType":2}"#);
        assert_eq!(role, wanted("ACES - ACEScg", &picked));
        assert_eq!(named_in(&role).as_deref(), Some("ACES - ACEScg"));
        assert_eq!(named_in("{}"), None);
        assert_eq!(config.space_json("Nowhere"), None);
        assert_eq!(config.view_json("ACES/Nowhere"), None);
    }
}
