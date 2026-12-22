use super::*;
use crate::theme::color;

fn skin(id: &str) -> &'static Skin {
    preset(id).unwrap_or_else(|| panic!("no preset {id}"))
}

/// Every preset but Adobe (AE's measured look, kept as it is).
fn designed() -> impl Iterator<Item = &'static Skin> {
    presets().iter().filter(|s| s.id != ADOBE)
}

#[test]
fn presets_load_and_set_every_color() {
    assert_eq!(
        presets().len(),
        PRESET_FILES.len(),
        "a preset failed to parse"
    );
    assert_eq!(presets()[0].id, ADOBE, "the default comes first");
    for (id, text) in PRESET_FILES {
        let file: SkinFile = toml::from_str(text).unwrap();
        for name in Palette::NAMES {
            assert!(file.colors.contains_key(*name), "{id}: no {name}");
        }
        for key in LABEL_KEYS {
            assert!(file.labels.contains_key(key), "{id}: no label {key}");
        }
        let unknown: Vec<_> = file
            .colors
            .keys()
            .filter(|k| !Palette::NAMES.contains(&k.as_str()))
            .collect();
        assert!(unknown.is_empty(), "{id}: unknown colors {unknown:?}");
        assert!(!file.name.is_empty() && !file.name_zh.is_empty(), "{id}");
        assert!(file.light.is_some(), "{id}: say whether it is light");
    }
}

#[test]
fn adobe_preset_is_the_theme_tokens() {
    let p = &skin(ADOBE).colors;
    assert_eq!(p.window, color::APP_BG);
    assert_eq!(p.panel, color::PANEL);
    assert_eq!(p.surface, color::TIMELINE_BG);
    assert_eq!(p.field, color::FIELD);
    assert_eq!(p.field_hover, color::FIELD_HOVER);
    assert_eq!(p.row, color::ROW);
    assert_eq!(p.hover, color::HOVER);
    assert_eq!(p.pressed, color::BUTTON_ON);
    assert_eq!(p.border, color::DIVIDER);
    assert_eq!(p.title_bar, color::TITLE_BAR);
    assert_eq!(p.title_text, color::TITLE_TEXT);
    assert_eq!(p.text_strong, color::TEXT_STRONG);
    assert_eq!(p.text, color::TEXT);
    assert_eq!(p.text_dim, color::TEXT_DIM);
    assert_eq!(p.text_disabled, color::TEXT_DISABLED);
    assert_eq!(p.accent, color::ACCENT);
    assert_eq!(p.accent_hover, color::ACCENT_HOVER);
    assert_eq!(p.accent_dim, color::ACCENT_DIM);
    assert_eq!(p.accent_fill, color::TOOL_SELECTED);
    assert_eq!(p.work_area, color::WORK_AREA);
    assert_eq!(p.success, color::CACHE_GREEN);
    assert_eq!(skin(ADOBE).labels, crate::theme::default_labels());
    // The tokens nudged for skins stay within a level of AE's values.
    for (token, ae) in [
        (color::SEPARATOR, p.separator),
        (color::ROW_SELECTED, p.selected),
        (color::NAME_FIELD, p.name_field),
        (color::NAME_TEXT, p.name_text),
        (color::KEYFRAME, p.keyframe),
        (color::ON_ACCENT, p.on_accent),
        (color::PLAYHEAD, p.playhead),
    ] {
        let off = (0..3)
            .map(|i| (i32::from(token.to_array()[i]) - i32::from(ae.to_array()[i])).abs())
            .max();
        let most = if token == color::ON_ACCENT { 5 } else { 1 };
        assert!(
            off.is_some_and(|o| (1..=most).contains(&o)),
            "{token:?} vs {ae:?}"
        );
    }
}

/// WCAG 2 AA: 4.5:1 for text, 3:1 for other things you need to see
/// (focus, the playhead, keyframes); disabled text is exempt but legible.
#[test]
fn designed_skins_meet_wcag_aa() {
    let mut failures = Vec::new();
    for s in designed() {
        let p = &s.colors;
        let mut need = |what: &str, fg: Color32, bg: Color32, min: f32| {
            let ratio = contrast(fg, bg);
            if ratio < min {
                failures.push(format!("{}: {what} {ratio:.2} < {min}", s.id));
            }
        };
        let grounds = [
            ("panel", p.panel),
            ("surface", p.surface),
            ("field", p.field),
            ("field_hover", p.field_hover),
            ("row", p.row),
            ("hover", p.hover),
            ("pressed", p.pressed),
            ("selected", p.selected),
            ("accent_dim", p.accent_dim),
        ];
        for (text, fg) in [
            ("text", p.text),
            ("text_strong", p.text_strong),
            ("text_bright", p.text_bright),
        ] {
            for (ground, bg) in grounds {
                need(&format!("{text} on {ground}"), fg, bg, 4.5);
            }
        }
        need("text_strong on control", p.text_strong, p.control, 4.5);
        for (ground, bg) in [
            ("panel", p.panel),
            ("surface", p.surface),
            ("field", p.field),
            ("row", p.row),
            ("hover", p.hover),
            ("selected", p.selected),
        ] {
            need(&format!("text_dim on {ground}"), p.text_dim, bg, 4.5);
        }
        // Values you drag (AE's blue hot text) are text.
        for (ground, bg) in [
            ("panel", p.panel),
            ("surface", p.surface),
            ("row", p.row),
            ("hover", p.hover),
        ] {
            need(&format!("accent on {ground}"), p.accent, bg, 4.5);
        }
        need("on_accent on accent_fill", p.on_accent, p.accent_fill, 4.5);
        need(
            "on_accent on accent_fill_hover",
            p.on_accent,
            p.accent_fill_hover,
            4.5,
        );
        need("title_text on title_bar", p.title_text, p.title_bar, 4.5);
        need("name_text on name_field", p.name_text, p.name_field, 4.5);
        need("playhead on surface", p.playhead, p.surface, 3.0);
        need("playhead on row", p.playhead, p.row, 3.0);
        need("keyframe on surface", p.keyframe, p.surface, 3.0);
        need("selected keyframe on surface", p.accent, p.surface, 3.0);
        need("focus on panel", p.accent, p.panel, 3.0);
        need("cache bar on surface", p.success, p.surface, 3.0);
        need("warning icon on panel", p.warning, p.panel, 3.0);
        need("error icon on panel", p.error, p.panel, 3.0);
        need("disabled text on panel", p.text_disabled, p.panel, 2.0);
        if contrast(p.text_disabled, p.panel) >= contrast(p.text_dim, p.panel) {
            failures.push(format!("{}: disabled text not dimmer than secondary", s.id));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Labels tell apart (AE's own Aqua and Sea Foam are 0.025 apart) and show on
/// the time graph, unselected bars included.
#[test]
fn designed_labels_are_distinct_and_visible() {
    let mut failures = Vec::new();
    for s in designed() {
        for i in 0..16 {
            for j in i + 1..16 {
                let d = difference(s.labels[i], s.labels[j]);
                if d < 0.05 {
                    failures.push(format!(
                        "{}: {} / {} only {d:.3} apart",
                        s.id, LABEL_KEYS[i], LABEL_KEYS[j]
                    ));
                }
            }
            let bar = crate::theme::lerp(s.colors.surface, s.labels[i], 0.62);
            let ratio = contrast(bar, s.colors.surface);
            if ratio < 1.35 {
                failures.push(format!("{}: {} bar {ratio:.2}", s.id, LABEL_KEYS[i]));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn look_maps_each_token_to_its_role() {
    let s = skin("nord");
    let p = &s.colors;
    let look = Look::new(s);
    for (token, want) in [
        (color::APP_BG, p.window),
        (color::FIELD, p.field),
        (color::PANEL, p.panel),
        (color::TIMELINE_BG, p.surface),
        (color::HOVER, p.hover),
        (color::ROW, p.row),
        (color::DIVIDER, p.border),
        (color::BUTTON_ON, p.pressed),
        (color::TEXT_DISABLED, p.text_disabled),
        (color::TEXT_DIM, p.text_dim),
        (color::TEXT, p.text),
        (color::ICON, p.text),
        (color::TEXT_STRONG, p.text_strong),
        (Color32::WHITE, p.text_bright),
        (color::SEPARATOR, p.separator),
        (color::ROW_SELECTED, p.selected),
        (color::NAME_FIELD, p.name_field),
        (color::NAME_TEXT, p.name_text),
        (color::PANEL_DARK_TEXT, p.panel),
        (color::KEYFRAME, p.keyframe),
        (color::ON_ACCENT, p.on_accent),
        (color::WORK_AREA, p.work_area),
        (color::ACCENT, p.accent),
        (color::FOCUS, p.accent),
        (color::PLAYHEAD, p.playhead),
        (color::ACCENT_HOVER, p.accent_hover),
        (color::ACCENT_DIM, p.accent_dim),
        (color::TOOL_SELECTED, p.accent_fill),
        (crate::dialog::OK_FILL, p.accent_fill),
        (crate::dialog::OK_HOVER, p.accent_fill_hover),
        (color::TITLE_BAR, p.title_bar),
        (color::TITLE_TEXT, p.title_text),
        (color::CACHE_GREEN, p.success),
    ] {
        assert_eq!(look.map(token), want, "{token:?}");
    }
    // AE's borders in #4b4b4b are not selections.
    assert_eq!(look.map(Color32::from_gray(0x4b)), p.control);
    // Labels, images and other colors are left alone.
    for label in s.labels {
        assert_eq!(look.map(label), label);
    }
    assert_eq!(look.map(Color32::TRANSPARENT), Color32::TRANSPARENT);
    // See-through colors keep their opacity: the marquee's accent wash.
    let wash = Color32::from_rgba_unmultiplied(0x40, 0x96, 0xf3, 30);
    let mapped = look.map(wash);
    assert_eq!(mapped.a(), 30);
    let back = Color32::from_rgba_premultiplied(mapped.r(), mapped.g(), mapped.b(), 30);
    let [r, g, b, _] = back.to_srgba_unmultiplied();
    let accent = p.accent;
    assert!(
        [r, g, b]
            .iter()
            .zip([accent.r(), accent.g(), accent.b()])
            .all(|(x, y)| x.abs_diff(y) <= 6),
        "{back:?} vs {accent:?}"
    );
    // Text on buttons keeps its color while a dialog fades in.
    let fading = color::ON_ACCENT.gamma_multiply(0.6);
    let [r, g, b, a] = look.map(fading).to_srgba_unmultiplied();
    assert!(a > 0);
    let ink = p.on_accent;
    assert!(
        [r, g, b]
            .iter()
            .zip([ink.r(), ink.g(), ink.b()])
            .all(|(x, y)| x.abs_diff(y) <= 3),
        "{:?}",
        [r, g, b]
    );
    // A light skin turns AE's dark grays light and its text dark.
    let light = Look::new(skin("vscode-light"));
    assert!(luminance(light.map(color::PANEL)) > 0.8);
    assert!(luminance(light.map(color::TEXT)) < 0.1);
    // Dark text on a light label stays dark.
    assert!(luminance(light.map(color::PANEL_DARK_TEXT)) < 0.1);
}

/// Duplicating the Adobe skin as a custom one keeps AE's look.
#[test]
fn adobe_palette_maps_tokens_to_themselves() {
    let look = Look::new(skin(ADOBE));
    for token in [
        color::APP_BG,
        color::PANEL,
        color::FIELD,
        color::FIELD_HOVER,
        color::TIMELINE_BG,
        color::HOVER,
        color::ROW,
        color::DIVIDER,
        color::BUTTON_ON,
        color::TEXT_DISABLED,
        color::TEXT_DIM,
        color::TEXT,
        color::TEXT_STRONG,
        color::ACCENT,
        color::ACCENT_DIM,
        color::TITLE_BAR,
        color::WORK_AREA,
    ] {
        assert_eq!(look.map(token), token, "{token:?}");
    }
}

#[test]
fn labels_are_not_mapped_as_roles() {
    for s in presets() {
        let look = Look::new(s);
        for (i, label) in s.labels.iter().enumerate() {
            assert_eq!(look.map(*label), *label, "{} {}", s.id, LABEL_KEYS[i]);
        }
    }
}

#[test]
fn files_round_trip() {
    for s in presets() {
        let back = Skin::from_toml(&s.id, &s.to_toml()).unwrap();
        assert_eq!(&back, s, "TOML {}", s.id);
        let back = Skin::from_json(&s.id, &s.to_json()).unwrap();
        assert_eq!(&back, s, "JSON {}", s.id);
    }
}

#[test]
fn a_partial_file_takes_the_rest_from_its_base() {
    let s = Skin::from_toml(
        "custom-1",
        "name = \"Mine\"\nbase = \"nord\"\n[colors]\naccent = \"#ff0000\"\n[labels]\nred = \"#00ff00\"\n",
    )
    .unwrap();
    let nord = skin("nord");
    assert_eq!(s.colors.accent, Color32::RED);
    assert_eq!(s.labels[0], Color32::GREEN);
    assert_eq!(s.colors.panel, nord.colors.panel);
    assert_eq!(s.labels[1..], nord.labels[1..]);
    assert!(!s.light);
    assert!(s.is_custom());
    // Unknown keys (a newer BAE's) are skipped.
    assert!(Skin::from_toml("custom-2", "[colors]\nsparkle = \"#ffffff\"\n").is_ok());
    assert_eq!(
        Skin::from_toml("custom-3", "[colors]\naccent = \"red\"\n"),
        Err(SkinError::Color {
            key: "accent".into(),
            value: "red".into()
        })
    );
    assert!(matches!(
        Skin::from_toml("custom-4", "[colors\n"),
        Err(SkinError::Syntax(_))
    ));
}

#[test]
fn key_colors_move_their_family() {
    let mut s = skin("bae").clone();
    let before = s.colors;
    let new_panel = Color32::from_rgb(0x2a, 0x1d, 0x1d);
    s.set_key_color(KeyColor::Background, new_panel);
    assert_eq!(s.colors.panel, new_panel);
    // The other grounds moved the same way: still lighter / darker than the panel.
    assert!(luminance(s.colors.surface) > luminance(s.colors.panel));
    assert!(luminance(s.colors.field) < luminance(s.colors.panel));
    assert!(s.colors.surface.r() > before.surface.r());
    // Text and accent did not.
    assert_eq!(s.colors.text, before.text);
    assert_eq!(s.colors.accent, before.accent);
    assert!(!s.light);

    s.set_key_color(KeyColor::Background, Color32::from_gray(0xf0));
    assert!(s.light, "a light background makes a light skin");

    // A light accent gets dark text on its buttons.
    let mut s = skin("bae").clone();
    s.set_key_color(KeyColor::Accent, Color32::from_rgb(0xff, 0xd0, 0x60));
    assert_eq!(s.colors.accent, Color32::from_rgb(0xff, 0xd0, 0x60));
    assert!(contrast(s.colors.on_accent, s.colors.accent_fill) >= 4.5);
    assert_eq!(s.colors.playhead, skin("bae").colors.playhead);
}

#[test]
fn color_math_matches_known_values() {
    assert!((contrast(Color32::WHITE, Color32::BLACK) - 21.0).abs() < 0.01);
    assert!((contrast(color::TEXT, color::PANEL) - 7.86).abs() < 0.01);
    for c in [
        Color32::from_rgb(0x2f, 0xd2, 0xb8),
        Color32::from_rgb(0x1b, 0x1f, 0x2e),
        Color32::from_gray(0x80),
    ] {
        let (l, a, b) = oklab(c);
        assert_eq!(from_oklab(l, a, b), c);
    }
}
