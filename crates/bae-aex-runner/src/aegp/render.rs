//! AEGP layer renders (Layer Render Options, Render and World suites): a
//! plug-in asks for a layer of its comp with its masks and first effects at
//! a comp time. A render BAE has not sent is noted and its receipt has no
//! world; BAE renders it and sends it with the frame, which is drawn again if
//! the plug-in asked while it drew it.

use std::hash::{DefaultHasher, Hasher as _};
use std::sync::atomic::{AtomicU64, Ordering};

use after_effects_sys as ae;
use bae_aex_host::ipc::{LayerRender, LayerTime};

use super::{STUB_SLOTS, Stub, bad, fresh, ok, stubs_of, table};
use crate::host::{
    ARGB32, ARGB64, ARGB128, OtherEffect, When, free_world, load_pixel, make_world, pixel_bytes,
    running, store_pixel, unsupported, world_format,
};

/// What a layer render options handle holds.
#[derive(Clone, Copy)]
struct Options {
    upstream: bool,
    layer: u32,
    effects: u32,
    time: ae::A_Time,
    step: ae::A_Time,
    world: ae::AEGP_WorldType,
    downsample: [ae::A_short; 2],
    matte: ae::AEGP_MatteMode,
}

/// A checked-out layer render: its world (none while only the bounds are
/// asked) and where it is in the layer's pixels.
struct Receipt {
    world: ae::AEGP_WorldH,
    region: ae::A_LRect,
}

fn world_type(format: u32) -> ae::AEGP_WorldType {
    (match format {
        ARGB128 => ae::AEGP_WorldType_32,
        ARGB64 => ae::AEGP_WorldType_16,
        _ => ae::AEGP_WorldType_8,
    }) as ae::AEGP_WorldType
}

fn format_of(ty: ae::AEGP_WorldType) -> Option<u32> {
    match ty as u32 {
        t if t == ae::AEGP_WorldType_8 as u32 => Some(ARGB32),
        t if t == ae::AEGP_WorldType_16 as u32 => Some(ARGB64),
        t if t == ae::AEGP_WorldType_32 as u32 => Some(ARGB128),
        _ => None,
    }
}

/// Options for `layer` with `effects` of its effects, at the frame's time,
/// depth and resolution, straight (AE's defaults but the resolution, which
/// is the frame's: BAE renders other layers at it).
fn options(when: &When, input: &ae::PF_EffectWorld, layer: u32, effects: u32) -> Options {
    let factor = (1.0 / when.scale).round() as ae::A_short;
    Options {
        upstream: false,
        layer,
        effects,
        time: when.time(when.comp_seconds()),
        step: ae::A_Time {
            value: when.comp_step(),
            scale: when.at.scale,
        },
        world: world_type(world_format(input)),
        downsample: [factor, factor],
        matte: ae::AEGP_MatteMode_STRAIGHT as ae::AEGP_MatteMode,
    }
}

fn new_options(o: Options, out: &mut ae::AEGP_LayerRenderOptionsH) {
    *out = Box::into_raw(Box::new(o)).cast();
}

/// # Safety
/// `handle` is from `new_options` and not disposed.
unsafe fn options_mut<'a>(handle: ae::AEGP_LayerRenderOptionsH) -> Option<&'a mut Options> {
    // SAFETY: as the caller accepts.
    unsafe { handle.cast::<Options>().as_mut() }
}

/// AEGP_NewFromLayer: the layer with its masks and effects.
unsafe extern "C" fn new_from_layer(
    _: ae::AEGP_PluginID,
    layer: ae::AEGP_LayerH,
    out: *mut ae::AEGP_LayerRenderOptionsH,
) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command; layer handles are
    // `When`s; `out` is the plug-in's out value.
    let (Some(call), Some(when), Some(out)) = (
        unsafe { running() },
        unsafe { layer.cast::<When>().as_ref() },
        unsafe { fresh(out) },
    ) else {
        return bad();
    };
    let id = when.layer.id;
    let made = call.frame.as_ref().map(|f| {
        f.layer_effects(id)
            .map(|e| options(&f.when, &f.input, id, e.len() as u32))
    });
    match made {
        Some(Some(o)) => {
            new_options(o, out);
            ok()
        }
        Some(None) => unsupported(call, "rendering a layer of a comp BAE did not send"),
        None => bad(),
    }
}

/// AEGP_NewFromUpstreamOfEffect / NewFromDownstreamOfEffect: the layer of
/// another layer's effect, its effects before it (and it, `DOWN`).
unsafe extern "C" fn new_from_effect<const DOWN: bool>(
    _: ae::AEGP_PluginID,
    effect: ae::AEGP_EffectRefH,
    out: *mut ae::AEGP_LayerRenderOptionsH,
) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command; `out` is the
    // plug-in's out value.
    let (Some(call), Some(out)) = (unsafe { running() }, unsafe { fresh(out) }) else {
        return bad();
    };
    if !DOWN
        && call.dialog.is_some()
        && std::ptr::eq(call, crate::host::resolve(effect.cast()))
        && let Some(f) = call.frame.as_ref()
    {
        let mut upstream = options(&f.when, &f.input, f.when.layer.id, 0);
        upstream.upstream = true;
        new_options(upstream, out);
        return ok();
    }
    let made = call.frame.as_ref().map(|f| {
        call.other_effects
            .iter()
            .find(|e| std::ptr::eq(&***e, effect.cast::<OtherEffect>()))
            .map(|e| options(&f.when, &f.input, e.layer, e.index + u32::from(DOWN)))
    });
    match made {
        Some(Some(o)) => {
            new_options(o, out);
            ok()
        }
        Some(None) => unsupported(call, "rendering the effect's own layer around it"),
        None => bad(),
    }
}

/// AEGP_Duplicate.
unsafe extern "C" fn duplicate(
    _: ae::AEGP_PluginID,
    options: ae::AEGP_LayerRenderOptionsH,
    copy: *mut ae::AEGP_LayerRenderOptionsH,
) -> ae::A_Err {
    // SAFETY: an options handle; `copy` is the plug-in's out value.
    match unsafe { (options_mut(options), fresh(copy)) } {
        (Some(o), Some(out)) => {
            new_options(*o, out);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_Dispose (options).
unsafe extern "C" fn dispose(options: ae::AEGP_LayerRenderOptionsH) -> ae::A_Err {
    if options.is_null() {
        return bad();
    }
    // SAFETY: a box `new_options` made, disposed once.
    drop(unsafe { Box::from_raw(options.cast::<Options>()) });
    ok()
}

/// A setter and getter of one field of the options.
macro_rules! field {
    ($set:ident, $get:ident, $ty:ty, $field:ident) => {
        unsafe extern "C" fn $set(options: ae::AEGP_LayerRenderOptionsH, v: $ty) -> ae::A_Err {
            // SAFETY: an options handle.
            match unsafe { options_mut(options) } {
                Some(o) => {
                    o.$field = v;
                    ok()
                }
                None => bad(),
            }
        }

        unsafe extern "C" fn $get(options: ae::AEGP_LayerRenderOptionsH, v: *mut $ty) -> ae::A_Err {
            // SAFETY: an options handle; `v` is the plug-in's out value.
            match unsafe { (options_mut(options), v.as_mut()) } {
                (Some(o), Some(out)) => {
                    *out = o.$field;
                    ok()
                }
                _ => bad(),
            }
        }
    };
}

field!(set_time, get_time, ae::A_Time, time);
field!(set_step, get_step, ae::A_Time, step);
field!(set_world, get_world, ae::AEGP_WorldType, world);
field!(set_matte, get_matte, ae::AEGP_MatteMode, matte);

/// AEGP_SetDownsampleFactor.
unsafe extern "C" fn set_downsample(
    options: ae::AEGP_LayerRenderOptionsH,
    x: ae::A_short,
    y: ae::A_short,
) -> ae::A_Err {
    // SAFETY: an options handle.
    match unsafe { options_mut(options) } {
        Some(o) => {
            o.downsample = [x, y];
            ok()
        }
        None => bad(),
    }
}

/// AEGP_GetDownsampleFactor.
unsafe extern "C" fn get_downsample(
    options: ae::AEGP_LayerRenderOptionsH,
    x: *mut ae::A_short,
    y: *mut ae::A_short,
) -> ae::A_Err {
    // SAFETY: an options handle; `x` and `y` are the plug-in's out values.
    match unsafe { (options_mut(options), fresh(x), fresh(y)) } {
        (Some(o), Some(x), Some(y)) => {
            [*x, *y] = o.downsample;
            ok()
        }
        _ => bad(),
    }
}

/// `pixels` (BAE sent them `premultiplied`, or straight as a frame's are) as a
/// new AEGP world of `format`, straight when `straight`.
fn world_from(
    pixels: &ae::PF_EffectWorld,
    premultiplied: bool,
    format: u32,
    straight: bool,
) -> ae::AEGP_WorldH {
    let mut world = Box::new(
        // SAFETY: all-zero is a valid PF_EffectWorld.
        unsafe { std::mem::zeroed::<ae::PF_EffectWorld>() },
    );
    make_world(pixels.width, pixels.height, format, &mut world);
    for y in 0..pixels.height {
        for x in 0..pixels.width {
            // SAFETY: (x, y) is inside both worlds, which are the same size.
            unsafe {
                let [a, r, g, b] = load_pixel(pixels, x, y);
                let by = match (premultiplied, straight) {
                    (true, true) if a > 0.0 => 1.0 / a,
                    (false, false) => a,
                    _ => 1.0,
                };
                let v = [a, r * by, g * by, b * by];
                store_pixel(&world, x, y, v);
            }
        }
    }
    Box::into_raw(world).cast()
}

/// Suite 4 has one more argument before the cancellation callback. Reading
/// its receipt from the v5 slot would dereference the cancel refcon.
unsafe extern "C" fn render_layer_v4(
    options: ae::AEGP_LayerRenderOptionsH,
    _plain: ae::A_Boolean,
    cancel: ae::AEGP_RenderSuiteCheckForCancel,
    context: ae::AEGP_CancelRefcon,
    receipt: *mut ae::AEGP_FrameReceiptH,
) -> ae::A_Err {
    // SAFETY: same handles and output contract as v5.
    unsafe { render_layer(options, cancel, context, receipt) }
}

/// AEGP_RenderAndCheckoutLayerFrame: the render BAE sent, else a receipt
/// without a world (the render is noted).
unsafe extern "C" fn render_layer(
    options: ae::AEGP_LayerRenderOptionsH,
    _: ae::AEGP_RenderSuiteCheckForCancel,
    _: ae::AEGP_CancelRefcon,
    receipt: *mut ae::AEGP_FrameReceiptH,
) -> ae::A_Err {
    // SAFETY: called while the plug-in runs a command; an options handle;
    // `receipt` is the plug-in's out value.
    let (Some(call), Some(o), Some(out)) = (
        unsafe { running() },
        unsafe { options_mut(options) },
        unsafe { fresh(receipt) },
    ) else {
        return bad();
    };
    let Some(format) = format_of(o.world) else {
        return bad();
    };
    if o.upstream {
        let Some(frames) = &call.dialog else {
            return bad();
        };
        let time = LayerTime {
            time: o.time.value,
            scale: o.time.scale,
        };
        let scale = o.downsample[0].max(1) as u32;
        let Some(([width, height], mut pixels)) = frames.pixels(time, scale) else {
            return bad();
        };
        let mut world = crate::host::World {
            width,
            height,
            depth: bae_aex_host::ipc::Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels,
        };
        let straight = o.matte == ae::AEGP_MatteMode_STRAIGHT as ae::AEGP_MatteMode;
        *out = Box::into_raw(Box::new(Receipt {
            world: world_from(&world.layer(), true, format, straight),
            region: ae::A_LRect {
                left: 0,
                top: 0,
                right: width as _,
                bottom: height as _,
            },
        }))
        .cast();
        return ok();
    }
    let Some(frame) = call.frame.as_mut() else {
        return bad();
    };
    let factor = (1.0 / frame.when.scale).round() as ae::A_short;
    if o.downsample != [factor, factor] {
        return unsupported(
            call,
            "a layer rendered at another resolution than the frame",
        );
    }
    let r = LayerRender {
        layer: o.layer,
        effects: o.effects,
        time: LayerTime {
            time: o.time.value,
            scale: o.time.scale,
        },
    };
    let straight = o.matte == ae::AEGP_MatteMode_STRAIGHT as ae::AEGP_MatteMode;
    if frame.rendering && !frame.renders_read.contains(&r) {
        frame.renders_read.push(r);
    }
    let made = match frame.rendered(&r) {
        Some(pixels) => Receipt {
            world: world_from(pixels, false, format, straight),
            region: ae::A_LRect {
                left: pixels.origin_x,
                top: pixels.origin_y,
                right: pixels.origin_x + pixels.width,
                bottom: pixels.origin_y + pixels.height,
            },
        },
        None => {
            if !frame.renders_wanted.contains(&r) {
                frame.renders_wanted.push(r);
            }
            Receipt {
                world: std::ptr::null_mut(),
                region: ae::A_LRect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
            }
        }
    };
    *out = Box::into_raw(Box::new(made)).cast();
    ok()
}

/// AEGP_CheckinFrame.
unsafe extern "C" fn checkin(receipt: ae::AEGP_FrameReceiptH) -> ae::A_Err {
    if receipt.is_null() {
        return bad();
    }
    // SAFETY: a box `render_layer` made, checked in once.
    let r = unsafe { Box::from_raw(receipt.cast::<Receipt>()) };
    if !r.world.is_null() {
        // SAFETY: the receipt's own world.
        unsafe { dispose_world(r.world) };
    }
    ok()
}

/// AEGP_GetReceiptWorld: none while only the bounds are asked.
unsafe extern "C" fn receipt_world(
    receipt: ae::AEGP_FrameReceiptH,
    world: *mut ae::AEGP_WorldH,
) -> ae::A_Err {
    // SAFETY: a receipt; `world` is the plug-in's out value.
    match unsafe { (receipt.cast::<Receipt>().as_ref(), fresh(world)) } {
        (Some(r), Some(out)) => {
            *out = r.world;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetReceiptGuid: the same for the same pixels at the same place. Two
/// frames there are no pixels of yet are never the same.
unsafe extern "C" fn receipt_guid(
    receipt: ae::AEGP_FrameReceiptH,
    guid: *mut ae::AEGP_MemHandle,
) -> ae::A_Err {
    // SAFETY: a receipt; `guid` is the plug-in's out value.
    let (Some(r), Some(out)) = (unsafe { (receipt.cast::<Receipt>().as_ref(), fresh(guid)) })
    else {
        return bad();
    };
    // SAFETY: the receipt's own world.
    let of = match unsafe { world_ref(r.world) } {
        None => {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            [NEXT.fetch_add(1, Ordering::Relaxed), 0]
        }
        Some(w) => {
            // Every other row in each half.
            let mut halves = [DefaultHasher::new(), DefaultHasher::new()];
            let row = w.width.max(0) as usize * pixel_bytes(world_format(w));
            for y in 0..w.height.max(0) as usize {
                // SAFETY: row `y` of the world.
                halves[y & 1].write(unsafe {
                    std::slice::from_raw_parts(
                        w.data.cast::<u8>().add(y * w.rowbytes as usize),
                        row,
                    )
                });
            }
            halves.map(|h| h.finish())
        }
    };
    let at = &r.region;
    let facts = [at.left, at.top, at.right, at.bottom];
    let facts = [
        facts.map(i64::from),
        [of[0] as i64, of[1] as i64, i64::from(r.world.is_null()), 0],
    ];
    let bytes: Vec<u8> = facts
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    let id = super::hash::mix([0; 4], &bytes);
    *out = super::script::new_block(id.iter().flat_map(|v| v.to_ne_bytes()).collect());
    ok()
}

/// AEGP_GetRenderedRegion: where the world is in the layer's pixels.
unsafe extern "C" fn rendered_region(
    receipt: ae::AEGP_FrameReceiptH,
    region: *mut ae::A_LRect,
) -> ae::A_Err {
    // SAFETY: a receipt; `region` is the plug-in's out value.
    match unsafe { (receipt.cast::<Receipt>().as_ref(), fresh(region)) } {
        (Some(r), Some(out)) => {
            *out = r.region;
            ok()
        }
        _ => bad(),
    }
}

// ---------------------------------------------------------------- worlds

/// # Safety
/// `world` is an AEGP world (`AEGP_New`, a receipt's) not disposed.
unsafe fn world_ref<'a>(world: ae::AEGP_WorldH) -> Option<&'a ae::PF_EffectWorld> {
    // SAFETY: as the caller accepts.
    unsafe { world.cast::<ae::PF_EffectWorld>().as_ref() }
}

/// AEGP_New (worlds).
unsafe extern "C" fn new_world(
    _: ae::AEGP_PluginID,
    ty: ae::AEGP_WorldType,
    width: ae::A_long,
    height: ae::A_long,
    world: *mut ae::AEGP_WorldH,
) -> ae::A_Err {
    // SAFETY: `world` is the plug-in's out value.
    let (Some(format), Some(out)) = (format_of(ty), unsafe { fresh(world) }) else {
        return bad();
    };
    let mut w = Box::new(
        // SAFETY: all-zero is a valid PF_EffectWorld.
        unsafe { std::mem::zeroed::<ae::PF_EffectWorld>() },
    );
    make_world(width, height, format, &mut w);
    *out = Box::into_raw(w).cast();
    ok()
}

/// AEGP_Dispose (worlds).
unsafe extern "C" fn dispose_world(world: ae::AEGP_WorldH) -> ae::A_Err {
    if world.is_null() {
        return bad();
    }
    let world = world.cast::<ae::PF_EffectWorld>();
    // SAFETY: a boxed world made here, disposed once.
    unsafe {
        free_world(world);
        drop(Box::from_raw(world));
    }
    ok()
}

/// AEGP_GetType.
unsafe extern "C" fn get_type(world: ae::AEGP_WorldH, ty: *mut ae::AEGP_WorldType) -> ae::A_Err {
    // SAFETY: a world; `ty` is the plug-in's out value.
    match unsafe { (world_ref(world), fresh(ty)) } {
        (Some(w), Some(out)) => {
            *out = world_type(world_format(w));
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetSize.
unsafe extern "C" fn get_size(
    world: ae::AEGP_WorldH,
    width: *mut ae::A_long,
    height: *mut ae::A_long,
) -> ae::A_Err {
    // SAFETY: a world; the sizes are the plug-in's out values.
    match unsafe { (world_ref(world), fresh(width), fresh(height)) } {
        (Some(w), Some(x), Some(y)) => {
            (*x, *y) = (w.width, w.height);
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetRowBytes.
unsafe extern "C" fn get_row_bytes(
    world: ae::AEGP_WorldH,
    row_bytes: *mut ae::A_u_long,
) -> ae::A_Err {
    // SAFETY: a world; `row_bytes` is the plug-in's out value.
    match unsafe { (world_ref(world), fresh(row_bytes)) } {
        (Some(w), Some(out)) => {
            *out = w.rowbytes as ae::A_u_long;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_GetBaseAddr8 / 16 / 32: the pixels, for a world of that depth.
unsafe extern "C" fn base_addr<const FORMAT: u32>(
    world: ae::AEGP_WorldH,
    base: *mut *mut std::ffi::c_void,
) -> ae::A_Err {
    // SAFETY: a world; `base` is the plug-in's out value.
    match unsafe { (world_ref(world), fresh(base)) } {
        (Some(w), Some(out)) if world_format(w) == FORMAT => {
            *out = w.data.cast();
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_FillOutPFEffectWorld.
unsafe extern "C" fn fill_out(world: ae::AEGP_WorldH, pf: *mut ae::PF_EffectWorld) -> ae::A_Err {
    // SAFETY: a world; `pf` is the plug-in's out value.
    match unsafe { (world_ref(world), fresh(pf)) } {
        (Some(w), Some(out)) => {
            *out = *w;
            ok()
        }
        _ => bad(),
    }
}

/// AEGP_FastBlur: AE's own blur, all of the picture and what is around it, nothing.
unsafe extern "C" fn fast_blur(
    radius: ae::A_FpLong,
    mode: ae::PF_ModeFlags,
    quality: ae::PF_Quality,
    world: ae::AEGP_WorldH,
) -> ae::A_Err {
    let straight = mode as i32 & ae::PF_MF_Alpha_STRAIGHT as i32 != 0;
    let draft = quality as i32 == ae::PF_Quality_LO as i32;
    // SAFETY: a world.
    unsafe { crate::host::blur_all(radius, straight, draft, world.cast()) }
}

/// AEGP_NewPlatformWorld: a world as those of AEGP_New, but known by another handle: the
/// address of its pointer.
unsafe extern "C" fn new_platform_world(
    id: ae::AEGP_PluginID,
    ty: ae::AEGP_WorldType,
    width: ae::A_long,
    height: ae::A_long,
    out: *mut ae::AEGP_PlatformWorldH,
) -> ae::A_Err {
    let mut world = std::ptr::null_mut();
    // SAFETY: the plug-in's out value; `world` is a local.
    unsafe {
        let Some(out) = fresh(out) else {
            return bad();
        };
        let err = new_world(id, ty, width, height, &mut world);
        if err == ok() {
            *out = Box::into_raw(Box::new(world)).cast();
        }
        err
    }
}

/// AEGP_DisposePlatformWorld: its pixels stay while a reference has them.
unsafe extern "C" fn dispose_platform_world(platform: ae::AEGP_PlatformWorldH) -> ae::A_Err {
    if platform.is_null() {
        return bad();
    }
    // SAFETY: a box from `new_platform_world`, disposed of once.
    unsafe { dispose_world(*Box::from_raw(platform.cast::<ae::AEGP_WorldH>())) }
}

/// AEGP_NewReferenceFromPlatformWorld: a world of the same pixels.
unsafe extern "C" fn reference(
    _: ae::AEGP_PluginID,
    platform: ae::AEGP_PlatformWorldH,
    out: *mut ae::AEGP_WorldH,
) -> ae::A_Err {
    // SAFETY: a box from `new_platform_world`; the plug-in's out value.
    unsafe {
        let world = platform.cast::<ae::AEGP_WorldH>().as_ref();
        let (Some(world), Some(out)) = (world.and_then(|w| world_ref(*w)), fresh(out)) else {
            return bad();
        };
        *out = Box::into_raw(Box::new(crate::host::share_world(world))).cast();
    }
    ok()
}

// ---------------------------------------------------------------- tables

type NewFromLayer = unsafe extern "C" fn(
    ae::AEGP_PluginID,
    ae::AEGP_LayerH,
    *mut ae::AEGP_LayerRenderOptionsH,
) -> ae::A_Err;
type NewFromEffect = unsafe extern "C" fn(
    ae::AEGP_PluginID,
    ae::AEGP_EffectRefH,
    *mut ae::AEGP_LayerRenderOptionsH,
) -> ae::A_Err;
type Duplicate = unsafe extern "C" fn(
    ae::AEGP_PluginID,
    ae::AEGP_LayerRenderOptionsH,
    *mut ae::AEGP_LayerRenderOptionsH,
) -> ae::A_Err;
type Dispose = unsafe extern "C" fn(ae::AEGP_LayerRenderOptionsH) -> ae::A_Err;
type SetTime = unsafe extern "C" fn(ae::AEGP_LayerRenderOptionsH, ae::A_Time) -> ae::A_Err;
type GetTime = unsafe extern "C" fn(ae::AEGP_LayerRenderOptionsH, *mut ae::A_Time) -> ae::A_Err;
type SetWorld = unsafe extern "C" fn(ae::AEGP_LayerRenderOptionsH, ae::AEGP_WorldType) -> ae::A_Err;
type GetWorld =
    unsafe extern "C" fn(ae::AEGP_LayerRenderOptionsH, *mut ae::AEGP_WorldType) -> ae::A_Err;
type SetDown =
    unsafe extern "C" fn(ae::AEGP_LayerRenderOptionsH, ae::A_short, ae::A_short) -> ae::A_Err;
type GetDown = unsafe extern "C" fn(
    ae::AEGP_LayerRenderOptionsH,
    *mut ae::A_short,
    *mut ae::A_short,
) -> ae::A_Err;
type SetMatte = unsafe extern "C" fn(ae::AEGP_LayerRenderOptionsH, ae::AEGP_MatteMode) -> ae::A_Err;
type GetMatte =
    unsafe extern "C" fn(ae::AEGP_LayerRenderOptionsH, *mut ae::AEGP_MatteMode) -> ae::A_Err;

/// AEGP_LayerRenderOptionsSuite1 has no NewFromDownstreamOfEffect: its
/// slots after NewFromUpstreamOfEffect are one lower than version 2's.
fn options_table(version: u32) -> [Stub; STUB_SLOTS] {
    let down = usize::from(version >= 2);
    let mut slots = vec![
        (0, slot!(new_from_layer, NewFromLayer)),
        (1, slot!(new_from_effect::<false>, NewFromEffect)),
        (2 + down, slot!(duplicate, Duplicate)),
        (3 + down, slot!(dispose, Dispose)),
        (4 + down, slot!(set_time, SetTime)),
        (5 + down, slot!(get_time, GetTime)),
        (6 + down, slot!(set_step, SetTime)),
        (7 + down, slot!(get_step, GetTime)),
        (8 + down, slot!(set_world, SetWorld)),
        (9 + down, slot!(get_world, GetWorld)),
        (10 + down, slot!(set_downsample, SetDown)),
        (11 + down, slot!(get_downsample, GetDown)),
        (12 + down, slot!(set_matte, SetMatte)),
        (13 + down, slot!(get_matte, GetMatte)),
    ];
    if down == 1 {
        slots.push((2, slot!(new_from_effect::<true>, NewFromEffect)));
    }
    table(stubs_of(ae::kAEGPLayerRenderOptionsSuite), &slots)
}

pub(super) static OPTIONS_SUITE1: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| options_table(1));
pub(super) static OPTIONS_SUITE2: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| options_table(2));

type RenderLayer = unsafe extern "C" fn(
    ae::AEGP_LayerRenderOptionsH,
    ae::AEGP_RenderSuiteCheckForCancel,
    ae::AEGP_CancelRefcon,
    *mut ae::AEGP_FrameReceiptH,
) -> ae::A_Err;
type Checkin = unsafe extern "C" fn(ae::AEGP_FrameReceiptH) -> ae::A_Err;
type ReceiptWorld = unsafe extern "C" fn(ae::AEGP_FrameReceiptH, *mut ae::AEGP_WorldH) -> ae::A_Err;
type Region = unsafe extern "C" fn(ae::AEGP_FrameReceiptH, *mut ae::A_LRect) -> ae::A_Err;

/// The Render suite from version 4 (AEGP_RenderSuite4) on: version 5 put
/// the asynchronous render and its cancel after RenderAndCheckoutLayerFrame.
fn render_table(async_slots: usize) -> [Stub; STUB_SLOTS] {
    type Stamp = unsafe extern "C" fn(*mut ae::AEGP_TimeStamp) -> ae::A_Err;
    type Guid = unsafe extern "C" fn(ae::AEGP_FrameReceiptH, *mut ae::AEGP_MemHandle) -> ae::A_Err;
    table(
        stubs_of(ae::kAEGPRenderSuite),
        &[
            (
                1,
                if async_slots == 0 {
                    slot!(
                        render_layer_v4,
                        unsafe extern "C" fn(
                            ae::AEGP_LayerRenderOptionsH,
                            ae::A_Boolean,
                            ae::AEGP_RenderSuiteCheckForCancel,
                            ae::AEGP_CancelRefcon,
                            *mut ae::AEGP_FrameReceiptH,
                        ) -> ae::A_Err
                    )
                } else {
                    slot!(render_layer, RenderLayer)
                },
            ),
            (2 + async_slots, slot!(checkin, Checkin)),
            (3 + async_slots, slot!(receipt_world, ReceiptWorld)),
            (4 + async_slots, slot!(rendered_region, Region)),
            (
                7 + async_slots,
                slot!(super::script::current_timestamp, Stamp),
            ),
            (11 + async_slots, slot!(receipt_guid, Guid)),
        ],
    )
}

pub(super) static RENDER_SUITE4: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| render_table(0));
pub(super) static RENDER_SUITE5: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| render_table(2));

type NewWorld = unsafe extern "C" fn(
    ae::AEGP_PluginID,
    ae::AEGP_WorldType,
    ae::A_long,
    ae::A_long,
    *mut ae::AEGP_WorldH,
) -> ae::A_Err;
type DisposeWorld = unsafe extern "C" fn(ae::AEGP_WorldH) -> ae::A_Err;
type GetType = unsafe extern "C" fn(ae::AEGP_WorldH, *mut ae::AEGP_WorldType) -> ae::A_Err;
type GetSize = unsafe extern "C" fn(ae::AEGP_WorldH, *mut ae::A_long, *mut ae::A_long) -> ae::A_Err;
type GetRowBytes = unsafe extern "C" fn(ae::AEGP_WorldH, *mut ae::A_u_long) -> ae::A_Err;
type BaseAddr = unsafe extern "C" fn(ae::AEGP_WorldH, *mut *mut std::ffi::c_void) -> ae::A_Err;
type NewPlatformWorld = unsafe extern "C" fn(
    ae::AEGP_PluginID,
    ae::AEGP_WorldType,
    ae::A_long,
    ae::A_long,
    *mut ae::AEGP_PlatformWorldH,
) -> ae::A_Err;
type DisposePlatformWorld = unsafe extern "C" fn(ae::AEGP_PlatformWorldH) -> ae::A_Err;
type Reference = unsafe extern "C" fn(
    ae::AEGP_PluginID,
    ae::AEGP_PlatformWorldH,
    *mut ae::AEGP_WorldH,
) -> ae::A_Err;
type FastBlur = unsafe extern "C" fn(
    ae::A_FpLong,
    ae::PF_ModeFlags,
    ae::PF_Quality,
    ae::AEGP_WorldH,
) -> ae::A_Err;
type FillOut = unsafe extern "C" fn(ae::AEGP_WorldH, *mut ae::PF_EffectWorld) -> ae::A_Err;

/// The World suite: version 3 added GetBaseAddr32 after GetBaseAddr16.
fn world_table(version: u32) -> [Stub; STUB_SLOTS] {
    let float = usize::from(version >= 3);
    let mut slots = vec![
        (0, slot!(new_world, NewWorld)),
        (1, slot!(dispose_world, DisposeWorld)),
        (2, slot!(get_type, GetType)),
        (3, slot!(get_size, GetSize)),
        (4, slot!(get_row_bytes, GetRowBytes)),
        (5, slot!(base_addr::<ARGB32>, BaseAddr)),
        (6, slot!(base_addr::<ARGB64>, BaseAddr)),
        (7 + float, slot!(fill_out, FillOut)),
        (8 + float, slot!(fast_blur, FastBlur)),
    ];
    if float == 1 {
        slots.push((7, slot!(base_addr::<ARGB128>, BaseAddr)));
    }
    slots.extend([
        (9 + float, slot!(new_platform_world, NewPlatformWorld)),
        (
            10 + float,
            slot!(dispose_platform_world, DisposePlatformWorld),
        ),
        (11 + float, slot!(reference, Reference)),
    ]);
    table(stubs_of(ae::kAEGPWorldSuite), &slots)
}

pub(super) static WORLD_SUITE2: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| world_table(2));
pub(super) static WORLD_SUITE3: std::sync::LazyLock<[Stub; STUB_SLOTS]> =
    std::sync::LazyLock::new(|| world_table(3));

#[cfg(test)]
mod tests {
    use super::super::{
        effect_layer, layer_effect_by_index, layer_from_id, layer_index, layer_parent_comp,
    };
    use super::*;
    use crate::host::{Call, World};
    use bae_aex_host::ipc::{CompLayer, Depth, FrameTime, IDENTITY, LayerInfo, LayerKind};

    const WHEN: When = When {
        at: FrameTime {
            time: 0,
            step: 1,
            scale: 30,
        },
        scale: 1.0,
        layer: LayerInfo {
            start: 0.0,
            in_point: 0.0,
            out_point: 5.0,
            stretch: 1.0,
            draft: false,
            pixel_aspect: 1.0,
            duration: 5.0,
            adjustment: false,
            three_d: false,
            solid: false,
            bounds: [0.0, 0.0, 2.0, 1.0],
            comp_background: [0.0; 3],
            to_world: Some(IDENTITY),
            kind: LayerKind::Av,
            id: 7,
        },
        linear: false,
        asked: None,
    };

    fn layer(id: u32, effects: &[&str]) -> CompLayer {
        CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 5.0,
            stretch: 1.0,
            adjustment: id == 9,
            three_d: false,
            kind: LayerKind::Av,
            to_world: Some(IDENTITY),
            effects: effects.iter().map(|e| e.to_string()).collect(),
            streams: Vec::new(),
            facts: None,
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
            definitions: Vec::new(),
            keys: None,
        }
    }

    /// FMT Liquid Glass's capture in a running frame: the layer below
    /// looked up by id, the layer rendered upstream of its first effect, 32
    /// bpc, straight. The first element is the receipt's first pixel (ARGB).
    fn capture(call: &mut Call) -> (Option<[f32; 4]>, ae::A_LRect) {
        let (mut own, mut comp, mut tap_layer) = (
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let (mut own_index, mut tap_index) = (-1, -1);
        let (mut tap, mut options, mut receipt) = (
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let (mut world, mut region) = (
            std::ptr::null_mut(),
            ae::A_LRect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
        );
        // SAFETY: the calls a plug-in makes in a command, `call` running;
        // every out value is a local.
        unsafe {
            assert_eq!(effect_layer((&raw mut *call).cast(), &mut own), ok());
            assert_eq!(layer_parent_comp(own, &mut comp), ok());
            assert_eq!(layer_from_id(comp, 9, &mut tap_layer), ok());
            assert_eq!(layer_index(own, &mut own_index), ok());
            assert_eq!(layer_index(tap_layer, &mut tap_index), ok());
            assert_eq!((own_index, tap_index), (0, 1));
            assert_eq!(layer_effect_by_index(0, tap_layer, 0, &mut tap), ok());
            assert_eq!(new_from_effect::<false>(0, tap, &mut options), ok());
            set_world(options, ae::AEGP_WorldType_32 as ae::AEGP_WorldType);
            let rendered = render_layer(options, None, std::ptr::null_mut(), &mut receipt);
            dispose(options);
            if rendered != ok() {
                return (None, region);
            }
            receipt_world(receipt, &mut world);
            rendered_region(receipt, &mut region);
            let pixel = world_ref(world).map(|w| load_pixel(w, 0, 0));
            checkin(receipt);
            (pixel, region)
        }
    }

    #[test]
    fn dialog_stream_edits_are_limited_to_interactions_and_mark_changes() {
        let mut input = World {
            width: 2,
            height: 1,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut [],
        };
        Call::running_frame(WHEN, &mut input, &mut [], &[], false, |call| {
            use crate::host::dialog::{Session, set_stream};
            // SAFETY: zeroed definition, initialized as a color below.
            let mut color: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
            color.param_type = ae::PF_Param_COLOR;
            call.frame.as_mut().unwrap().defs.push(color);
            let v = ae::AEGP_StreamVal2 {
                color: ae::AEGP_ColorVal {
                    alphaF: 1.,
                    redF: 0.25,
                    greenF: 0.5,
                    blueF: 0.75,
                },
            };
            assert!(set_stream(call, 0, &v).is_none());
            call.dialog = Some(Box::new(Session::new(crate::host::Asks::none())));
            assert!(set_stream(call, 0, &v).is_some());
            let def = &call.frame.as_ref().unwrap().defs[0];
            // SAFETY: interactive definitions store change flags.
            let change_flags = unsafe { def.uu.change_flags };
            assert_eq!(change_flags, ae::PF_ChangeFlag_CHANGED_VALUE as i32);
            assert_eq!(crate::host::float_color(def).blue, 0.75);
        });
    }

    #[test]
    fn dialog_checks_out_upstream_pixels_by_comp_time_in_both_suites() {
        let mut when = WHEN;
        when.layer.start = 1.0;
        when.layer.stretch = 2.0;
        let mut input = World {
            width: 2,
            height: 1,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut [],
        };
        Call::running_frame(when, &mut input, &mut [], &[], false, |call| {
            let frame = call.frame.as_mut().unwrap();
            // SAFETY: a zeroed definition is the input layer.
            frame.defs.push(unsafe { std::mem::zeroed() });
            let asks = crate::host::dialog::Asks {
                frames: Box::new(|at, scale| {
                    assert_eq!(scale, 1);
                    Some(([2, 1], vec![255, at.time as u8, 10, 20, 255, 0, 0, 0]))
                }),
                ..crate::host::dialog::Asks::none()
            };
            call.dialog = Some(Box::new(crate::host::dialog::Session::new(asks)));
            let mut options = std::ptr::null_mut();
            let mut receipt = std::ptr::null_mut();
            let mut world = std::ptr::null_mut();
            // SAFETY: the call is current throughout. The v4 plain-layer
            // argument precedes the cancellation callback.
            unsafe {
                let effect = &raw mut *call;
                assert_eq!(
                    new_from_effect::<false>(0, effect.cast(), &mut options),
                    ok()
                );
                assert_eq!(
                    render_layer_v4(options, 0, None, std::ptr::null_mut(), &mut receipt),
                    ok()
                );
                assert_eq!(receipt_world(receipt, &mut world), ok());
                let rgba = load_pixel(world_ref(world).unwrap(), 0, 0);
                assert!((rgba[1] - 30.0 / 255.0).abs() < 1e-5);
                assert_eq!(checkin(receipt), ok());
                dispose(options);
                let mut layer = std::mem::zeroed();
                assert_eq!(
                    crate::host::checkout_param(effect.cast(), 0, 15, 1, 30, &mut layer),
                    0
                );
                assert_eq!(*layer.u.ld.data.cast::<u8>().add(1), 60);
                assert_eq!(crate::host::checkin_param(effect.cast(), &mut layer), 0);
                // The effect as the plug-in knows it: by what it was handed.
                let handed = crate::host::handed_for(effect);
                let mine: ae::AEGP_EffectRefH = (&raw const *handed).cast_mut().cast();
                let mut upstream = std::ptr::null_mut();
                assert_eq!(new_from_effect::<false>(0, mine, &mut upstream), ok());
                assert_eq!(
                    render_layer_v4(upstream, 0, None, std::ptr::null_mut(), &mut receipt),
                    ok()
                );
                assert_eq!(checkin(receipt), ok());
                dispose(upstream);
            }
        });
    }

    /// Asked for its bounds, the render is noted and has no world; rendered,
    /// it is BAE's frame where BAE put it, as straight float; a render BAE
    /// did not send fails the frame.
    #[test]
    fn layer_renders_are_noted_then_given() {
        let comp = [
            layer(7, &["BAE Layer Tap"]),
            layer(9, &["FMT Tap", "ADBE Invert"]),
        ];
        let mut input = [0u8; 8];
        fn world(pixels: &mut [u8]) -> World<'_> {
            World {
                width: 2,
                height: 1,
                depth: Depth::Eight,
                origin: [0, 0],
                pixels,
            }
        }
        let asked = LayerRender {
            layer: 9,
            effects: 0,
            time: LayerTime { time: 0, scale: 30 },
        };
        let (pixel, wanted) = Call::running_frame(
            WHEN,
            &mut world(&mut input),
            &mut [],
            &comp,
            false,
            |call| {
                let (pixel, _) = capture(call);
                (pixel, call.frame.as_ref().unwrap().renders_wanted.clone())
            },
        );
        assert_eq!((pixel, wanted), (None, vec![asked]));

        // Straight, as all a frame's pixels are.
        let mut below = [51u8, 204, 0, 0];
        let mut sent = [(
            asked,
            World {
                width: 1,
                height: 1,
                depth: Depth::Eight,
                origin: [3, 4],
                pixels: &mut below,
            },
        )];
        let (pixel, region) = Call::running_frame(
            WHEN,
            &mut world(&mut input),
            &mut sent,
            &comp,
            true,
            capture,
        );
        let [a, r, g, b] = pixel.unwrap();
        assert!((a - 0.2).abs() < 1e-6 && (r - 0.8).abs() < 1e-6 && g == 0.0 && b == 0.0);
        assert_eq!(
            (region.left, region.top, region.right, region.bottom),
            (3, 4, 4, 5)
        );

        // The same pixels at the same place have the same GUID; frames without
        // pixels have none in common.
        let id = |red: Option<u8>, left| {
            // SAFETY: all-zero is a valid PF_EffectWorld; it has one pixel.
            let mut world = unsafe {
                let mut world: ae::PF_EffectWorld = std::mem::zeroed();
                make_world(1, 1, ARGB32, &mut world);
                (*world.data).red = red.unwrap_or(0);
                world
            };
            let mut receipt = Receipt {
                world: red.map_or(std::ptr::null_mut(), |_| (&raw mut world).cast()),
                region: ae::A_LRect {
                    left,
                    top: 0,
                    right: left + 1,
                    bottom: 1,
                },
            };
            let mut guid = std::ptr::null_mut();
            // SAFETY: a receipt and an out value; the block and the world are
            // the test's.
            unsafe {
                assert_eq!(receipt_guid((&raw mut receipt).cast(), &mut guid), ok());
                free_world(&mut world);
                super::super::script::taken_block(guid)
            }
        };
        assert_eq!(id(Some(5), 0), id(Some(5), 0));
        assert_eq!(id(Some(5), 0).len(), 16);
        let others = [
            id(Some(5), 0),
            id(Some(6), 0),
            id(Some(5), 1),
            id(None, 0),
            id(None, 0),
        ];
        for (i, a) in others.iter().enumerate() {
            assert!(!others[i + 1..].contains(a));
        }

        // While it draws it is noted too, and the frame is drawn again with it.
        let noted =
            Call::running_frame(WHEN, &mut world(&mut input), &mut [], &comp, true, |call| {
                capture(call);
                let frame = call.frame.as_ref().unwrap();
                assert_eq!(frame.renders_wanted, frame.renders_read);
                (call.unsupported().is_some(), frame.renders_read.len())
            });
        assert_eq!(noted, (false, 1));
    }
}
