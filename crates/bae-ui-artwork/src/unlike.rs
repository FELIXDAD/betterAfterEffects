//! What pasted artwork does not have as it is in Illustrator: one line in the corner that names a
//! few of the objects, whose link opens a box with all of it.

use bae_artwork::Progress;
use bae_interop_ai::{Difference, Unlike};
use bae_ui::dialog::{Alert, AlertKind};
use bae_ui::work::{Link, Said};
use bae_ui::{Invocation, tr};
use serde_json::{Value as Json, json};

/// The link of the notice; `text`: what is in the box ([`shown`]).
pub const SHOW: &str = "artwork.show_unlike_illustrator";

pub const LINE: &str = "Not as in Illustrator: {objects}";
// Not "Show All": that is the label of a menu and of dialogs, "全部显示".
pub const SHOW_ALL: &str = "See All";
pub const INTRO: &str = "Some of what came from Illustrator does not look as it does there.";
pub const MORE: &str = "{objects} and {n} more";
/// For what no object with a name has.
pub const UNNAMED: &str = "An object without a name";
pub const FONTS: &str = "Fonts not installed; others are shown in their place.";

/// For what is so with all of it.
pub const ALL: &str = "The whole document";

/// The line names this many objects, the box this many with the same difference.
const IN_LINE: usize = 3;
const LISTED: usize = 8;

/// The differences of the last paste that had some.
#[derive(Default)]
pub struct UnlikeIllustrator {
    unlike: Vec<Unlike>,
    fonts: Vec<String>,
}

impl UnlikeIllustrator {
    /// Takes them from a paste that is done; whether there are any.
    pub fn collect(&mut self, progress: &Progress) -> bool {
        if progress.layers.is_none() || progress.unlike.is_empty() {
            return false;
        }
        self.unlike = progress.unlike.iter().cloned().collect();
        self.fonts.clone_from(&progress.missing_fonts);
        true
    }

    /// The line, and its link.
    pub fn notice(&self) -> (String, Link) {
        let objects = names(self.unlike.iter(), IN_LINE);
        let action = Link {
            label: tr(SHOW_ALL).to_owned(),
            invocation: Invocation::new(SHOW),
        };
        (tr(LINE).replace("{objects}", &objects), action)
    }

    /// The box behind the link: each difference, with the objects that have it.
    pub fn take_alert(&mut self) -> Option<Alert> {
        let unlike = std::mem::take(&mut self.unlike);
        if unlike.is_empty() {
            return None;
        }
        let mut text = tr(INTRO).to_owned();
        for what in Difference::ALL {
            let of = || unlike.iter().filter(|u| u.what == *what);
            if of().next().is_some() {
                text += &format!("\n\n{}\n{}", tr(what.text()), names(of(), LISTED));
            }
        }
        if !self.fonts.is_empty() {
            text += &format!("\n\n{}\n{}", tr(FONTS), self.fonts.join(", "));
        }
        Some(Alert::ok(AlertKind::Warning, text))
    }
}

/// What to say of a paste that is done.
pub fn said(progress: &Progress) -> Option<Said> {
    let mut unlike = UnlikeIllustrator::default();
    if !unlike.collect(progress) {
        return None;
    }
    let (text, mut link) = unlike.notice();
    link.invocation.params = json!({ "text": unlike.take_alert()?.message });
    Some(Said {
        text,
        link: Some(link),
    })
}

/// The box [`SHOW`] opens.
pub fn shown(params: &Json) -> Option<Alert> {
    let text = params["text"].as_str()?;
    Some(Alert::ok(AlertKind::Warning, text.to_owned()))
}

/// The names of the objects, each once, the first `most` of them.
fn names<'u>(unlike: impl Iterator<Item = &'u Unlike>, most: usize) -> String {
    let mut all: Vec<&str> = Vec::new();
    for u in unlike {
        let none = match u.what {
            Difference::LargeCanvas => ALL,
            _ => UNNAMED,
        };
        let name = u.object.as_deref().unwrap_or(tr(none));
        if !all.contains(&name) {
            all.push(name);
        }
    }
    let shown = all[..all.len().min(most)].join(", ");
    match all.len().saturating_sub(most) {
        0 => shown,
        more => tr(MORE)
            .replace("{objects}", &shown)
            .replace("{n}", &more.to_string()),
    }
}

/// The differences for the panel in Illustrator, in the user's language.
pub fn listed(progress: &Progress) -> Vec<Json> {
    let one = |u: &Unlike| json!({"object": u.object, "what": tr(u.what.text())});
    progress.unlike.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unlike(what: Difference, object: Option<&str>) -> Unlike {
        Unlike {
            what,
            object: object.map(str::to_owned),
        }
    }

    /// Many differences are one line that names a few objects, and one box that names each kind
    /// once with its objects. A paste without any, or that came to nothing, says nothing.
    #[test]
    fn differences_are_one_line_and_one_box() {
        let mut said = UnlikeIllustrator::default();
        let all = (0..10)
            .map(|i| unlike(Difference::TextTabs, Some(&format!("Text {i}"))))
            .chain([
                unlike(Difference::OpacityMask, Some("Photo")),
                unlike(Difference::OpacityMask, None),
            ])
            .collect();
        let mut progress = Progress {
            unlike: all,
            ..Progress::default()
        };
        assert!(!said.collect(&progress));
        progress.layers = Some(3);
        progress.missing_fonts = vec!["Some-Font".into()];
        assert!(said.collect(&progress));
        let (line, action) = said.notice();
        assert_eq!(
            line,
            "Not as in Illustrator: An object without a name, Photo, Text 0 and 9 more"
        );
        assert_eq!(action.invocation.id, SHOW);
        let text = said.take_alert().unwrap().message;
        let parts: Vec<&str> = text.split("\n\n").collect();
        assert_eq!(parts.len(), 4, "{text}");
        assert_eq!(
            parts[1],
            format!(
                "{}\nAn object without a name, Photo",
                Difference::OpacityMask.text()
            )
        );
        assert!(parts[2].ends_with("Text 7 and 2 more"), "{text}");
        assert!(parts[3].ends_with("Some-Font"));
        assert!(said.take_alert().is_none());
        assert_eq!(listed(&progress).len(), 12);
        progress.unlike.clear();
        assert!(!said.collect(&progress));
    }
}
