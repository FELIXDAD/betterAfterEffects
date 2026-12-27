//! The AEGP Collection suite (version 2): lists of things a plug-in
//! selects or hands over (the Comp suite's selections), owned by the plug-in
//! until it disposes of them.

use std::sync::Mutex;

use after_effects_sys as ae;

use super::{STUB_SLOTS, Stub, bad, by_name, fresh, ok};

/// A collection: its items as the plug-in reads and writes them.
struct Collection {
    items: Vec<ae::AEGP_CollectionItemV2>,
}

/// A new collection holding `items`, for the plug-in to dispose of.
pub(super) fn new_collection(items: Vec<ae::AEGP_CollectionItemV2>) -> ae::AEGP_Collection2H {
    Box::into_raw(Box::new(Collection { items })).cast()
}

/// A layer as a collection item.
pub(super) fn layer_item(layer: ae::AEGP_LayerH) -> ae::AEGP_CollectionItemV2 {
    ae::AEGP_CollectionItemV2 {
        type_: ae::AEGP_CollectionItemType_LAYER as ae::AEGP_CollectionItemType,
        u: ae::AEGP_CollectionItemV2__bindgen_ty_1 {
            layer: ae::AEGP_LayerCollectionItem { layerH: layer },
        },
        stream_refH: std::ptr::null_mut(),
    }
}

/// # Safety
/// `h` is null or a collection [`new_collection`] or AEGP_NewCollection
/// made, not disposed of.
unsafe fn collection<'a>(h: ae::AEGP_Collection2H) -> Option<&'a mut Collection> {
    // SAFETY: as the caller accepts.
    unsafe { h.cast::<Collection>().as_mut() }
}

/// The layers in collection `h`, in order (other items left out).
///
/// # Safety
/// As [`collection`].
pub(super) unsafe fn layers(h: ae::AEGP_Collection2H) -> Option<Vec<ae::AEGP_LayerH>> {
    // SAFETY: as the caller accepts.
    let c = unsafe { collection(h) }?;
    let layer = ae::AEGP_CollectionItemType_LAYER as ae::AEGP_CollectionItemType;
    // SAFETY: a layer item's union holds a layer.
    Some(
        c.items
            .iter()
            .filter(|i| i.type_ == layer)
            .map(|i| unsafe { i.u.layer.layerH })
            .collect(),
    )
}

/// AEGP_NewCollection.
unsafe extern "C" fn new(_: ae::AEGP_PluginID, out: *mut ae::AEGP_Collection2H) -> ae::A_Err {
    // SAFETY: the plug-in's out value.
    match unsafe { fresh(out) } {
        Some(out) => {
            *out = new_collection(Vec::new());
            ok()
        }
        None => bad(),
    }
}

/// AEGP_DisposeCollection.
unsafe extern "C" fn dispose(h: ae::AEGP_Collection2H) -> ae::A_Err {
    if h.is_null() {
        return bad();
    }
    // SAFETY: a collection made here, disposed of once.
    drop(unsafe { Box::from_raw(h.cast::<Collection>()) });
    ok()
}

/// AEGP_GetCollectionNumItems.
unsafe extern "C" fn count(h: ae::AEGP_Collection2H, n: *mut ae::A_u_long) -> ae::A_Err {
    // SAFETY: the plug-in's collection and out value.
    match unsafe { (collection(h), fresh(n)) } {
        (Some(c), Some(out)) => {
            *out = c.items.len() as ae::A_u_long;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetCollectionItemByIndex.
unsafe extern "C" fn item(
    h: ae::AEGP_Collection2H,
    index: ae::A_u_long,
    out: *mut ae::AEGP_CollectionItemV2,
) -> ae::A_Err {
    // SAFETY: the plug-in's collection and out value.
    match unsafe { (collection(h), fresh(out)) } {
        (Some(c), Some(out)) => match c.items.get(index as usize) {
            Some(i) => {
                *out = *i;
                ok()
            }
            None => bad(),
        },
        _ => bad(),
    }
}

/// AEGP_CollectionPushBack.
unsafe extern "C" fn push(
    h: ae::AEGP_Collection2H,
    item: *const ae::AEGP_CollectionItemV2,
) -> ae::A_Err {
    // SAFETY: the plug-in's collection and item.
    match unsafe { (collection(h), item.as_ref()) } {
        (Some(c), Some(i)) => {
            c.items.push(*i);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_CollectionErase: items `first` up to (not including) `last`.
unsafe extern "C" fn erase(
    h: ae::AEGP_Collection2H,
    first: ae::A_u_long,
    last: ae::A_u_long,
) -> ae::A_Err {
    // SAFETY: the plug-in's collection.
    match unsafe { collection(h) } {
        Some(c) if first <= last && last as usize <= c.items.len() => {
            c.items.drain(first as usize..last as usize);
            ok()
        }
        _ => bad(),
    }
}

fn implemented() -> Vec<(&'static str, Stub)> {
    type H = ae::AEGP_Collection2H;
    type E = ae::A_Err;
    vec![
        (
            "AEGP_NewCollection",
            slot!(new, unsafe extern "C" fn(ae::AEGP_PluginID, *mut H) -> E),
        ),
        (
            "AEGP_DisposeCollection",
            slot!(dispose, unsafe extern "C" fn(H) -> E),
        ),
        (
            "AEGP_GetCollectionNumItems",
            slot!(count, unsafe extern "C" fn(H, *mut ae::A_u_long) -> E),
        ),
        (
            "AEGP_GetCollectionItemByIndex",
            slot!(
                item,
                unsafe extern "C" fn(H, ae::A_u_long, *mut ae::AEGP_CollectionItemV2) -> E
            ),
        ),
        (
            "AEGP_CollectionPushBack",
            slot!(
                push,
                unsafe extern "C" fn(H, *const ae::AEGP_CollectionItemV2) -> E
            ),
        ),
        (
            "AEGP_CollectionErase",
            slot!(
                erase,
                unsafe extern "C" fn(H, ae::A_u_long, ae::A_u_long) -> E
            ),
        ),
    ]
}

static TABLES: Mutex<Vec<(i32, &'static [Stub; STUB_SLOTS])>> = Mutex::new(Vec::new());

/// The suite at `version` 2 (version 1's collections hold other items).
pub(super) fn suite(version: i32) -> Option<*const std::ffi::c_void> {
    if version != ae::kAEGPCollectionSuiteVersion2 as i32 {
        return None;
    }
    by_name(ae::kAEGPCollectionSuite, version, &implemented(), &TABLES)
}
