//! What is written about an installed face in its own file: the names, the
//! version and the kind of its outlines, as After Effects' `Font` objects
//! give them to scripts.

use fontique::SourceKind;
use skrifa::raw::TableProvider;
use skrifa::{MetadataProvider, string::StringId};

use super::instances::{self, Instance};
use super::{FontMatch, FontSystem, axes_of, by_character_id, chinese_rank, postscript_name};

/// One face as its file describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontDetails {
    pub postscript_name: String,
    /// English names; a family's faces are told apart by their style.
    pub family: String,
    pub style: String,
    pub full_name: String,
    /// The names in the language the font is made for (`苹方-简`, `极细体`).
    pub native_family: String,
    pub native_style: String,
    pub native_full_name: String,
    /// Its file; `None` for the fonts a project brought.
    pub location: Option<std::path::PathBuf>,
    pub version: String,
    pub outlines: Outlines,
    /// Signed (a `DSIG` table): what AE goes by to call a TrueType font
    /// OpenType.
    pub signed: bool,
    /// A variable font's axes, with the value of each this face has.
    pub axes: Vec<(super::FontAxis, f32)>,
    /// What the name of a face with other values begins with.
    pub prefix: String,
}

/// How the glyphs of a font are stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outlines {
    #[default]
    TrueType,
    /// PostScript outlines by name.
    Cff,
    /// PostScript outlines by character ID (Chinese, Japanese, Korean).
    CffById,
}

/// How well a name in `language` fits as a font's native one: Simplified
/// Chinese before Traditional (as AE), then Japanese and Korean; 0 for others.
fn native_rank(language: &str) -> u8 {
    let lower = language.to_ascii_lowercase();
    match chinese_rank(language) {
        0 if lower.starts_with("ja") => 2,
        0 if lower.starts_with("ko") => 1,
        0 => 0,
        chinese => 2 + chinese,
    }
}

fn read(data: &[u8], index: u32, location: Option<std::path::PathBuf>) -> Option<FontDetails> {
    let font = skrifa::FontRef::from_index(data, index).ok()?;
    let postscript_name = postscript_name(data, index)?;
    let english = |ids: &[StringId]| {
        let mut names = ids.iter().filter_map(|id| {
            let name = font.localized_strings(*id).english_or_first()?.to_string();
            (!name.is_empty()).then_some(name)
        });
        names.next()
    };
    const FAMILY: [StringId; 2] = [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME];
    const STYLE: [StringId; 2] = [
        StringId::TYPOGRAPHIC_SUBFAMILY_NAME,
        StringId::SUBFAMILY_NAME,
    ];
    let family = english(&FAMILY).unwrap_or_else(|| postscript_name.clone());
    let style = english(&STYLE).unwrap_or_default();
    let full_name = english(&[StringId::FULL_NAME]).unwrap_or_else(|| format!("{family} {style}"));
    let native = |ids: &[StringId]| {
        ids.iter().find_map(|id| {
            let ranked = font.localized_strings(*id).filter_map(|s| {
                let rank = native_rank(s.language()?);
                let name = s.to_string();
                (rank > 0 && !name.trim().is_empty()).then_some((rank, name))
            });
            ranked.max_by_key(|(rank, _)| *rank).map(|(_, name)| name)
        })
    };
    let native_family = native(&FAMILY);
    let native_style = native_family.as_ref().and_then(|_| native(&STYLE));
    let native_style = native_style.unwrap_or_else(|| style.clone());
    let native_full_name = match &native_family {
        Some(family) => format!("{family} {native_style}"),
        None => full_name.clone(),
    };
    let version = english(&[StringId::VERSION_STRING]).unwrap_or_default();
    let version = version.strip_prefix("Version ").unwrap_or(&version);
    let cff = font.data_for_tag(skrifa::Tag::new(b"CFF "));
    Some(FontDetails {
        postscript_name,
        native_family: native_family.unwrap_or_else(|| family.clone()),
        native_style,
        native_full_name,
        version: version.split(';').next().unwrap_or("").trim().to_owned(),
        outlines: match cff.map(|t| by_character_id(t.as_bytes())) {
            None => Outlines::TrueType,
            Some(Some(true)) => Outlines::CffById,
            Some(_) => Outlines::Cff,
        },
        signed: font.data_for_tag(skrifa::Tag::new(b"DSIG")).is_some(),
        axes: axes_of(&font)
            .into_iter()
            .map(|a| (a.clone(), a.default))
            .collect(),
        prefix: instances::prefix(&font).unwrap_or_default(),
        family,
        style,
        full_name,
        location,
    })
}

impl FontDetails {
    /// The same font at another place of its design space (AE keeps the
    /// font's full name).
    fn at(&self, instance: Instance) -> Self {
        let mut face = self.clone();
        face.postscript_name = instance.postscript_name;
        face.native_style.clone_from(&instance.style);
        face.style = instance.style;
        for ((_, now), (_, value)) in face.axes.iter_mut().zip(instance.variation) {
            *now = value;
        }
        face
    }
}

impl FontSystem {
    /// The faces of `family` (its English name or another of its names), as
    /// their files describe them.
    pub fn details(&mut self, family: &str) -> Vec<FontDetails> {
        if self.system_scan.is_some() && !super::LATER.load(super::Ordering::Acquire) {
            super::find_unlisted_fonts();
        }
        self.sync_fonts();
        let Some(info) = self.fcx.collection.family_by_name(family) else {
            return Vec::new();
        };
        let mut out: Vec<FontDetails> = Vec::new();
        for font in info.fonts() {
            let location = match &font.source().kind {
                SourceKind::Path(path) => Some(path.to_path_buf()),
                SourceKind::Memory(_) => None,
            };
            let Some(data) = font.load(Some(&mut self.fcx.source_cache)) else {
                continue;
            };
            let Some(face) = read(data.as_ref(), font.index(), location) else {
                continue;
            };
            let file = skrifa::FontRef::from_index(data.as_ref(), font.index());
            let own = |f| instances::named(&f, &face.postscript_name);
            let instances = file.map(own).unwrap_or_default();
            let faces = if instances.is_empty() {
                vec![face]
            } else {
                instances.into_iter().map(|i| face.at(i)).collect()
            };
            for face in faces {
                match out
                    .iter_mut()
                    .find(|o| o.postscript_name == face.postscript_name)
                {
                    None => out.push(face),
                    // As `faces`: the font of that one style.
                    Some(there) if face.axes.is_empty() && !there.axes.is_empty() => *there = face,
                    Some(_) => {}
                }
            }
        }
        out
    }

    /// The face a stored font name stands for ([`FontSystem::resolve`]);
    /// `None`: not installed.
    pub fn details_of(&mut self, name: &str) -> Option<FontDetails> {
        let FontMatch::Found(face) = self.resolve(name) else {
            return None;
        };
        let own = (face.instance.as_ref()).map_or(&face.postscript_name, |i| &i.font);
        let mut faces = self.details(&face.family).into_iter();
        let found = faces.find(|d| d.postscript_name == *own)?;
        Some(match face.instance {
            None => found,
            Some(i) => found.at(Instance {
                postscript_name: face.postscript_name,
                style: i.style,
                variation: i.variation,
                prefix: i.prefix,
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As After Effects 26.2.1 gives the same faces, where the system has
    /// them.
    #[test]
    fn faces_are_described_as_after_effects_does() {
        let mut fonts = FontSystem::new();
        let arial = ["Arial", "Bold", "Arial Bold", "Arial", "Bold", "Arial Bold"];
        let song = [
            "Songti SC",
            "Bold",
            "Songti SC Bold",
            "宋体-简",
            "粗体",
            "宋体-简 粗体",
        ];
        for (name, names) in [("Arial-BoldMT", arial), ("STSongti-SC-Bold", song)] {
            let Some(d) = fonts.details_of(name) else {
                continue;
            };
            assert_eq!(d.postscript_name, name);
            let native = [d.native_family, d.native_style, d.native_full_name];
            let said = [d.family, d.style, d.full_name].into_iter().chain(native);
            assert_eq!(said.collect::<Vec<_>>(), names);
            assert!(!d.version.is_empty() && !d.version.contains(';'));
            assert!(d.location.is_some_and(|file| file.is_file()));
            assert_eq!(d.outlines, Outlines::TrueType);
        }
        assert_eq!(fonts.details_of("NoSuch-Bold"), None);
    }
}
