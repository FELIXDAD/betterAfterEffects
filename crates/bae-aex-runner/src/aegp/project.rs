//! The AEGP Proj suite, every version by name: AE always has one project open,
//! and plug-ins ask for it and walk its items (Trapcode Geo, while it
//! renders). Its items are what the runner knows of: the effect's comp while a
//! frame renders (the active comp in idle time), then the comps and footage
//! its layers show.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::sync::Mutex;

use after_effects_sys as ae;

use super::script::{idle_comp, item_handle, item_of, source_handle, utf16_handle};
use super::{STUB_SLOTS, Stub, bad, by_name, draws, frame_now, fresh, idle, locked, ok};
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
    match unsafe { fresh(out) } {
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
        if let Some(out) = unsafe { fresh(out) } {
            *out = std::ptr::null_mut();
        }
        return crate::gaps::refused(ae::A_Err_PARAMETER as ae::A_Err);
    }
    // SAFETY: the plug-in's out value.
    unsafe { put(out, project()) }
}

/// The file the project is in; nothing before it is saved.
fn path() -> String {
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    let known = frame.and_then(|f| f.comp_info.as_ref()?.project.clone());
    known
        .or_else(|| {
            let asked = "(app.project.file ? app.project.file.fsName : '')";
            super::script::run_script(asked)?.ok()
        })
        .unwrap_or_default()
}

/// AEGP_GetProjectPath: a UTF-16 handle, of an empty text before the project is saved (AE
/// 26.2.1).
unsafe extern "C" fn project_path(p: ae::AEGP_ProjectH, out: *mut ae::AEGP_MemHandle) -> ae::A_Err {
    if !is_project(p) {
        // SAFETY: the plug-in's out value, or null.
        if let Some(out) = unsafe { fresh(out) } {
            *out = std::ptr::null_mut();
        }
        return bad();
    }
    if out.is_null() {
        return bad();
    }
    // SAFETY: the plug-in's out value.
    unsafe { put(out, utf16_handle(&path())) }
}

/// AEGP_GetProjectName: the name of its file, in UTF-8. (Before it is saved AE has one in
/// its language, and none where it renders.)
unsafe extern "C" fn project_name(p: ae::AEGP_ProjectH, out: *mut std::ffi::c_char) -> ae::A_Err {
    if !is_project(p) || out.is_null() {
        return bad();
    }
    let path = path();
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let most = ae::AEGP_MAX_PROJ_NAME_SIZE as usize - 1;
    let end = (0..=name.len().min(most)).rev();
    let end = end.into_iter().find(|n| name.is_char_boundary(*n));
    let name = &name.as_bytes()[..end.unwrap_or(0)];
    // SAFETY: the plug-in's buffer of AEGP_MAX_PROJ_NAME_SIZE bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(name.as_ptr().cast(), out, name.len());
        *out.add(name.len()) = 0;
    }
    ok()
}

/// AEGP_ProjectIsDirty: not where AE renders, which has a copy of it.
unsafe extern "C" fn is_dirty(p: ae::AEGP_ProjectH, out: *mut ae::A_Boolean) -> ae::A_Err {
    if !is_project(p) {
        return bad();
    }
    let said = super::script::run_script("String(app.project.dirty)");
    let dirty = said.is_some_and(|said| said.is_ok_and(|said| said == "true"));
    // SAFETY: the plug-in's out value.
    unsafe { put(out, dirty.into()) }
}

/// AEGP_GetProjectRootFolder: the folder every item is in.
unsafe extern "C" fn root_folder(p: ae::AEGP_ProjectH, out: *mut ae::AEGP_ItemH) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
    if !is_project(p) {
        return bad();
    }
    // SAFETY: the plug-in's out value.
    unsafe { put(out, item_handle(super::items::ROOT)) }
}

/// Whether nothing is known of the project: the plug-in is set up without one, and AE
/// (26.2.1) tells it then of a new one.
fn no_project() -> bool {
    // SAFETY: called while the plug-in runs a command or an idle hook.
    unsafe { running() }.is_some_and(|c| c.frame.is_none() && c.dialog.is_none())
}

/// AEGP_GetProjectBitDepth: the depth of the frame rendering, or else the project's.
unsafe extern "C" fn bit_depth(p: ae::AEGP_ProjectH, out: *mut ae::AEGP_ProjBitDepth) -> ae::A_Err {
    if !is_project(p) {
        return bad();
    }
    // SAFETY: called while the plug-in runs a command or an idle hook.
    let frame = unsafe { running() }.and_then(|c| c.frame.as_ref());
    // (What a plug-in is shown while the user works with it has 8 bits, whatever the project.)
    let frame = frame.filter(|_| draws());
    let depth = match frame.map(|f| crate::host::world_format(&f.input)) {
        Some(crate::host::ARGB64) => ae::AEGP_ProjBitDepth_16,
        Some(crate::host::ARGB128) => ae::AEGP_ProjBitDepth_32,
        Some(_) => ae::AEGP_ProjBitDepth_8,
        None if no_project() => ae::AEGP_ProjBitDepth_8,
        None => match idle::run("String(app.project.bitsPerChannel)").as_deref() {
            Ok("16") => ae::AEGP_ProjBitDepth_16,
            Ok("32") => ae::AEGP_ProjBitDepth_32,
            Ok(_) => ae::AEGP_ProjBitDepth_8,
            Err(e) => return *e,
        },
    };
    // SAFETY: the plug-in's out value.
    unsafe { put(out, depth as ae::AEGP_ProjBitDepth) }
}

/// Changes the project with the ExtendScript statements `set` in idle time; AE refuses that
/// while it renders.
fn change(p: ae::AEGP_ProjectH, set: &str) -> ae::A_Err {
    if !is_project(p) {
        return bad();
    }
    if draws() {
        return locked();
    }
    idle::run(&format!("(function () {{ {set} }})()")).map_or_else(|e| e, |_| ok())
}

/// AEGP_SetProjectBitDepth.
unsafe extern "C" fn set_bit_depth(
    p: ae::AEGP_ProjectH,
    depth: ae::AEGP_ProjBitDepth,
) -> ae::A_Err {
    let bits = match depth as u32 {
        d if d == ae::AEGP_ProjBitDepth_8 as u32 => 8,
        d if d == ae::AEGP_ProjBitDepth_16 as u32 => 16,
        d if d == ae::AEGP_ProjBitDepth_32 as u32 => 32,
        _ => return bad(),
    };
    change(p, &format!("app.project.bitsPerChannel = {bits};"))
}

/// Whether the project shows time in frames.
fn in_frames(p: ae::AEGP_ProjectH) -> Result<bool, ae::A_Err> {
    if !is_project(p) {
        return Err(bad());
    }
    // SAFETY: called while the plug-in runs a command or an idle hook.
    if let Some(f) = unsafe { frame_now() } {
        return Ok(f.comp_info.as_ref().is_some_and(|c| c.display.frames));
    }
    if no_project() {
        return Ok(false);
    }
    let asked = "String(app.project.timeDisplayType === TimeDisplayType.FRAMES)";
    Ok(idle::run(asked)? == "true")
}

fn show_frames(p: ae::AEGP_ProjectH, frames: bool) -> ae::A_Err {
    let kind = if frames { "FRAMES" } else { "TIMECODE" };
    change(
        p,
        &format!("app.project.timeDisplayType = TimeDisplayType.{kind};"),
    )
}

/// AEGP_GetProjectTimeDisplay: timecode or frames. What BAE has no setting for is as in a
/// new project.
unsafe extern "C" fn time_display(
    p: ae::AEGP_ProjectH,
    out: *mut ae::AEGP_TimeDisplay3,
) -> ae::A_Err {
    let mode = match in_frames(p) {
        Ok(true) => ae::AEGP_TimeDisplay_FRAMES,
        Ok(false) => ae::AEGP_TimeDisplay_TIMECODE,
        Err(e) => return e,
    };
    let source = ae::AEGP_SourceTimecode_SOURCE_TIMECODE;
    let shown = ae::AEGP_TimeDisplay3 {
        display_mode: mode as ae::AEGP_TimeDisplayMode,
        footage_display_mode: source as ae::AEGP_SourceTimecodeDisplayMode,
        display_dropframeB: 0,
        use_feet_framesB: 0,
        timebaseC: 30,
        frames_per_footC: ae::AEGP_FramesPerFoot_35MM as ae::A_char,
        frames_display_mode: ae::AEGP_Frames_ZERO_BASED as ae::AEGP_FramesDisplayMode,
    };
    // SAFETY: the plug-in's out value.
    unsafe { put(out, shown) }
}

/// AEGP_SetProjectTimeDisplay: timecode or frames.
unsafe extern "C" fn set_time_display(
    p: ae::AEGP_ProjectH,
    to: *const ae::AEGP_TimeDisplay3,
) -> ae::A_Err {
    // SAFETY: the plug-in's value.
    match unsafe { to.as_ref() } {
        Some(to) => show_frames(
            p,
            to.display_mode as u32 == ae::AEGP_TimeDisplay_FRAMES as u32,
        ),
        None => bad(),
    }
}

/// The two of version 8.
unsafe extern "C" fn time_display8(
    p: ae::AEGP_ProjectH,
    out: *mut ae::AEGP_TimeDisplay2,
) -> ae::A_Err {
    let kind = match in_frames(p) {
        Ok(true) => ae::AEGP_TimeDisplayType_FRAMES,
        Ok(false) => ae::AEGP_TimeDisplayType_TIMECODE,
        Err(e) => return e,
    };
    let shown = ae::AEGP_TimeDisplay2 {
        time_display_type: kind as ae::AEGP_TimeDisplayType,
        timebaseC: 30,
        non_drop_30B: 1,
        frames_per_footC: ae::AEGP_FramesPerFoot_35MM as ae::A_char,
        starting_frameL: 0,
        auto_timecode_baseB: 1,
    };
    // SAFETY: the plug-in's out value.
    unsafe { put(out, shown) }
}

unsafe extern "C" fn set_time_display8(
    p: ae::AEGP_ProjectH,
    to: *const ae::AEGP_TimeDisplay2,
) -> ae::A_Err {
    let frames = ae::AEGP_TimeDisplayType_FRAMES as u32;
    // SAFETY: the plug-in's value.
    match unsafe { to.as_ref() } {
        Some(to) => show_frames(p, to.time_display_type as u32 == frames),
        None => bad(),
    }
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
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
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
    // SAFETY: the plug-in's out value.
    let _ = unsafe { fresh(out) };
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

fn implemented(version: i32) -> Vec<(&'static str, Stub)> {
    macro_rules! f {
        ($name:literal, $f:expr, $ty:ty) => {
            ($name, slot!($f, $ty))
        };
    }
    type P = ae::AEGP_ProjectH;
    type E = ae::A_Err;
    type Shown8 = unsafe extern "C" fn(P, *mut ae::AEGP_TimeDisplay2) -> E;
    type SetShown8 = unsafe extern "C" fn(P, *const ae::AEGP_TimeDisplay2) -> E;
    type Shown = unsafe extern "C" fn(P, *mut ae::AEGP_TimeDisplay3) -> E;
    type SetShown = unsafe extern "C" fn(P, *const ae::AEGP_TimeDisplay3) -> E;
    let (shown, set_shown) = match version {
        8 => (
            slot!(time_display8, Shown8),
            slot!(set_time_display8, SetShown8),
        ),
        _ => (
            slot!(time_display, Shown),
            slot!(set_time_display, SetShown),
        ),
    };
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
            "AEGP_GetProjectPath",
            project_path,
            unsafe extern "C" fn(P, *mut ae::AEGP_MemHandle) -> E
        ),
        f!(
            "AEGP_GetProjectName",
            project_name,
            unsafe extern "C" fn(P, *mut std::ffi::c_char) -> E
        ),
        f!(
            "AEGP_ProjectIsDirty",
            is_dirty,
            unsafe extern "C" fn(P, *mut ae::A_Boolean) -> E
        ),
        f!(
            "AEGP_GetProjectBitDepth",
            bit_depth,
            unsafe extern "C" fn(P, *mut ae::AEGP_ProjBitDepth) -> E
        ),
        f!(
            "AEGP_SetProjectBitDepth",
            set_bit_depth,
            unsafe extern "C" fn(P, ae::AEGP_ProjBitDepth) -> E
        ),
        ("AEGP_GetProjectTimeDisplay", shown),
        ("AEGP_SetProjectTimeDisplay", set_shown),
    ]
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`: each slot by its function's name in that
/// version (from the SDK's struct; `None` for a version AE never had).
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    by_name(ae::kAEGPProjSuite, version, &implemented(version), &TABLES)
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

    /// The project's file: where a frame of it renders, and before it was saved, where AE
    /// 26.2.1 gives a handle of nothing and no error.
    #[test]
    fn where_the_project_is() {
        use bae_aex_host::ipc::Depth;
        let mut pixels = [0u8; 32];
        let mut input = crate::host::World {
            width: 4,
            height: 2,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels,
        };
        let when = crate::host::tests::still_frame();
        for (file, path, name) in [
            (None, "", ""),
            (Some("/films/x 测试.aep"), "/films/x 测试.aep", "x 测试.aep"),
            (Some(r"D:\films\a.bae"), r"D:\films\a.bae", "a.bae"),
        ] {
            crate::host::Call::running_frame(when, &mut input, &mut [], &[], true, |call| {
                let info = call.frame.as_mut().unwrap();
                let mut comp = super::super::comp::alone(&when);
                comp.project = file.map(str::to_owned);
                info.comp_info = Some(comp);
                let mut handle = std::ptr::dangling_mut();
                let mut said = [1; ae::AEGP_MAX_PROJ_NAME_SIZE as usize];
                let mut dirty = 1;
                // SAFETY: the project's handle; out values are locals.
                unsafe {
                    assert_eq!(project_path(project(), &mut handle), ok());
                    let units = super::super::script::taken_block(handle);
                    let units = units.chunks(2).map(|b| u16::from_ne_bytes([b[0], b[1]]));
                    let text = String::from_utf16(&units.collect::<Vec<_>>()).unwrap();
                    assert_eq!(text, format!("{path}\0"));
                    assert_eq!(project_name(project(), said.as_mut_ptr()), ok());
                    let said = std::ffi::CStr::from_ptr(said.as_ptr());
                    assert_eq!(said.to_str(), Ok(name));
                    assert_eq!(is_dirty(project(), &mut dirty), ok());
                    assert_eq!(dirty, 0);
                    // No handle that is none, whatever was there.
                    let mut handle = std::ptr::dangling_mut();
                    assert_ne!(project_path(std::ptr::null_mut(), &mut handle), ok());
                    assert!(handle.is_null());
                }
            });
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
