//! The AEGP Dynamic Stream suite, every version by name: the property
//! trees of the comp's layers as BAE sent them with the frame
//! ([`bae_aex_host::ipc::CompLayer::tree`]). A plug-in that walks a layer
//! BAE sent no tree for makes the frame render again with the trees
//! (BAE learns the plug-in walks layers). Trees change only through AE's
//! own edits, which BAE does not take from plug-ins: those are refused.

// SDK constants are u32 on macOS and i32 on Windows: casts are uniform.
#![allow(clippy::unnecessary_cast)]

use std::ffi::{CStr, c_char};
use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ipc::StreamGroup;

use super::streams::{StreamRef, new_stream, stream};
use super::{STUB_SLOTS, Stub, bad, by_name, ok};
use crate::host::{FrameCall, TreeEntry, When, running};

/// # Safety
/// Called while the plug-in runs a command.
unsafe fn frame<'a>() -> Option<&'a mut FrameCall> {
    // SAFETY: as the caller accepts.
    unsafe { running() }?.frame.as_mut()
}

/// The tree of layer `layer` in `frame`.
pub(super) fn tree(frame: &FrameCall, layer: u32) -> Option<&[TreeEntry]> {
    frame
        .comp
        .iter()
        .find(|s| s.when.layer.id == layer)
        .map(|s| s.tree.as_slice())
}

/// Node `index` of layer `layer`'s tree.
pub(super) fn entry(frame: &FrameCall, layer: u32, index: u32) -> Option<&TreeEntry> {
    tree(frame, layer)?.get(index as usize)
}

/// The tree node a stream handle is.
///
/// # Safety
/// Called while the plug-in runs a command; `h` is null or a stream the
/// runner gave out.
unsafe fn node<'a>(h: ae::AEGP_StreamRefH) -> Option<(&'a TreeEntry, u32, u32)> {
    // SAFETY: as the caller accepts.
    let (frame, s) = unsafe { (frame()?, stream(h)?) };
    let StreamRef::Tree { layer, index } = s else {
        return None;
    };
    Some((entry(frame, layer, index)?, layer, index))
}

/// Writes `v` to the plug-in's out value.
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

/// AEGP_GetNewStreamRefForLayer: the layer's root group.
unsafe extern "C" fn for_layer(
    _: ae::AEGP_PluginID,
    layer: ae::AEGP_LayerH,
    out: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: called in a command; layer handles are `When`s first.
    let (Some(frame), Some(when)) = (unsafe { frame() }, unsafe { layer.cast::<When>().as_ref() })
    else {
        return bad();
    };
    let id = when.layer.id;
    if tree(frame, id).is_none_or(<[TreeEntry]>::is_empty) {
        frame.trees_wanted = true;
        return ae::A_Err_GENERIC as ae::A_Err;
    }
    // SAFETY: the plug-in's out value.
    unsafe {
        put(
            out,
            new_stream(StreamRef::Tree {
                layer: id,
                index: 0,
            }),
        )
    }
}

/// AEGP_GetStreamDepth: 0 for the layer, 1 for its groups …
unsafe extern "C" fn depth(h: ae::AEGP_StreamRefH, out: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle.
    let Some((_, layer, mut index)) = (unsafe { node(h) }) else {
        return bad();
    };
    // SAFETY: as above.
    let Some(tree) = (unsafe { frame() }).and_then(|f| tree(f, layer)) else {
        return bad();
    };
    let mut d = 0;
    while let Some(parent) = tree[index as usize].parent {
        (d, index) = (d + 1, parent);
    }
    // SAFETY: the plug-in's out value.
    unsafe { put(out, d) }
}

/// AEGP_GetStreamGroupingType.
unsafe extern "C" fn grouping(
    h: ae::AEGP_StreamRefH,
    out: *mut ae::AEGP_StreamGroupingType,
) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle.
    let kind = match unsafe { node(h) } {
        Some((e, ..)) => match e.node.group {
            StreamGroup::Leaf => ae::AEGP_StreamGroupingType_LEAF,
            StreamGroup::Named => ae::AEGP_StreamGroupingType_NAMED_GROUP,
            StreamGroup::Indexed => ae::AEGP_StreamGroupingType_INDEXED_GROUP,
        },
        // Effect parameter, layer and mask streams are properties.
        // SAFETY: as above.
        None if unsafe { stream(h) }.is_some() => ae::AEGP_StreamGroupingType_LEAF,
        None => return bad(),
    };
    // SAFETY: the plug-in's out value.
    unsafe { put(out, kind as ae::AEGP_StreamGroupingType) }
}

/// AEGP_GetNumStreamsInGroup.
unsafe extern "C" fn count(h: ae::AEGP_StreamRefH, out: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle and out value.
    match unsafe { node(h) } {
        // SAFETY: the plug-in's out value.
        Some((e, ..)) if e.node.group != StreamGroup::Leaf => unsafe {
            put(out, e.children.len() as ae::A_long)
        },
        _ => bad(),
    }
}

/// AEGP_GetDynamicStreamFlags: everything BAE sends shows and is enabled.
unsafe extern "C" fn flags(h: ae::AEGP_StreamRefH, out: *mut ae::AEGP_DynStreamFlags) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle and out value.
    match unsafe { node(h) } {
        // SAFETY: the plug-in's out value.
        Some(_) => unsafe { put(out, 0) },
        None => bad(),
    }
}

/// AEGP_GetNewStreamRefByIndex.
unsafe extern "C" fn by_index(
    _: ae::AEGP_PluginID,
    parent: ae::AEGP_StreamRefH,
    index: ae::A_long,
    out: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle and out value.
    let Some((e, layer, _)) = (unsafe { node(parent) }) else {
        return bad();
    };
    match usize::try_from(index).ok().and_then(|i| e.children.get(i)) {
        // SAFETY: as above.
        Some(&child) => unsafe {
            put(
                out,
                new_stream(StreamRef::Tree {
                    layer,
                    index: child,
                }),
            )
        },
        None => bad(),
    }
}

/// AEGP_GetNewStreamRefByMatchname: the group's member with that match
/// name (AE errs without one).
unsafe extern "C" fn by_match_name(
    _: ae::AEGP_PluginID,
    parent: ae::AEGP_StreamRefH,
    name: *const c_char,
    out: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle and NUL-terminated
    // name.
    let (Some((e, layer, _)), false) = (unsafe { node(parent) }, name.is_null()) else {
        return bad();
    };
    // SAFETY: as above.
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    // SAFETY: as above.
    let Some(tree) = (unsafe { frame() }).and_then(|f| tree(f, layer)) else {
        return bad();
    };
    let found = e
        .children
        .iter()
        .copied()
        .find(|&c| tree[c as usize].node.match_name == name);
    match found {
        // SAFETY: the plug-in's out value.
        Some(child) => unsafe {
            put(
                out,
                new_stream(StreamRef::Tree {
                    layer,
                    index: child,
                }),
            )
        },
        None => bad(),
    }
}

/// AEGP_GetMatchName: into the plug-in's AEGP_MAX_STREAM_MATCH_NAME_SIZE
/// buffer.
unsafe extern "C" fn match_name(h: ae::AEGP_StreamRefH, out: *mut c_char) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle.
    let (Some((e, ..)), false) = (unsafe { node(h) }, out.is_null()) else {
        return bad();
    };
    let bytes = e.node.match_name.as_bytes();
    let n = bytes
        .len()
        .min(ae::AEGP_MAX_STREAM_MATCH_NAME_SIZE as usize - 1);
    // SAFETY: the plug-in's buffer holds the SDK's size.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr().cast(), out, n);
        *out.add(n) = 0;
    }
    ok()
}

/// AEGP_GetNewParentStreamRef: null for the layer's root.
unsafe extern "C" fn parent(
    _: ae::AEGP_PluginID,
    h: ae::AEGP_StreamRefH,
    out: *mut ae::AEGP_StreamRefH,
) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle and out value.
    match unsafe { node(h) } {
        Some((e, layer, _)) => {
            let up = e.parent.map_or(std::ptr::null_mut(), |p| {
                new_stream(StreamRef::Tree { layer, index: p })
            });
            // SAFETY: as above.
            unsafe { put(out, up) }
        }
        None => bad(),
    }
}

/// AEGP_GetStreamIndexInParent.
unsafe extern "C" fn index_in_parent(h: ae::AEGP_StreamRefH, out: *mut ae::A_long) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle.
    let Some((e, layer, index)) = (unsafe { node(h) }) else {
        return bad();
    };
    // SAFETY: as above.
    let siblings = e
        .parent
        .and_then(|p| unsafe { frame() }.and_then(|f| entry(f, layer, p)));
    match siblings.and_then(|p| p.children.iter().position(|&c| c == index)) {
        // SAFETY: the plug-in's out value.
        Some(i) => unsafe { put(out, i as ae::A_long) },
        None => bad(),
    }
}

/// AEGP_GetStreamIsModified: BAE sends what differs from the defaults.
unsafe extern "C" fn is_modified(h: ae::AEGP_StreamRefH, out: *mut ae::A_Boolean) -> ae::A_Err {
    // SAFETY: called in a command; the plug-in's handle and out value.
    match unsafe { node(h) } {
        // SAFETY: the plug-in's out value.
        Some(_) => unsafe { put(out, 1) },
        None => bad(),
    }
}

/// AEGP_CanAddStream: plug-ins change no layer's properties in BAE.
unsafe extern "C" fn can_add(
    _: ae::AEGP_StreamRefH,
    _: *const c_char,
    out: *mut ae::A_Boolean,
) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    unsafe { put(out, 0) }
}

/// Adding, deleting, reordering, duplicating and renaming properties, and
/// changing their flags: refused.
unsafe extern "C" fn change() -> ae::A_Err {
    eprintln!("bae-aex-runner: a plug-in tried to change a layer's properties");
    ae::A_Err_GENERIC as ae::A_Err
}

fn implemented() -> Vec<(&'static str, Stub)> {
    type S = ae::AEGP_StreamRefH;
    type E = ae::A_Err;
    type P = ae::AEGP_PluginID;
    let change = slot!(change, unsafe extern "C" fn() -> E);
    vec![
        (
            "AEGP_GetNewStreamRefForLayer",
            slot!(
                for_layer,
                unsafe extern "C" fn(P, ae::AEGP_LayerH, *mut S) -> E
            ),
        ),
        (
            "AEGP_GetStreamDepth",
            slot!(depth, unsafe extern "C" fn(S, *mut ae::A_long) -> E),
        ),
        (
            "AEGP_GetStreamGroupingType",
            slot!(
                grouping,
                unsafe extern "C" fn(S, *mut ae::AEGP_StreamGroupingType) -> E
            ),
        ),
        (
            "AEGP_GetNumStreamsInGroup",
            slot!(count, unsafe extern "C" fn(S, *mut ae::A_long) -> E),
        ),
        (
            "AEGP_GetDynamicStreamFlags",
            slot!(
                flags,
                unsafe extern "C" fn(S, *mut ae::AEGP_DynStreamFlags) -> E
            ),
        ),
        (
            "AEGP_GetNewStreamRefByIndex",
            slot!(
                by_index,
                unsafe extern "C" fn(P, S, ae::A_long, *mut S) -> E
            ),
        ),
        (
            "AEGP_GetNewStreamRefByMatchname",
            slot!(
                by_match_name,
                unsafe extern "C" fn(P, S, *const c_char, *mut S) -> E
            ),
        ),
        (
            "AEGP_GetMatchName",
            slot!(match_name, unsafe extern "C" fn(S, *mut c_char) -> E),
        ),
        (
            "AEGP_GetNewParentStreamRef",
            slot!(parent, unsafe extern "C" fn(P, S, *mut S) -> E),
        ),
        (
            "AEGP_GetStreamIndexInParent",
            slot!(
                index_in_parent,
                unsafe extern "C" fn(S, *mut ae::A_long) -> E
            ),
        ),
        (
            "AEGP_GetStreamIsModified",
            slot!(
                is_modified,
                unsafe extern "C" fn(S, *mut ae::A_Boolean) -> E
            ),
        ),
        (
            "AEGP_CanAddStream",
            slot!(
                can_add,
                unsafe extern "C" fn(S, *const c_char, *mut ae::A_Boolean) -> E
            ),
        ),
        ("AEGP_SetDynamicStreamFlag", change),
        ("AEGP_DeleteStream", change),
        ("AEGP_ReorderStream", change),
        ("AEGP_DuplicateStream", change),
        ("AEGP_SetStreamName", change),
        ("AEGP_AddStream", change),
    ]
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version`: each slot by its function's name in that
/// version (from the SDK's struct; `None` for a version AE never had).
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    by_name(
        ae::kAEGPDynamicStreamSuite,
        version,
        &implemented(),
        &TABLES,
    )
}
