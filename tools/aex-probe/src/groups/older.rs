//! The versions of the AEGP suites that plug-ins still ask for (`used.tsv`), the
//! persistent data, the compute cache and an instance's own data.

use std::ffi::{c_char, c_void};
use std::mem::zeroed;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use after_effects_sys as ae;

use super::aegp::{ID, deep, get, matrix, numbers, time};
use crate::Moment;
use crate::moment::null;

pub fn ask(m: &mut Moment<'_>) {
    // SAFETY: the host's structs and suites, as their bindings say.
    unsafe {
        sequence(m);
        active(m);
        default_camera(m, false);
        if m.is(ae::PF_Cmd_GLOBAL_SETUP as u32) {
            register(m);
            persistent(m);
            return;
        }
        if m.is(ae::PF_Cmd_PARAMS_SETUP as u32) || m.is(ae::PF_Cmd_USER_CHANGED_PARAM as u32) {
            persistent(m);
        }
        if m.renders() || m.is(ae::PF_Cmd_SMART_PRE_RENDER as u32) {
            layers(m);
            if m.renders() {
                cache(m);
            }
            if m.case == Some(1) {
                persistent(m);
            }
        }
    }
}

// ---------------------------------------------------------------- older suites

unsafe fn register(m: &mut Moment<'_>) {
    macro_rules! ask {
        ($($t:ident $v:literal)*) => {$(
            // SAFETY: plain values and a NUL-terminated name.
            unsafe {
                if let Ok(u) = m.suite::<ae::$t>(ae::kAEGPUtilitySuite, $v) {
                    let mut id = 0;
                    crate::log::at(&format!("older {} line {}", m.condition(), line!()));
                    let err = u.AEGP_RegisterWithAEGP.unwrap()(std::ptr::null_mut(), c"BAE Probe".as_ptr(), &mut id);
                    m.note("AEGP Utility Suite.AEGP_RegisterWithAEGP", concat!("v", $v), err, id != 0);
                }
            }
        )*};
    }
    ask!(AEGP_UtilitySuite3 7 AEGP_UtilitySuite4 10 AEGP_UtilitySuite5 11 AEGP_UtilitySuite6 13);
}

unsafe fn layers(m: &mut Moment<'_>) {
    let Ok(pf) = m.suite::<ae::AEGP_PFInterfaceSuite1>(ae::kAEGPPFInterfaceSuite, 1) else {
        return;
    };
    // SAFETY: the host's suites, handles they gave.
    unsafe {
        let (mut l, mut now): (ae::AEGP_LayerH, ae::A_Time) = (zeroed(), zeroed());
        if pf.AEGP_GetEffectLayer.unwrap()(m.i.effect_ref, &mut l) != 0 || l.is_null() {
            return;
        }
        let (t, scale) = (m.i.current_time, m.i.time_scale);
        pf.AEGP_ConvertEffectToCompTime.unwrap()(m.i.effect_ref, t, scale, &mut now);
        let (own, comp) = (
            ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode,
            ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode,
        );
        macro_rules! layer {
            ($($t:ident $v:literal)*) => {$(
                if let Ok(s) = m.suite::<ae::$t>(ae::kAEGPLayerSuite, $v) {
                    let at = concat!("v", $v);
                    get!(m, "AEGP Layer Suite", at, s, AEGP_GetLayerInPoint(l, own), ae::A_Time, time);
                    get!(m, "AEGP Layer Suite", at, s, AEGP_GetLayerInPoint(l, comp), ae::A_Time, |t: &ae::A_Time| format!("comp {}", time(t)));
                    get!(m, "AEGP Layer Suite", at, s, AEGP_GetLayerDuration(l, own), ae::A_Time, time);
                    get!(m, "AEGP Layer Suite", at, s, AEGP_GetLayerDuration(l, comp), ae::A_Time, |t: &ae::A_Time| format!("comp {}", time(t)));
                    get!(m, "AEGP Layer Suite", at, s, AEGP_GetLayerFlags(l), ae::AEGP_LayerFlags, |f: &ae::AEGP_LayerFlags| format!("{:#x}", *f as u32));
                    get!(m, "AEGP Layer Suite", at, s, AEGP_GetLayerObjectType(l), ae::AEGP_ObjectType, |k: &ae::AEGP_ObjectType| *k as i32);
                    get!(m, "AEGP Layer Suite", at, s, AEGP_ConvertLayerToCompTime(l, &now), ae::A_Time, time);
                    get!(m, "AEGP Layer Suite", at, s, AEGP_ConvertCompToLayerTime(l, &now), ae::A_Time, time);
                    get!(m, "AEGP Layer Suite", at, s, AEGP_GetLayerToWorldXform(l, &now), ae::A_Matrix4, matrix);
                    if m.renders() && !deep(m) {
                        get!(m, "AEGP Layer Suite", at, s, AEGP_GetLayerMaskedBounds(l, own, &now), ae::A_FloatRect,
                            |r: &ae::A_FloatRect| numbers(&[r.left, r.top, r.right, r.bottom]));
                    }
                    let c = get!(m, "AEGP Layer Suite", at, s, AEGP_GetLayerParentComp(l), ae::AEGP_CompH, |c: &ae::AEGP_CompH| null(*c));
                    if !c.is_null() {
                        get!(m, "AEGP Layer Suite", at, s, AEGP_GetCompNumLayers(c), ae::A_long, |n: &ae::A_long| *n);
                        comps(m, c);
                    }
                }
            )*};
        }
        layer!(AEGP_LayerSuite5 11 AEGP_LayerSuite6 12 AEGP_LayerSuite7 13 AEGP_LayerSuite8 14);
        effect(m, pf, &now);
    }
}

/// The layer the user is at, while they work (never asked while a frame renders).
unsafe fn active(m: &mut Moment<'_>) {
    let mine = [
        ae::PF_Cmd_USER_CHANGED_PARAM as u32,
        ae::PF_Cmd_UPDATE_PARAMS_UI as u32,
        ae::PF_Cmd_EVENT as u32,
        ae::PF_Cmd_SEQUENCE_SETUP as u32,
        ae::PF_Cmd_SEQUENCE_RESETUP as u32,
    ];
    if !mine.into_iter().any(|c| m.is(c)) {
        return;
    }
    macro_rules! ask {
        ($($t:ident $v:literal)*) => {$(
            // SAFETY: the host's suite and an out value.
            unsafe {
                if let Ok(s) = m.suite::<ae::$t>(ae::kAEGPLayerSuite, $v) {
                    get!(m, "AEGP Layer Suite", concat!("v", $v), s, AEGP_GetActiveLayer(), ae::AEGP_LayerH, |l: &ae::AEGP_LayerH| null(*l));
                }
            }
        )*};
    }
    ask!(AEGP_LayerSuite5 11 AEGP_LayerSuite9 15);
}

/// All of what `AEGP_GetEffectCamera` gives when the comp has no camera.
pub fn camera(m: &mut Moment<'_>) {
    // SAFETY: in a command of the host's.
    unsafe { default_camera(m, true) }
}

/// The keyframes of layers' own data, and its value at other times.
pub fn keys(m: &mut Moment<'_>) {
    if !m.renders() || !matches!(m.case, Some(190..=192)) {
        return;
    }
    let (Ok(pf), Ok(l), Ok(s), Ok(k)) = (
        m.suite::<ae::AEGP_PFInterfaceSuite1>(ae::kAEGPPFInterfaceSuite, 1),
        m.suite::<ae::AEGP_LayerSuite9>(ae::kAEGPLayerSuite, 15),
        m.suite::<ae::AEGP_StreamSuite6>(ae::kAEGPStreamSuite, 11),
        m.suite::<ae::AEGP_KeyframeSuite5>(ae::kAEGPKeyframeSuite, 5),
    ) else {
        return;
    };
    // SAFETY: the host's suites and handles.
    unsafe {
        let mut own: ae::AEGP_LayerH = std::ptr::null_mut();
        let mut comp: ae::AEGP_CompH = std::ptr::null_mut();
        pf.AEGP_GetEffectLayer.unwrap()(m.i.effect_ref, &mut own);
        l.AEGP_GetLayerParentComp.unwrap()(own, &mut comp);
        let modes = [
            ("layer", ae::AEGP_LTimeMode_LayerTime as ae::AEGP_LTimeMode),
            ("comp", ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode),
        ];
        let shown = |v: &ae::AEGP_StreamVal2| {
            let n = [v.three_d.x, v.three_d.y, v.three_d.z].map(|n| format!("{n:.3}"));
            n.join(" ")
        };
        for i in 0..2 {
            let mut layer: ae::AEGP_LayerH = std::ptr::null_mut();
            l.AEGP_GetCompLayerByIndex.unwrap()(comp, i, &mut layer);
            for which in [0, 1, 2, 3, 4, 6, 7] {
                let which = which as ae::AEGP_LayerStream;
                let at = format!("layer {i} stream {which:02}");
                crate::log::at(&format!("keys {at} {}", m.condition()));
                for (mode_name, mode) in modes {
                    if which == 6 {
                        continue;
                    }
                    for t in [-10, 0, 20, 40, 70] {
                        let then = ae::A_Time {
                            value: t,
                            scale: 50,
                        };
                        for before in [0, 1] {
                            let (mut v, mut ty): (ae::AEGP_StreamVal2, ae::AEGP_StreamType) =
                                (zeroed(), zeroed());
                            let err = s.AEGP_GetLayerStreamValue.unwrap()(
                                layer, which, mode, &then, before, &mut v, &mut ty,
                            );
                            let at = format!("{at} at {t}/50 {mode_name} pre-expression {before}");
                            m.note("keys.AEGP_GetLayerStreamValue", &at, err, shown(&v));
                        }
                    }
                }
                let mut h: ae::AEGP_StreamRefH = std::ptr::null_mut();
                let err = s.AEGP_GetNewLayerStream.unwrap()(1, layer, which, &mut h);
                if err != 0 || h.is_null() {
                    m.note("keys.AEGP_GetNewLayerStream", &at, err, null(h));
                    continue;
                }
                let mut vary: ae::A_Boolean = 9;
                let err = s.AEGP_IsStreamTimevarying.unwrap()(h, &mut vary);
                m.note("keys.AEGP_IsStreamTimevarying", &at, err, vary);
                let mut on: ae::A_Boolean = 9;
                let err = s.AEGP_GetExpressionState.unwrap()(1, h, &mut on);
                m.note("keys.AEGP_GetExpressionState", &at, err, on);
                let mut n = -9;
                let err = k.AEGP_GetStreamNumKFs.unwrap()(h, &mut n);
                m.note("keys.AEGP_GetStreamNumKFs", &at, err, n);
                let (mut d, mut e) = (-9, -9);
                let err = k.AEGP_GetStreamValueDimensionality.unwrap()(h, &mut d);
                m.note("keys.AEGP_GetStreamValueDimensionality", &at, err, d);
                let err = k.AEGP_GetStreamTemporalDimensionality.unwrap()(h, &mut e);
                m.note("keys.AEGP_GetStreamTemporalDimensionality", &at, err, e);
                for key in 0..n.max(0) {
                    let at = format!("{at} key {key}");
                    for (mode_name, mode) in modes {
                        let mut t: ae::A_Time = zeroed();
                        let err = k.AEGP_GetKeyframeTime.unwrap()(h, key, mode, &mut t);
                        let seconds = f64::from(t.value) / f64::from(t.scale.max(1));
                        let at = format!("{at} {mode_name}");
                        m.note("keys.AEGP_GetKeyframeTime", &at, err, format!("{seconds:.4}"));
                    }
                    if which == 6 {
                        continue;
                    }
                    let mut v: ae::AEGP_StreamValue2 = zeroed();
                    let err = k.AEGP_GetNewKeyframeValue.unwrap()(1, h, key, &mut v);
                    m.note("keys.AEGP_GetNewKeyframeValue", &at, err, shown(&v.val));
                    if err == 0 {
                        s.AEGP_DisposeStreamValue.unwrap()(&mut v);
                    }
                    let (mut a, mut b) = (zeroed(), zeroed());
                    let err = k.AEGP_GetKeyframeInterpolation.unwrap()(h, key, &mut a, &mut b);
                    let both = format!("{} {}", a as i32, b as i32);
                    m.note("keys.AEGP_GetKeyframeInterpolation", &at, err, both);
                }
                s.AEGP_DisposeStream.unwrap()(h);
            }
        }
    }
}

/// Every layer stream of every layer.
pub fn streams(m: &mut Moment<'_>) {
    if !m.renders() || !matches!(m.case, Some(3 | 4 | 7 | 121)) || m.i.current_time == 0 {
        return;
    }
    let (Ok(pf), Ok(l), Ok(s), Ok(k)) = (
        m.suite::<ae::AEGP_PFInterfaceSuite1>(ae::kAEGPPFInterfaceSuite, 1),
        m.suite::<ae::AEGP_LayerSuite9>(ae::kAEGPLayerSuite, 15),
        m.suite::<ae::AEGP_StreamSuite6>(ae::kAEGPStreamSuite, 11),
        m.suite::<ae::AEGP_KeyframeSuite5>(ae::kAEGPKeyframeSuite, 5),
    ) else {
        return;
    };
    // SAFETY: the host's suites and handles.
    unsafe {
        let mut now: ae::A_Time = zeroed();
        let (t, scale) = (m.i.current_time, m.i.time_scale);
        pf.AEGP_ConvertEffectToCompTime.unwrap()(m.i.effect_ref, t, scale, &mut now);
        let (mut own, mut comp) = (std::ptr::null_mut(), std::ptr::null_mut());
        pf.AEGP_GetEffectLayer.unwrap()(m.i.effect_ref, &mut own);
        l.AEGP_GetLayerParentComp.unwrap()(own, &mut comp);
        let mut count = 0;
        l.AEGP_GetCompNumLayers.unwrap()(comp, &mut count);
        for i in 0..count {
            let mut layer: ae::AEGP_LayerH = std::ptr::null_mut();
            l.AEGP_GetCompLayerByIndex.unwrap()(comp, i, &mut layer);
            let mut kind: ae::AEGP_ObjectType = zeroed();
            l.AEGP_GetLayerObjectType.unwrap()(layer, &mut kind);
            for which in 0..ae::AEGP_LayerStream_NUMTYPES as i32 {
                let at = format!("layer {i} kind {} stream {which:02}", kind as i32);
                crate::log::at(&format!("{at} {}", m.condition()));
                let mut h: ae::AEGP_StreamRefH = std::ptr::null_mut();
                let which = which as ae::AEGP_LayerStream;
                // (AE does not come back when it is asked for one the layer does not have.)
                let mut legal: ae::A_Boolean = 0;
                s.AEGP_IsStreamLegal.unwrap()(layer, which, &mut legal);
                if legal == 0 {
                    continue;
                }
                let err = s.AEGP_GetNewLayerStream.unwrap()(1, layer, which, &mut h);
                m.note("AEGP Stream Suite.AEGP_GetNewLayerStream", &at, err, null(h));
                let mode = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
                let (mut v, mut ty): (ae::AEGP_StreamVal2, ae::AEGP_StreamType) =
                    (zeroed(), zeroed());
                let err = s.AEGP_GetLayerStreamValue.unwrap()(
                    layer, which, mode, &now, 0, &mut v, &mut ty,
                );
                m.note("AEGP Stream Suite.AEGP_GetLayerStreamValue", &at, err, ty as i32);
                if h.is_null() {
                    continue;
                }
                let mut ty: ae::AEGP_StreamType = zeroed();
                let err = s.AEGP_GetStreamType.unwrap()(h, &mut ty);
                m.note("AEGP Stream Suite.AEGP_GetStreamType", &at, err, ty as i32);
                let mut n = -9;
                let err = k.AEGP_GetStreamNumKFs.unwrap()(h, &mut n);
                m.note("AEGP Keyframe Suite.AEGP_GetStreamNumKFs", &at, err, n);
                let mut vary: ae::A_Boolean = 9;
                let err = s.AEGP_CanVaryOverTime.unwrap()(h, &mut vary);
                m.note("AEGP Stream Suite.AEGP_CanVaryOverTime", &at, err, vary);
                s.AEGP_DisposeStream.unwrap()(h);
            }
        }
    }
}

/// What `AEGP_GetEffectCamera` gives for a 3D layer in a comp without a camera.
unsafe fn default_camera(m: &mut Moment<'_>, all: bool) {
    if !m.renders() || !matches!(m.case, Some(7 | 100..=103 | 116)) {
        return;
    }
    let (Ok(pf), Ok(l), Ok(s)) = (
        m.suite::<ae::AEGP_PFInterfaceSuite1>(ae::kAEGPPFInterfaceSuite, 1),
        m.suite::<ae::AEGP_LayerSuite9>(ae::kAEGPLayerSuite, 15),
        m.suite::<ae::AEGP_StreamSuite6>(ae::kAEGPStreamSuite, 11),
    ) else {
        return;
    };
    // SAFETY: the host's suites and handles.
    unsafe {
        let mut now: ae::A_Time = zeroed();
        let (t, scale) = (m.i.current_time, m.i.time_scale);
        pf.AEGP_ConvertEffectToCompTime.unwrap()(m.i.effect_ref, t, scale, &mut now);
        let camera = get!(
            m,
            "AEGP PF Interface Suite",
            "camera",
            pf,
            AEGP_GetEffectCamera(m.i.effect_ref, &now),
            ae::AEGP_LayerH,
            |c: &ae::AEGP_LayerH| null(*c)
        );
        if camera.is_null() {
            return;
        }
        let at = "the camera";
        get!(
            m,
            "AEGP Layer Suite",
            at,
            l,
            AEGP_GetLayerObjectType(camera),
            ae::AEGP_ObjectType,
            |k: &ae::AEGP_ObjectType| *k as i32
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            l,
            AEGP_GetLayerID(camera),
            ae::AEGP_LayerIDVal,
            |v: &ae::AEGP_LayerIDVal| *v
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            l,
            AEGP_GetLayerFlags(camera),
            ae::AEGP_LayerFlags,
            |f: &ae::AEGP_LayerFlags| format!("{:#x}", *f as u32)
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            l,
            AEGP_GetLayerToWorldXform(camera, &now),
            ae::A_Matrix4,
            matrix
        );
        let mode = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
        let zoom = ae::AEGP_LayerStream_ZOOM as ae::AEGP_LayerStream;
        let (mut v, mut kind): (ae::AEGP_StreamVal2, ae::AEGP_StreamType) = (zeroed(), zeroed());
        crate::log::at(&format!("zoom of the camera {}", m.condition()));
        let err =
            s.AEGP_GetLayerStreamValue.unwrap()(camera, zoom, mode, &now, 0, &mut v, &mut kind);
        m.note(
            "AEGP Stream Suite.AEGP_GetLayerStreamValue",
            "zoom of the camera",
            err,
            format!("{} {:.4}", kind as i32, v.one_d),
        );
        if !all {
            return;
        }
        for which in 0..=ae::AEGP_LayerStream_NUMTYPES as i32 {
            let which = which as ae::AEGP_LayerStream;
            let at = format!("camera's stream {which:02}");
            crate::log::at(&format!("{at} {}", m.condition()));
            let mut legal: ae::A_Boolean = 9;
            let err = s.AEGP_IsStreamLegal.unwrap()(camera, which, &mut legal);
            m.note("AEGP Stream Suite.AEGP_IsStreamLegal", &at, err, legal);
            if err != 0 || legal != 1 {
                continue;
            }
            let (mut v, mut kind): (ae::AEGP_StreamVal2, ae::AEGP_StreamType) =
                (zeroed(), zeroed());
            let err = s.AEGP_GetLayerStreamValue.unwrap()(
                camera, which, mode, &now, 0, &mut v, &mut kind,
            );
            let n = [v.three_d.x, v.three_d.y, v.three_d.z].map(|n| format!("{n:.4}"));
            m.note(
                "AEGP Stream Suite.AEGP_GetLayerStreamValue",
                &at,
                err,
                format!("{} {}", kind as i32, n.join(" ")),
            );
        }
        let mut item: ae::AEGP_ItemH = std::ptr::null_mut();
        let err = l.AEGP_GetLayerSourceItem.unwrap()(camera, &mut item);
        m.note("AEGP Layer Suite.AEGP_GetLayerSourceItem", at, err, null(item));
        let mut parent: ae::AEGP_LayerH = std::ptr::null_mut();
        let err = l.AEGP_GetLayerParent.unwrap()(camera, &mut parent);
        m.note("AEGP Layer Suite.AEGP_GetLayerParent", at, err, null(parent));
        let mut index = -9;
        let err = l.AEGP_GetLayerIndex.unwrap()(camera, &mut index);
        m.note("AEGP Layer Suite.AEGP_GetLayerIndex", at, err, index);
        if let Ok(c) = m.suite::<ae::AEGP_CameraSuite2>(ae::kAEGPCameraSuite, 2) {
            let mut kind: ae::AEGP_CameraType = zeroed();
            let err = c.AEGP_GetCameraType.unwrap()(camera, &mut kind);
            m.note("AEGP Camera Suite.AEGP_GetCameraType", at, err, kind);
            let (mut units, mut film): (ae::AEGP_FilmSizeUnits, ae::A_FpLong) = (zeroed(), 0.0);
            let err = c.AEGP_GetCameraFilmSize.unwrap()(camera, &mut units, &mut film);
            m.note("AEGP Camera Suite.AEGP_GetCameraFilmSize", at, err, format!("{units} {film}"));
        }
    }
}

unsafe fn comps(m: &mut Moment<'_>, c: ae::AEGP_CompH) {
    // SAFETY: a comp of the host's.
    unsafe {
        macro_rules! comp {
            ($($t:ident $v:literal)*) => {$(
                if let Ok(s) = m.suite::<ae::$t>(ae::kAEGPCompSuite, $v) {
                    let at = concat!("v", $v);
                    get!(m, "AEGP Comp Suite", at, s, AEGP_GetCompDisplayStartTime(c), ae::A_Time, time);
                    get!(m, "AEGP Comp Suite", at, s, AEGP_GetCompFlags(c), ae::A_long, |f: &ae::A_long| format!("{f:#x}"));
                    get!(m, "AEGP Comp Suite", at, s, AEGP_GetCompFrameDuration(c), ae::A_Time, time);
                    get!(m, "AEGP Comp Suite", at, s, AEGP_GetCompBGColor(c), ae::AEGP_ColorVal,
                        |b: &ae::AEGP_ColorVal| numbers(&[b.alphaF, b.redF, b.greenF, b.blueF]));
                    let mut phase: ae::A_Ratio = zeroed();
                    get!(m, "AEGP Comp Suite", at, s, AEGP_GetCompShutterAnglePhase(c, &mut phase), ae::A_Ratio,
                        |_: &ae::A_Ratio| "");
                    let mut angle: ae::A_Ratio = zeroed();
                    crate::log::at(&format!("older {} line {}", m.condition(), line!()));
                    let err = s.AEGP_GetCompShutterAnglePhase.unwrap()(c, &mut angle, &mut phase);
                    m.note("AEGP Comp Suite.AEGP_GetCompShutterAnglePhase", at, err,
                        format!("{}/{} {}/{}", angle.num, angle.den, phase.num, phase.den));
                    let item = get!(m, "AEGP Comp Suite", at, s, AEGP_GetItemFromComp(c), ae::AEGP_ItemH, |i: &ae::AEGP_ItemH| null(*i));
                    if !item.is_null() && let Ok(i) = m.suite::<ae::AEGP_ItemSuite6>(ae::kAEGPItemSuite, 10) {
                        get!(m, "AEGP Item Suite", "v10", i, AEGP_GetItemPixelAspectRatio(item), ae::A_Ratio, |r: &ae::A_Ratio| format!("{}/{}", r.num, r.den));
                        let (mut w, mut h) = (0, 0);
                        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
                        let err = i.AEGP_GetItemDimensions.unwrap()(item, &mut w, &mut h);
                        m.note("AEGP Item Suite.AEGP_GetItemDimensions", "v10", err, format!("{w}x{h}"));
                    }
                }
            )*};
        }
        comp!(AEGP_CompSuite4 9 AEGP_CompSuite5 11 AEGP_CompSuite6 14 AEGP_CompSuite10 21 AEGP_CompSuite11 25);
        if let Ok(s) = m.suite::<ae::AEGP_CompSuite6>(ae::kAEGPCompSuite, 14) {
            get!(
                m,
                "AEGP Comp Suite",
                "v14",
                s,
                AEGP_GetCompSuggestedMotionBlurSamples(c),
                ae::A_long,
                |n: &ae::A_long| *n
            );
        }
    }
}

/// The effect as an AEGP one, its streams and their values at the old version.
unsafe fn effect(m: &mut Moment<'_>, pf: &ae::AEGP_PFInterfaceSuite1, now: &ae::A_Time) {
    let id = ID.load(Ordering::Relaxed);
    let (Ok(e), Ok(s)) = (
        m.suite::<ae::AEGP_EffectSuite2>(ae::kAEGPEffectSuite, 2),
        m.suite::<ae::AEGP_StreamSuite2>(ae::kAEGPStreamSuite, 7),
    ) else {
        return;
    };
    // SAFETY: handles the host gives, each given back.
    unsafe {
        let h = get!(
            m,
            "AEGP PF Interface Suite",
            "",
            pf,
            AEGP_GetNewEffectForEffect(id, m.i.effect_ref),
            ae::AEGP_EffectRefH,
            |h: &ae::AEGP_EffectRefH| null(*h)
        );
        if h.is_null() {
            return;
        }
        for index in 0..=3 {
            let at = format!("v7 stream {index}");
            let stream = get!(
                m,
                "AEGP Stream Suite",
                &at,
                s,
                AEGP_GetNewEffectStreamByIndex(id, h, index),
                ae::AEGP_StreamRefH,
                |s: &ae::AEGP_StreamRefH| null(*s)
            );
            if stream.is_null() {
                continue;
            }
            let kind = get!(
                m,
                "AEGP Stream Suite",
                &at,
                s,
                AEGP_GetStreamType(stream),
                ae::AEGP_StreamType,
                |k: &ae::AEGP_StreamType| *k as i32
            );
            if kind as i32 != ae::AEGP_StreamType_NO_DATA as i32 {
                let mode = ae::AEGP_LTimeMode_CompTime as ae::AEGP_LTimeMode;
                let mut v = get!(
                    m,
                    "AEGP Stream Suite",
                    &at,
                    s,
                    AEGP_GetNewStreamValue(id, stream, mode, now, 0),
                    ae::AEGP_StreamValue,
                    |v: &ae::AEGP_StreamValue| if kind as i32 == ae::AEGP_StreamType_OneD as i32 {
                        numbers(&[v.val.one_d])
                    } else {
                        format!("kind {}", kind as i32)
                    }
                );
                crate::log::at(&format!("older {} line {}", m.condition(), line!()));
                let err = s.AEGP_DisposeStreamValue.unwrap()(&mut v);
                m.note("AEGP Stream Suite.AEGP_DisposeStreamValue", &at, err, "");
            }
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.AEGP_DisposeStream.unwrap()(stream);
            m.note("AEGP Stream Suite.AEGP_DisposeStream", &at, err, "");
        }
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = e.AEGP_DisposeEffect.unwrap()(h);
        m.note("AEGP Effect Suite.AEGP_DisposeEffect", "v2", err, "");
    }
}

// ------------------------------------------------------------ persistent data

unsafe fn persistent(m: &mut Moment<'_>) {
    const N: &str = "AEGP Persistent Data Suite";
    let Ok(s) = m.suite::<ae::AEGP_PersistentDataSuite3>(ae::kAEGPPersistentDataSuite, 3) else {
        return;
    };
    let section = c"BAE Probe".as_ptr();
    // SAFETY: NUL-terminated names, buffers of the sizes said.
    unsafe {
        let b = get!(
            m,
            "AEGP Persistent Data Suite",
            "v3",
            s,
            AEGP_GetApplicationBlob(),
            ae::AEGP_PersistentBlobH,
            |b: &ae::AEGP_PersistentBlobH| null(*b)
        );
        if b.is_null() {
            return;
        }
        let exists = |m: &mut Moment<'_>, key: *const c_char, at: &str| {
            let mut there = 7;
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.AEGP_DoesKeyExist.unwrap()(b, section, key, &mut there);
            m.note(&format!("{N}.AEGP_DoesKeyExist"), at, err, there);
        };
        let (number, float, text, bytes) = (
            c"Number".as_ptr(),
            c"Float".as_ptr(),
            c"Text".as_ptr(),
            c"Bytes".as_ptr(),
        );
        exists(m, number, "v3 not there");
        get!(
            m,
            "AEGP Persistent Data Suite",
            "v3 not there",
            s,
            AEGP_GetLong(b, section, number, 41),
            ae::A_long,
            |v: &ae::A_long| *v
        );
        exists(m, number, "v3 after its default was asked");
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = s.AEGP_SetLong.unwrap()(b, section, number, 42);
        m.note(&format!("{N}.AEGP_SetLong"), "v3", err, "");
        exists(m, number, "v3 there");
        get!(
            m,
            "AEGP Persistent Data Suite",
            "v3 there",
            s,
            AEGP_GetLong(b, section, number, 41),
            ae::A_long,
            |v: &ae::A_long| *v
        );
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = s.AEGP_SetFpLong.unwrap()(b, section, float, 0.1);
        m.note(&format!("{N}.AEGP_SetFpLong"), "v3", err, "");
        get!(
            m,
            "AEGP Persistent Data Suite",
            "v3 there",
            s,
            AEGP_GetFpLong(b, section, float, 9.0),
            f64,
            |v: &f64| *v
        );
        for (at, size) in [("v3 not there", 16u32), ("v3 not there, 4 bytes", 4)] {
            string(m, s, b, text, at, size);
            let _ = s.AEGP_DeleteEntry.unwrap()(b, section, text);
        }
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = s.AEGP_SetString.unwrap()(b, section, text, c"kept text".as_ptr());
        m.note(&format!("{N}.AEGP_SetString"), "v3", err, "");
        for (at, size) in [("v3 there", 16u32), ("v3 there, 4 bytes", 4)] {
            string(m, s, b, text, at, size);
        }
        // The same key asked as another kind.
        get!(
            m,
            "AEGP Persistent Data Suite",
            "v3 a text",
            s,
            AEGP_GetLong(b, section, text, 41),
            ae::A_long,
            |v: &ae::A_long| *v
        );
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = s.AEGP_SetString.unwrap()(b, section, text, c"kept text".as_ptr());
        m.note(&format!("{N}.AEGP_SetString"), "v3 again", err, "");
        // Every kind asked as every other.
        for (at, kept) in [
            ("12abc", c"12abc"),
            ("-7.9", c"-7.9"),
            ("0x1F", c"0x1F"),
            ("ABC1", c"ABC1"),
            ("empty", c""),
        ] {
            let _ = s.AEGP_SetString.unwrap()(b, section, text, kept.as_ptr());
            others(m, s, b, text, &format!("v3 text {at}"));
        }
        for n in [42, -3, 1_000_000] {
            let _ = s.AEGP_SetLong.unwrap()(b, section, text, n);
            others(m, s, b, text, &format!("v3 long {n}"));
        }
        for n in [0.1, 2.0, -1234567.891] {
            let _ = s.AEGP_SetFpLong.unwrap()(b, section, text, n);
            others(m, s, b, text, &format!("v3 float {n}"));
        }
        for d in [&[1u8, 0, 255, 65][..], b"text", b"\n\"\\"] {
            let _ = s.AEGP_SetData.unwrap()(b, section, text, d.len() as _, d.as_ptr().cast());
            others(m, s, b, text, &format!("v3 data {d:?}"));
        }
        let err = s.AEGP_SetString.unwrap()(b, section, text, c"kept text".as_ptr());
        m.note(&format!("{N}.AEGP_SetString"), "v3 again", err, "");
        let data = [1u8, 0, 255, 65];
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = s.AEGP_SetData.unwrap()(b, section, bytes, 4, data.as_ptr().cast());
        m.note(&format!("{N}.AEGP_SetData"), "v3", err, "");
        for size in [4u32, 2, 6] {
            let (other, mut got) = ([9u8; 8], [7u8; 8]);
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.AEGP_GetData.unwrap()(
                b,
                section,
                bytes,
                size,
                other.as_ptr().cast(),
                got.as_mut_ptr().cast(),
            );
            m.note(
                &format!("{N}.AEGP_GetData"),
                &format!("v3 {size} of 4 bytes"),
                err,
                format!("{got:?}"),
            );
            let _ = s.AEGP_SetData.unwrap()(b, section, bytes, 4, data.as_ptr().cast());
        }
        get!(
            m,
            "AEGP Persistent Data Suite",
            "v3",
            s,
            AEGP_GetNumKeys(b, section),
            ae::A_long,
            |v: &ae::A_long| *v
        );
        for i in 0..4 {
            let mut name = [0 as c_char; 32];
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.AEGP_GetValueKeyByIndex.unwrap()(b, section, i, 32, name.as_mut_ptr());
            m.note(
                &format!("{N}.AEGP_GetValueKeyByIndex"),
                &format!("v3 {i}"),
                err,
                words(&name),
            );
        }
        for (key, at) in [
            (number, "v3"),
            (float, "v3"),
            (text, "v3"),
            (bytes, "v3"),
            (number, "v3 not there"),
        ] {
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.AEGP_DeleteEntry.unwrap()(b, section, key);
            m.note(&format!("{N}.AEGP_DeleteEntry"), at, err, "");
        }
        exists(m, number, "v3 deleted");
    }
}

/// What is at `key` asked as each kind.
unsafe fn others(
    m: &mut Moment<'_>,
    s: &ae::AEGP_PersistentDataSuite3,
    b: ae::AEGP_PersistentBlobH,
    key: *const c_char,
    at: &str,
) {
    let section = c"BAE Probe".as_ptr();
    // SAFETY: NUL-terminated names, places for the values.
    unsafe {
        string(m, s, b, key, at, 32);
        let mut long = 77;
        let err = s.AEGP_GetLong.unwrap()(b, section, key, 41, &mut long);
        m.note("AEGP Persistent Data Suite.AEGP_GetLong", at, err, long);
        let mut float = 77.0;
        let err = s.AEGP_GetFpLong.unwrap()(b, section, key, 9.0, &mut float);
        m.note("AEGP Persistent Data Suite.AEGP_GetFpLong", at, err, float);
        let (other, mut got) = ([9u8; 4], [7u8; 4]);
        let err = s.AEGP_GetData.unwrap()(
            b,
            section,
            key,
            4,
            other.as_ptr().cast(),
            got.as_mut_ptr().cast(),
        );
        m.note(
            "AEGP Persistent Data Suite.AEGP_GetData",
            at,
            err,
            format!("{got:?}"),
        );
        string(m, s, b, key, &format!("{at}, afterwards"), 32);
    }
}

unsafe fn string(
    m: &mut Moment<'_>,
    s: &ae::AEGP_PersistentDataSuite3,
    b: ae::AEGP_PersistentBlobH,
    key: *const c_char,
    at: &str,
    size: u32,
) {
    let (mut buf, mut actual) = ([b'#' as c_char; 32], 77);
    // SAFETY: the buffer is longer than said.
    crate::log::at(&format!("older {} line {}", m.condition(), line!()));
    let err = unsafe {
        s.AEGP_GetString.unwrap()(
            b,
            c"BAE Probe".as_ptr(),
            key,
            c"default".as_ptr(),
            size as _,
            buf.as_mut_ptr(),
            &mut actual,
        )
    };
    m.note(
        "AEGP Persistent Data Suite.AEGP_GetString",
        at,
        err,
        format!("'{}' {actual}", words(&buf)),
    );
}

fn words(b: &[c_char]) -> String {
    let b: Vec<u8> = b.iter().map(|&c| c as u8).collect();
    String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(&[])).into_owned()
}

// -------------------------------------------------------------- compute cache

/// What the cache asked of us for one checkout, in order.
#[repr(C)]
struct Options {
    key: [i32; 4],
    calls: Mutex<Vec<&'static str>>,
    fails: bool,
}

unsafe extern "C" fn key(
    o: ae::AEGP_CCComputeOptionsRefconP,
    out: ae::AEGP_CCComputeKeyP,
) -> ae::A_Err {
    // SAFETY: our options and the host's place for the key.
    unsafe {
        let o = &*o.cast::<Options>();
        o.calls.lock().unwrap().push("key");
        (*out).bytes = o.key.map(|k| k as _);
    }
    0
}

unsafe extern "C" fn compute(
    o: ae::AEGP_CCComputeOptionsRefconP,
    out: *mut ae::AEGP_CCComputeValueRefconP,
) -> ae::A_Err {
    // SAFETY: as `key`.
    unsafe {
        let o = &*o.cast::<Options>();
        o.calls.lock().unwrap().push("compute");
        if o.fails {
            return 512;
        }
        *out = Box::into_raw(Box::new(o.key[0])).cast();
    }
    0
}

unsafe extern "C" fn size(_: ae::AEGP_CCComputeValueRefconP) -> usize {
    4
}

unsafe extern "C" fn delete(v: ae::AEGP_CCComputeValueRefconP) {
    // SAFETY: `compute` made it.
    drop(unsafe { Box::from_raw(v.cast::<i32>()) });
}

unsafe fn cache(m: &mut Moment<'_>) {
    const CLASS: *const c_char = c"bae.probe.numbers".as_ptr();
    const N: &str = "AEGP Compute Cache";
    let Ok(s) = m.suite::<ae::AEGP_ComputeCacheSuite1>(ae::kAEGPComputeCacheSuite, 1) else {
        return;
    };
    static LOCK: Mutex<i32> = Mutex::new(0);
    // (Every render asks with a class of its own: one at a time.)
    let mut count = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *count += 1;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut options = Options {
        key: [*count, now as i32, (now >> 32) as i32, 5],
        calls: Mutex::default(),
        fails: false,
    };
    let callbacks = ae::AEGP_ComputeCacheCallbacks {
        generate_key: Some(key),
        compute: Some(compute),
        approx_size_value: Some(size),
        delete_compute_value: Some(delete),
    };
    // SAFETY: the options outlive each call; every receipt is given back.
    unsafe {
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = s.AEGP_ClassRegister.unwrap()(CLASS, &callbacks);
        m.note(&format!("{N}.AEGP_ClassRegister"), "", err, "");
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = s.AEGP_ClassRegister.unwrap()(CLASS, &callbacks);
        m.note(&format!("{N}.AEGP_ClassRegister"), "twice", err, "");
        let p = (&raw mut options).cast::<c_void>();
        let said = |m: &mut Moment<'_>, f: &str, at: &str, err: i32, receipt: *mut c_void| {
            let calls = std::mem::take(&mut *(*p.cast::<Options>()).calls.lock().unwrap());
            m.note(
                &format!("{N}.{f}"),
                at,
                err,
                format!("{} {calls:?}", null(receipt)),
            );
            if receipt.is_null() {
                return;
            }
            let mut value = std::ptr::null_mut();
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.AEGP_GetReceiptComputeValue.unwrap()(receipt, &mut value);
            let right = !value.is_null() && *value.cast::<i32>() == (*p.cast::<Options>()).key[0];
            m.note(&format!("{N}.AEGP_GetReceiptComputeValue"), at, err, right);
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.AEGP_CheckinComputeReceipt.unwrap()(receipt);
            m.note(&format!("{N}.AEGP_CheckinComputeReceipt"), at, err, "");
        };
        for at in ["before", "after"] {
            let mut receipt = std::ptr::null_mut();
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.AEGP_CheckoutCached.unwrap()(CLASS, p, &mut receipt);
            said(m, "AEGP_CheckoutCached", at, err, receipt);
            for wait in [true, false] {
                let mut receipt = std::ptr::null_mut();
                crate::log::at(&format!("older {} line {}", m.condition(), line!()));
                let err = s.AEGP_ComputeIfNeededAndCheckout.unwrap()(CLASS, p, wait, &mut receipt);
                said(
                    m,
                    "AEGP_ComputeIfNeededAndCheckout",
                    &format!("{at} wait {wait}"),
                    err,
                    receipt,
                );
            }
        }
        (options.fails, options.key[3]) = (true, 6);
        let p = (&raw mut options).cast::<c_void>();
        for at in ["it fails", "it fails again"] {
            let mut receipt = std::ptr::null_mut();
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.AEGP_ComputeIfNeededAndCheckout.unwrap()(CLASS, p, true, &mut receipt);
            let calls = std::mem::take(&mut *(*p.cast::<Options>()).calls.lock().unwrap());
            m.note(
                &format!("{N}.AEGP_ComputeIfNeededAndCheckout"),
                at,
                err,
                format!("{} {calls:?}", null(receipt)),
            );
        }
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = s.AEGP_ClassUnregister.unwrap()(CLASS);
        m.note(&format!("{N}.AEGP_ClassUnregister"), "", err, "");
        crate::log::at(&format!("older {} line {}", m.condition(), line!()));
        let err = s.AEGP_ClassUnregister.unwrap()(CLASS);
        m.note(&format!("{N}.AEGP_ClassUnregister"), "twice", err, "");
    }
}

// ---------------------------------------------------------- an instance's data

/// The data of one instance, in a handle of the host's: `MAGIC`, whether it is
/// flat, how often it was made again, how often a parameter was changed.
type Data = [i32; 4];
const MAGIC: i32 = 0x4241_4550;

unsafe fn sequence(m: &mut Moment<'_>) {
    // SAFETY: the host's callbacks and handles; ours hold a `Data`.
    unsafe {
        let show = |h: ae::PF_Handle| {
            if h.is_null() {
                return "null".to_string();
            }
            match (*h).cast::<Data>().as_ref() {
                Some(d) if d[0] == MAGIC => format!("flat {} made {} changed {}", d[1], d[2], d[3]),
                Some(_) => "not ours".into(),
                None => "empty".into(),
            }
        };
        let before = m.i.sequence_data;
        m.note("sequence.in_data", "", 0, show(before));
        // (AE ends when it is asked before there is an instance.)
        let drawn = m.renders() || m.is(ae::PF_Cmd_SMART_PRE_RENDER as u32);
        if drawn
            && let Ok(s) =
                m.suite::<ae::PF_EffectSequenceDataSuite1>(ae::kPFEffectSequenceDataSuite, 1)
        {
            let mut h: ae::PF_ConstHandle = zeroed();
            crate::log::at(&format!("older {} line {}", m.condition(), line!()));
            let err = s.PF_GetConstSequenceData.unwrap()(m.i.effect_ref, &mut h);
            m.note(
                "PF Effect Sequence Data Suite.PF_GetConstSequenceData",
                "",
                err,
                show(h as ae::PF_Handle),
            );
        }
        // A plug-in may ask for the state of its parameters as soon as it has an instance.
        if (m.is(ae::PF_Cmd_SEQUENCE_SETUP as u32)
            || m.is(ae::PF_Cmd_SEQUENCE_RESETUP as u32)
            || drawn)
            && let Ok(s) = m.suite::<ae::PF_ParamUtilsSuite3>(ae::kPFParamUtilsSuite, 3)
        {
            for index in [1, 2] {
                let mut state: ae::PF_State = zeroed();
                crate::log::at(&format!("current state {index} {}", m.condition()));
                let err = s.PF_GetCurrentState.unwrap()(
                    m.i.effect_ref,
                    index,
                    std::ptr::null(),
                    std::ptr::null(),
                    &mut state,
                );
                let zero = state.reservedAL.iter().all(|v| *v == 0);
                m.note(
                    "PF Param Utils Suite.PF_GetCurrentState",
                    &format!("no times {index}"),
                    err,
                    if zero { "zeros" } else { "a state" },
                );
            }
        }
        let Some(utils) = m.i.utils.as_ref() else {
            return;
        };
        let new = |d: Data| {
            let h = utils.host_new_handle.unwrap()(size_of::<Data>() as _);
            if !h.is_null() {
                (*h).cast::<Data>().write(d);
            }
            h
        };
        let of = |h: ae::PF_Handle| {
            if h.is_null() || (*h).is_null() {
                [MAGIC, 0, -1, 0]
            } else {
                *(*h).cast::<Data>()
            }
        };
        let cmd = m.cmd;
        let is = |c: i64| cmd as i64 == c;
        if is(ae::PF_Cmd_SEQUENCE_SETUP as i64) {
            m.o.sequence_data = new([MAGIC, 0, 1, 0]);
        } else if is(ae::PF_Cmd_SEQUENCE_RESETUP as i64) {
            let d = of(before);
            m.o.sequence_data = new([MAGIC, 0, d[2] + 1, d[3]]);
            if !before.is_null() {
                utils.host_dispose_handle.unwrap()(before);
            }
        } else if is(ae::PF_Cmd_SEQUENCE_FLATTEN as i64)
            || is(ae::PF_Cmd_GET_FLATTENED_SEQUENCE_DATA as i64)
        {
            let d = of(before);
            m.o.sequence_data = new([MAGIC, 1, d[2], d[3]]);
            if is(ae::PF_Cmd_SEQUENCE_FLATTEN as i64) && !before.is_null() {
                utils.host_dispose_handle.unwrap()(before);
            }
        } else if is(ae::PF_Cmd_SEQUENCE_SETDOWN as i64) && !before.is_null() {
            utils.host_dispose_handle.unwrap()(before);
            m.o.sequence_data = std::ptr::null_mut();
        } else if is(ae::PF_Cmd_USER_CHANGED_PARAM as i64) && !before.is_null() {
            let mut d = of(before);
            d[3] += 1;
            (*before).cast::<Data>().write(d);
            m.o.sequence_data = before;
        }
    }
}

/// Where layers and the camera are, asked at every one of five times in each frame.
pub fn places(m: &mut Moment<'_>) {
    if !m.renders() || !matches!(m.case, Some(200..=206)) {
        return;
    }
    let (Ok(pf), Ok(l)) = (
        m.suite::<ae::AEGP_PFInterfaceSuite1>(ae::kAEGPPFInterfaceSuite, 1),
        m.suite::<ae::AEGP_LayerSuite9>(ae::kAEGPLayerSuite, 15),
    ) else {
        return;
    };
    // SAFETY: the host's suites and handles.
    unsafe {
        let mut now: ae::A_Time = zeroed();
        let (t, scale) = (m.i.current_time, m.i.time_scale);
        pf.AEGP_ConvertEffectToCompTime.unwrap()(m.i.effect_ref, t, scale, &mut now);
        let now = f64::from(now.value) / f64::from(now.scale);
        let (mut own, mut comp) = (std::ptr::null_mut(), std::ptr::null_mut());
        pf.AEGP_GetEffectLayer.unwrap()(m.i.effect_ref, &mut own);
        l.AEGP_GetLayerParentComp.unwrap()(own, &mut comp);
        let mut count = 0;
        l.AEGP_GetCompNumLayers.unwrap()(comp, &mut count);
        for value in [0, 10, 20, 27, 40] {
            let then = ae::A_Time { value, scale: 25 };
            let seconds = f64::from(value) / 25.0;
            let when = if (seconds - now).abs() < 1e-3 { " now" } else { "" };
            for i in 0..count {
                let mut layer: ae::AEGP_LayerH = std::ptr::null_mut();
                l.AEGP_GetCompLayerByIndex.unwrap()(comp, i, &mut layer);
                let mut x: ae::A_Matrix4 = zeroed();
                let err = l.AEGP_GetLayerToWorldXform.unwrap()(layer, &then, &mut x);
                let at = format!("layer {i} at {value}/25{when}");
                m.note("places.AEGP_GetLayerToWorldXform", &at, err, super::aegp::matrix(&x));
            }
            let mut camera: ae::AEGP_LayerH = std::ptr::null_mut();
            let err = pf.AEGP_GetEffectCamera.unwrap()(m.i.effect_ref, &then, &mut camera);
            let mut index = -1;
            if !camera.is_null() {
                l.AEGP_GetLayerIndex.unwrap()(camera, &mut index);
            }
            let at = format!("at {value}/25{when}");
            m.note("places.AEGP_GetEffectCamera", &at, err, index);
            if let Some(f) = pf.AEGP_GetEffectCameraMatrix {
                let (mut x, mut distance, mut w, mut h): (ae::A_Matrix4, f64, i16, i16) = zeroed();
                let err = f(m.i.effect_ref, &then, &mut x, &mut distance, &mut w, &mut h);
                let said = format!("{} | {distance:.4} {w} {h}", super::aegp::matrix(&x));
                m.note("places.AEGP_GetEffectCameraMatrix", &at, err, said);
            }
        }
    }
}
