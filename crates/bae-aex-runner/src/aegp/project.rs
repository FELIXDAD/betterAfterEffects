//! The AEGP Proj suite, every version by name: AE always has one project open,
//! and plug-ins ask for it and walk its items (Trapcode Geo, while it
//! renders). Its items are what the runner knows of: the effect's comp while a
//! frame renders (the active comp in idle time), then the comps and footage
//! its layers show.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::sync::Mutex;

use after_effects_sys as ae;

use super::script::{idle_comp, item_handle, item_of, source_handle};
use super::{STUB_SLOTS, Stub, bad, by_name, ok};
use crate::host::running;

/// The project's handle: the address of this, the one project there is.
static PROJECT: u8 = 0;

fn project() -> ae::AEGP_ProjectH {
    (&raw const PROJECT).cast_mut().cast()
}

fn is_project(p: ae::AEGP_ProjectH) -> bool {
    std::ptr::eq(p.cast::<u8>(), &raw const PROJECT)
}

/// Writes `v` to the plug-in's `out`.
///
/// # Safety
/// `out` is null or the plug-in's out value.
unsafe fn put<T>(out: *mut T, v: T) -> ae::A_Err {
    // SAFETY: as the caller accepts.
    match unsafe { out.as_mut() } {
        Some(out) => {
            *out = v;
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetNumProjects: one, as in AE.
unsafe extern "C" fn num_projects(count: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    unsafe { put(count, 1) }
}

/// AEGP_GetProjectByIndex: the project, at index 0.
unsafe extern "C" fn project_by_index(index: ae::A_long, out: *mut ae::AEGP_ProjectH) -> ae::A_Err {
    if index != 0 {
        // (AE 26.2.1: A_Err_PARAMETER, and nothing.)
        // SAFETY: the plug-in's out value, or null.
        if let Some(out) = unsafe { out.as_mut() } {
            *out = std::ptr::null_mut();
        }
        return crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err);
    }
    // SAFETY: the plug-in's out value.
    unsafe { put(out, project()) }
}

/// AEGP_GetProjectRootFolder: the folder every item is in.
unsafe extern "C" fn root_folder(p: ae::AEGP_ProjectH, out: *mut ae::AEGP_ItemH) -> ae::A_Err {
    if !is_project(p) {
        return bad();
    }
    // SAFETY: the plug-in's out value.
    unsafe { put(out, item_handle(super::items::ROOT)) }
}

/// AEGP_GetProjectBitDepth: the depth of the frame rendering.
unsafe extern "C" fn bit_depth(p: ae::AEGP_ProjectH, out: *mut ae::AEGP_ProjBitDepth) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    let (true, Some(frame)) = (is_project(p), frame) else {
        return bad();
    };
    let depth = match crate::host::world_format(&frame.input) {
        crate::host::ARGB64 => ae::AEGP_ProjBitDepth_16,
        crate::host::ARGB128 => ae::AEGP_ProjBitDepth_32,
        _ => ae::AEGP_ProjBitDepth_8,
    };
    // SAFETY: the plug-in's out value.
    unsafe { put(out, depth as ae::AEGP_ProjBitDepth) }
}

/// The project's items in order, as AE walks them: its root folder first,
/// then the effect's comp (the active one in idle time), then what the comp's
/// layers show, each once.
fn items() -> Vec<ae::AEGP_ItemH> {
    let root = item_handle(super::items::ROOT);
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let Some(frame) = (unsafe { running() }).and_then(|c| c.frame.as_ref()) else {
        let active = idle_comp().map(|c| item_handle(c.id));
        return std::iter::once(root).chain(active).collect();
    };
    let own = frame.comp_info.as_ref().map_or(0, |c| c.id);
    let mut ids = vec![own];
    let mut items = vec![root, item_handle(own)];
    for source in frame
        .comp
        .iter()
        .filter_map(|s| s.facts.as_ref()?.source.as_ref())
    {
        if !ids.contains(&source.id) {
            ids.push(source.id);
            items.push(source_handle(source));
        }
    }
    items
}

/// AEGP_GetFirstProjItem.
pub(super) unsafe extern "C" fn first_item(
    p: ae::AEGP_ProjectH,
    out: *mut ae::AEGP_ItemH,
) -> ae::A_Err {
    if !is_project(p) {
        return bad();
    }
    let first = items().first().copied().unwrap_or(std::ptr::null_mut());
    // SAFETY: the plug-in's out value.
    unsafe { put(out, first) }
}

/// AEGP_GetNextProjItem: null after the last.
pub(super) unsafe extern "C" fn next_item(
    p: ae::AEGP_ProjectH,
    item: ae::AEGP_ItemH,
    out: *mut ae::AEGP_ItemH,
) -> ae::A_Err {
    let Some((id, _)) = item_of(item).filter(|_| is_project(p)) else {
        return bad();
    };
    let items = items();
    let at = items
        .iter()
        .position(|i| item_of(*i).is_some_and(|(other, _)| other == id));
    let next = at
        .and_then(|at| items.get(at + 1).copied())
        .unwrap_or(std::ptr::null_mut());
    // SAFETY: the plug-in's out value.
    unsafe { put(out, next) }
}

fn implemented() -> Vec<(&'static str, Stub)> {
    macro_rules! f {
        ($name:literal, $f:expr, $ty:ty) => {
            ($name, slot!($f, $ty))
        };
    }
    type P = ae::AEGP_ProjectH;
    type E = ae::A_Err;
    vec![
        f!(
            "AEGP_GetNumProjects",
            num_projects,
            unsafe extern "C" fn(*mut ae::A_long) -> E
        ),
        f!(
            "AEGP_GetProjectByIndex",
            project_by_index,
            unsafe extern "C" fn(ae::A_long, *mut P) -> E
        ),
        f!(
            "AEGP_GetProjectRootFolder",
            root_folder,
            unsafe extern "C" fn(P, *mut ae::AEGP_ItemH) -> E
        ),
        f!(
            "AEGP_GetProjectBitDepth",
            bit_depth,
            unsafe extern "C" fn(P, *mut ae::AEGP_ProjBitDepth) -> E
        ),
    ]
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`: each slot by its function's name in that
/// version (from the SDK's struct; `None` for a version AE never had).
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    by_name(ae::kAEGPProjSuite, version, &implemented(), &TABLES)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One project, its root folder, and none at another index (AE 26.2.1:
    /// error 3 and null).
    #[test]
    fn one_project() {
        // SAFETY: out values are locals.
        unsafe {
            let mut n = 0;
            assert_eq!(num_projects(&mut n), ok());
            assert_eq!(n, 1);
            let mut p = std::ptr::null_mut();
            assert_eq!(project_by_index(0, &mut p), ok());
            assert!(is_project(p));
            let mut other = project();
            assert_eq!(
                project_by_index(1, &mut other),
                ae::A_Err_PARAMETER as ae::A_Err
            );
            assert!(other.is_null());
            let mut root = std::ptr::null_mut();
            assert_eq!(root_folder(p, &mut root), ok());
            assert_eq!(
                item_of(root).map(|(id, _)| id),
                Some(super::super::items::ROOT)
            );
            assert_ne!(root_folder(std::ptr::null_mut(), &mut root), ok());
        }
    }

    /// While a frame renders: the root folder (first in AE 26.2.1 too), the
    /// effect's comp, then each layer's source once, then nothing.
    #[test]
    fn the_items_of_a_frame() {
        use bae_aex_host::ipc::{CompLayer, Depth, IDENTITY, LayerFacts, LayerKind, SourceItem};
        let shows = |id: u32, source: u32| CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 10.0,
            stretch: 1.0,
            adjustment: false,
            three_d: false,
            kind: LayerKind::Av,
            to_world: Some(IDENTITY),
            effects: Vec::new(),
            streams: Vec::new(),
            facts: Some(LayerFacts {
                source: Some(SourceItem {
                    id: source,
                    kind: "footage".into(),
                    ..SourceItem::default()
                }),
                ..LayerFacts::default()
            }),
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
            definitions: Vec::new(),
            keys: None,
        };
        let comp = [shows(1, 14), shows(2, 15), shows(3, 14)];
        let mut pixels = [0u8; 32];
        let mut input = crate::host::World {
            width: 4,
            height: 2,
            depth: Depth::Sixteen,
            origin: [0, 0],
            pixels: &mut pixels,
        };
        let when = crate::host::tests::still_frame();
        crate::host::Call::running_frame(when, &mut input, &mut [], &comp, true, |_| {
            // SAFETY: the project's handle; out values are locals.
            unsafe {
                let mut item = std::ptr::null_mut();
                let mut seen = Vec::new();
                assert_eq!(first_item(project(), &mut item), ok());
                while !item.is_null() {
                    seen.push(item_of(item).unwrap().0);
                    let mut next = std::ptr::null_mut();
                    assert_eq!(next_item(project(), item, &mut next), ok());
                    item = next;
                }
                assert_eq!(seen, [super::super::items::ROOT, 0, 14, 15]);
                let mut depth = 0;
                assert_eq!(bit_depth(project(), &mut depth), ok());
                assert_eq!(depth as u32, ae::AEGP_ProjBitDepth_16 as u32);
            }
        });
    }
}
