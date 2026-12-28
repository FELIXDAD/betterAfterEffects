//! The AEGP Light suite: what kind of light a layer is, and the layer an environment light
//! shows. Changed in idle time only, through BAE's scripting, as the Layer suite does it.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::sync::Mutex;

use after_effects_sys as ae;

use super::idle::{self, give};
use super::layers::{change, frame_layer, idle_layer, related, sent};
use super::{STUB_SLOTS, Stub, bad, by_name, draws, fresh, locked, ok};

/// The kinds by AEGP_LightType, as BAE's documents and its scripting have them.
const KINDS: [(&str, &str); 5] = [
    ("parallel", "PARALLEL"),
    ("spot", "SPOT"),
    ("point", "POINT"),
    ("ambient", "AMBIENT"),
    ("environment", "ENVIRONMENT"),
];

fn no_light() -> ae::A_Err {
    crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err)
}

/// Layer `layer`'s kind of light, an index of [`KINDS`]; `None`: it is no light.
fn kind_of(layer: ae::AEGP_LayerH) -> Result<Option<usize>, ae::A_Err> {
    let kind = match sent(layer) {
        Some((_, facts)) => facts.light.map(|(kind, _)| kind),
        None => {
            let l = idle_layer(layer, "a light's kind")?;
            let names = KINDS.map(|(kind, name)| {
                format!("if (l.lightType === LightType.{name}) return '{kind}';")
            });
            let body = format!(
                "if (!(l instanceof LightLayer)) return ''; {} return '';",
                names.concat()
            );
            Some(idle::ask_layer(l, &body)?)
        }
    };
    Ok(KINDS.iter().position(|(k, _)| kind.as_deref() == Some(*k)))
}

unsafe extern "C" fn light_type(layer: ae::AEGP_LayerH, out: *mut ae::AEGP_LightType) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match (kind_of(layer), unsafe { fresh(out) }) {
        (Ok(Some(kind)), Some(out)) => {
            *out = kind as ae::AEGP_LightType;
            ok()
        }
        // (AE 26.2.1 says so of any layer that is none: a parallel light, no error.)
        (Ok(None), Some(_)) => ok(),
        (Err(e), _) => e,
        _ => bad(),
    }
}

unsafe extern "C" fn set_light_type(layer: ae::AEGP_LayerH, kind: ae::AEGP_LightType) -> ae::A_Err {
    if draws() {
        return locked();
    }
    match KINDS.get(kind as usize) {
        // (Only the Advanced 3D renderer has one: elsewhere AE makes it an ambient light.)
        Some((_, "ENVIRONMENT")) => change(
            layer,
            "if (!(l instanceof LightLayer)) throw new Error('no light'); \
             l.lightType = c.renderer === 'ADBE Calder' ? LightType.ENVIRONMENT : LightType.AMBIENT;",
        ),
        Some((_, name)) => change(
            layer,
            &format!(
                "if (!(l instanceof LightLayer)) throw new Error('no light'); l.lightType = LightType.{name};"
            ),
        ),
        None => no_light(),
    }
}

unsafe extern "C" fn light_source(layer: ae::AEGP_LayerH, out: *mut ae::AEGP_LayerH) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
    match kind_of(layer) {
        Ok(Some(_)) => {}
        Ok(None) => return no_light(),
        Err(e) => return e,
    }
    let source = match sent(layer) {
        Some((_, facts)) => {
            let source = facts.light.and_then(|(_, source)| source);
            Ok(source.and_then(frame_layer).unwrap_or(std::ptr::null_mut()))
        }
        None => related(layer, "a light's source", "l.lightSource || null"),
    };
    // SAFETY: as above.
    unsafe { give(source, out) }
}

unsafe extern "C" fn set_light_source(
    layer: ae::AEGP_LayerH,
    source: ae::AEGP_LayerH,
) -> ae::A_Err {
    if draws() {
        return locked();
    }
    let (own, to) = (idle::expr_of(layer), idle::expr_of(source));
    // (AE takes neither nothing nor the light itself.)
    let Some(to) = to.filter(|to| own.as_ref() != Some(to)) else {
        return bad();
    };
    change(layer, &format!("l.lightSource = {to};"))
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`.
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    type L = ae::AEGP_LayerH;
    type E = ae::A_Err;
    let given = [
        (
            "AEGP_GetLightType",
            slot!(
                light_type,
                unsafe extern "C" fn(L, *mut ae::AEGP_LightType) -> E
            ),
        ),
        (
            "AEGP_SetLightType",
            slot!(
                set_light_type,
                unsafe extern "C" fn(L, ae::AEGP_LightType) -> E
            ),
        ),
        (
            "AEGP_GetLightSource",
            slot!(light_source, unsafe extern "C" fn(L, *mut L) -> E),
        ),
        (
            "AEGP_SetLightSource",
            slot!(set_light_source, unsafe extern "C" fn(L, L) -> E),
        ),
    ];
    by_name(ae::kAEGPLightSuite, version, &given, &TABLES)
}
