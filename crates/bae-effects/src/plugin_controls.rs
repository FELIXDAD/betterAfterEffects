//! Where an installed plug-in that BAE draws itself ([`bae_render::Effect::stand_in`]) has its
//! controls: by the plug-in's own numbers for them, which its versions keep, as projects are
//! read by them, and a translation leaves as they are; with what each holds. Where the numbers
//! are not the ones that are known, by their English names.

use bae_model::{EffectDef, EffectParamDef, ParamKind};

/// What a control holds.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Holds {
    Number,
    Switch,
    Color,
    /// A layer, for something only the plug-in draws.
    Layer,
    /// A menu, with what was in it in the versions known.
    Menu(&'static [Menu]),
}

/// The texts of a menu, in English, with [`LINE`] where it has a line between them.
pub(crate) type Menu = &'static [&'static str];

pub(crate) const LINE: &str = "(-";

impl Holds {
    fn fits(self, kind: &ParamKind) -> bool {
        matches!(
            (self, kind),
            (Holds::Number, ParamKind::Slider { .. } | ParamKind::Angle)
                | (Holds::Switch, ParamKind::Checkbox)
                | (Holds::Color, ParamKind::Color)
                | (Holds::Layer, ParamKind::Layer)
                | (Holds::Menu(_), ParamKind::Popup { .. })
        )
    }
}

/// A control of a plug-in, as it is known.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Known<C: 'static> {
    pub control: C,
    /// The plug-in's number for it.
    pub id: u32,
    /// What it is called in English.
    pub name: &'static str,
    pub holds: Holds,
}

/// The controls known of a plug-in, and how those of an installed version are told.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Told<C: 'static> {
    known: &'static [Known<C>],
    /// By their numbers; else by their names.
    pub by_number: bool,
}

impl<C: Copy + PartialEq> Told<C> {
    /// How those of `plugin` are told. `match_name` is the effect whose numbers are `known`:
    /// it has them if every control with one of them holds what it is to hold, and none has
    /// the name of another.
    pub fn of(plugin: &EffectDef, match_name: &str, known: &'static [Known<C>]) -> Self {
        let of = |p: &EffectParamDef| known.iter().find(|k| k.id == p.id);
        let is = |p: &EffectParamDef| {
            of(p).is_none_or(|k| {
                let others = || known.iter().any(|other| other.name == p.name);
                k.holds.fits(&p.kind) && (k.name == p.name || !others())
            })
        };
        let by_number = plugin.match_name == match_name
            && plugin.params.iter().any(|p| of(p).is_some())
            && plugin.params.iter().all(is);
        Self { known, by_number }
    }

    /// What `p` is, if it is one of them.
    pub fn control(&self, p: &EffectParamDef) -> Option<&'static Known<C>> {
        self.known.iter().find(|k| {
            let is = match self.by_number {
                true => k.id == p.id,
                false => k.name == p.name,
            };
            is && k.holds.fits(&p.kind)
        })
    }

    /// Whether `p` is one of `others`, by number or by name.
    pub fn is_one(&self, p: &EffectParamDef, others: &[(u32, &str)]) -> bool {
        others.iter().any(|(id, name)| match self.by_number {
            true => *id == p.id,
            false => *name == p.name,
        })
    }
}

/// The texts `options` of a menu in English: those it had in a version known, where each is
/// still what it was or is not in plain letters, which is a translation. (Another text in
/// plain letters is another choice.)
pub(crate) fn in_english<'a>(options: &'a [String], known: &[Menu]) -> Vec<&'a str> {
    let same = |(known, now): (&&str, &String)| {
        *known == now || (*known != LINE && now != LINE && !now.is_ascii())
    };
    let menu = known
        .iter()
        .find(|menu| menu.len() == options.len() && menu.iter().zip(options).all(same));
    match menu {
        Some(menu) => menu.to_vec(),
        None => options.iter().map(String::as_str).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: u32 = 1;
    const SHUT: u32 = 2;
    const KNOWN: &[Known<u32>] = &[
        Known {
            control: LOUD,
            id: 7,
            name: "Loudness",
            holds: Holds::Number,
        },
        Known {
            control: SHUT,
            id: 9,
            name: "Shut",
            holds: Holds::Switch,
        },
    ];

    fn effect(match_name: &str, params: &[(u32, &str, ParamKind)]) -> EffectDef {
        let param = |(id, name, kind): &(u32, &str, ParamKind)| EffectParamDef {
            id: *id,
            name: (*name).into(),
            match_name: None,
            kind: kind.clone(),
            default: None,
            flags: Default::default(),
        };
        EffectDef {
            match_name: match_name.into(),
            name: String::new(),
            category: String::new(),
            plugin: None,
            params: params.iter().map(param).collect(),
            thread_safe: false,
            gpu: false,
        }
    }

    fn found(effect: &EffectDef) -> Vec<Option<u32>> {
        let told = Told::of(effect, "VENDOR", KNOWN);
        let control = |p| told.control(p).map(|k| k.control);
        effect.params.iter().map(control).collect()
    }

    /// The numbers say what a control is, whatever it is called; where they are not the ones
    /// known, or it is another effect, its name does.
    #[test]
    fn a_control_is_known_by_its_number_and_else_by_its_name() {
        use ParamKind::{Angle, Checkbox, Layer};
        let own = |params: &[(u32, &str, ParamKind)]| found(&effect("VENDOR", params));
        let both = [Some(LOUD), Some(SHUT)];
        assert_eq!(own(&[(7, "Loudness", Angle), (9, "Shut", Checkbox)]), both);
        assert_eq!(own(&[(7, "响度", Angle), (9, "关", Checkbox)]), both);
        assert_eq!(own(&[(7, "Volume", Angle), (9, "Shut", Checkbox)]), both);
        assert_eq!(
            own(&[(7, "响度", Angle), (8, "新", Layer)]),
            [both[0], None]
        );
        // Numbered anew: 7 is not the loudness there.
        assert_eq!(own(&[(8, "Loudness", Angle), (7, "Shut", Checkbox)]), both);
        assert_eq!(
            own(&[(7, "Width", Angle), (9, "Loudness", Angle)]),
            [None, Some(LOUD)]
        );
        // The numbers are this effect's alone.
        let other = effect("OTHER", &[(7, "响度", Angle), (1, "Shut", Checkbox)]);
        assert_eq!(found(&other), [None, Some(SHUT)]);
    }

    #[test]
    fn a_translated_menu_is_known_by_its_places() {
        const KNOWN: &[Menu] = &[&["Off", LINE, "ACES", "Add"], &["Off", "Add"]];
        let read = |menu: &str| {
            let options: Vec<String> = menu.split('|').map(str::to_owned).collect();
            in_english(&options, KNOWN).join("|")
        };
        assert_eq!(read("关|(-|ACES|添加"), "Off|(-|ACES|Add");
        assert_eq!(read("关|添加"), "Off|Add");
        // Another choice in the same place, more of them, and lines elsewhere.
        for menu in [
            "关|(-|ACES|Lighten",
            "关|(-|ACES|添加|新",
            "(-|关|ACES|添加",
        ] {
            assert_eq!(read(menu), menu);
        }
    }
}
