//! The places to download BAE from by hand, side by side: on the page About, in Preferences ▸
//! Updates, and where BAE could not update itself.

use bae_platform::links;
use bae_ui::widgets;
use egui::Ui;

use crate::i18n::tr;

pub const ZH: &[(&str, &str)] = &[
    ("GitHub Downloads", "GitHub 下载页"),
    ("rimlight.studio Downloads", "rimlight.studio 下载页"),
];

/// A place to download from.
pub struct Place {
    /// Its button in Preferences ▸ Updates.
    pub button: &'static str,
    /// For [`tr`].
    pub name: &'static str,
    pub page: String,
}

/// The buttons of all places in Preferences ▸ Updates, also of one that is not used.
pub const BUTTONS: [&str; 2] = ["updates.github", "updates.site"];

/// The places there are; `version` is the one GitHub's page is of, the newest without one.
pub fn places(version: Option<&str>) -> Vec<Place> {
    of(version, links::DOWNLOADS)
}

fn of(version: Option<&str>, site: Option<&str>) -> Vec<Place> {
    let mut places = vec![Place {
        button: BUTTONS[0],
        name: "GitHub Downloads",
        page: links::github_downloads(version),
    }];
    if let Some(page) = site {
        places.push(Place {
            button: BUTTONS[1],
            name: "rimlight.studio Downloads",
            page: page.to_owned(),
        });
    }
    places
}

/// The buttons that are not to be seen in Preferences.
pub fn unused_buttons() -> Vec<&'static str> {
    let used = places(None);
    let unused = |button: &&str| used.iter().all(|place| place.button != *button);
    BUTTONS.into_iter().filter(unused).collect()
}

/// The page of the button `id`.
pub fn page_of(id: &str) -> Option<String> {
    let mut places = places(None).into_iter();
    places.find_map(|place| (place.button == id).then_some(place.page))
}

/// Draws the links to them.
pub(crate) fn links(ui: &mut Ui, version: Option<&str>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        for place in places(version) {
            if widgets::link(ui, tr(place.name)).clicked() {
                bae_platform::open(std::path::Path::new(&place.page));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The maker's site can be left out as long as it has nothing.
    #[test]
    fn without_the_site_there_is_github() {
        let names = |site| -> Vec<_> { of(None, site).iter().map(|p| p.name).collect() };
        assert_eq!(names(None), ["GitHub Downloads"]);
        let both = ["GitHub Downloads", "rimlight.studio Downloads"];
        assert_eq!(names(Some("https://rimlight.studio/")), both);
        assert_eq!(unused_buttons().is_empty(), links::DOWNLOADS.is_some());
    }
}
