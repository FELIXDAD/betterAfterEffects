//! The fonts scripts see: `app.fonts`, `project.usedFonts` and
//! `project.replaceFont`.

use bae_model::{PrimPath, Stage, TextDocument, Time, Value};
use bae_motion::query;
use bae_text::{FontDetails, FontSystem, Outlines};
use serde_json::{Value as Json, json};

use crate::host::RunState;

const SOURCE: &str = "text:source";

fn face(d: &FontDetails, stands_in: bool) -> Json {
    // CTFontTechnology and CTFontType.
    let (technology, kind) = match (d.outlines, d.signed) {
        (Outlines::TrueType, false) => (12413, 12613),
        (Outlines::TrueType, true) => (12413, 12619),
        (Outlines::Cff, _) => (12412, 12617),
        (Outlines::CffById, _) => (12414, 12618),
    };
    json!({
        "postScriptName": d.postscript_name, "familyName": d.family, "styleName": d.style,
        "fullName": d.full_name, "nativeFamilyName": d.native_family,
        "nativeStyleName": d.native_style, "nativeFullName": d.native_full_name,
        "location": d.location.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default(),
        "version": d.version, "technology": technology, "type": kind,
        "hasDesignAxes": !d.axes.is_empty(), "isSubstitute": stands_in, "prefix": d.prefix,
        "axes": d.axes.iter().map(|(axis, value)| json!({
            "name": axis.name, "tag": axis.tag, "min": axis.min, "max": axis.max,
            "default": axis.default, "value": value,
        })).collect::<Vec<_>>(),
        "isFromAdobeFonts": false, "familyPrefix": "",
    })
}

/// The face called `name`, one family's faces, or every family's.
pub(crate) fn installed(args: &Json) -> Result<Json, String> {
    bae_text::wait_for_fonts();
    let fonts = bae_text::system_fonts();
    let mut fonts = fonts.lock();
    let fonts = fonts.get_or_insert_with(FontSystem::new);
    if let Some(name) = args["name"].as_str() {
        if let Some(d) = fonts.details_of(name) {
            return Ok(face(&d, false));
        }
        // A font that is not installed goes by its PostScript name; the file
        // is the one its text is drawn with.
        let (family, style) = name.split_once('-').unwrap_or((name, "Regular"));
        let mut d = fonts
            .details_of(bae_motion::text::DEFAULT_FONT)
            .unwrap_or_default();
        name.clone_into(&mut d.postscript_name);
        for field in [&mut d.family, &mut d.native_family] {
            family.clone_into(field);
        }
        for field in [&mut d.style, &mut d.native_style] {
            style.clone_into(field);
        }
        let full = format!("{family} {style}");
        d.native_full_name.clone_from(&full);
        d.full_name = full;
        return Ok(face(&d, true));
    }
    let faces =
        |family: Vec<FontDetails>| -> Vec<Json> { family.iter().map(|d| face(d, false)).collect() };
    if let Some(family) = args["family"].as_str() {
        return Ok(json!(faces(fonts.details(family))));
    }
    // The system's own interface fonts are not for texts.
    let families = fonts.families().into_iter();
    let families: Vec<_> = families.filter(|f| !f.starts_with('.')).collect();
    let all = families.iter().map(|f| faces(fonts.details(f)));
    Ok(all.filter(|f| !f.is_empty()).collect())
}

/// Every text of the comps' layers, with the time of its key.
fn texts(stage: &Stage) -> Vec<(PrimPath, Option<Time>, TextDocument)> {
    let mut out = Vec::new();
    for comp in query::comps(stage) {
        for layer in query::comp_layers(stage, &comp) {
            let Some(spec) = query::attr_spec(stage, &layer, SOURCE) else {
                continue;
            };
            let mut add = |time, value: &Value| {
                if let Value::TextDocument(doc) = value {
                    out.push((layer.clone(), time, (**doc).clone()));
                }
            };
            if spec.is_animated() {
                for (t, key) in &spec.keyframes {
                    add(Some(*t), &key.value);
                }
            } else if let Some(value) = &spec.value {
                add(None, value);
            }
        }
    }
    out
}

fn fonts_of(doc: &TextDocument) -> impl Iterator<Item = &String> {
    let base = doc.runs.first().is_none_or(|r| r.start > 0);
    let base = base.then_some(&doc.style.font);
    base.into_iter()
        .chain(doc.runs.iter().map(|r| &r.style.font))
}

/// The fonts of the texts, each with the layers (and key times) it is in.
pub(crate) fn used(stage: &Stage) -> Json {
    let mut out: Vec<(String, Vec<Json>)> = Vec::new();
    for (layer, time, doc) in texts(stage) {
        let at = json!({
            "layerID": stage.persistent_id(&layer) as u64,
            "layerTimeD": time.map_or(0.0, Time::as_seconds),
        });
        for font in fonts_of(&doc) {
            let entry = match out.iter_mut().find(|(name, _)| name == font) {
                Some(entry) => entry,
                None => out.push_mut((font.clone(), Vec::new())),
            };
            if entry.1.last() != Some(&at) {
                entry.1.push(at.clone());
            }
        }
    }
    json!(
        out.iter()
            .map(|(font, at)| json!({"font": font, "usedAt": at}))
            .collect::<Vec<_>>()
    )
}

/// `from` becomes `to` in every text; whether there was any.
pub(crate) fn replace(s: &mut RunState<'_, '_, '_>, from: &str, to: &str) -> Result<Json, String> {
    let mut any = false;
    for (layer, time, mut doc) in texts(s.stage()) {
        if !fonts_of(&doc).any(|f| f == from) {
            continue;
        }
        let styles = doc.runs.iter_mut().map(|r| &mut r.style);
        for style in std::iter::once(&mut doc.style).chain(styles) {
            if style.font == from {
                to.clone_into(&mut style.font);
            }
        }
        let mut params = json!({"path": layer, "attr": SOURCE,
            "value": Value::TextDocument(Box::new(doc))});
        let id = match time {
            Some(t) => {
                params["time"] = json!(t);
                "attr.set_at"
            }
            None => "attr.set",
        };
        s.invoke(id, params)?;
        any = true;
    }
    Ok(json!(any))
}
