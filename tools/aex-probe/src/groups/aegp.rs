//! What the AEGP suites say of the project: every getter for the effect's comp
//! and each of its layers, their streams and trees of streams, masks, effects and
//! source items.

use std::ffi::c_void;
use std::mem::zeroed;
use std::sync::atomic::{AtomicI32, Ordering};

use after_effects_sys as ae;

use crate::Moment;
use crate::moment::null;

/// Our plug-in ID, once registered.
pub static ID: AtomicI32 = AtomicI32::new(0);

/// The suites asked, at their newest versions.
pub struct Suites {
    pub layer: &'static ae::AEGP_LayerSuite9,
    pub comp: &'static ae::AEGP_CompSuite12,
    pub pf: &'static ae::AEGP_PFInterfaceSuite1,
    pub stream: &'static ae::AEGP_StreamSuite6,
    pub dynamic: &'static ae::AEGP_DynamicStreamSuite4,
    pub item: &'static ae::AEGP_ItemSuite9,
    pub effect: &'static ae::AEGP_EffectSuite5,
    pub mask: &'static ae::AEGP_MaskSuite6,
    pub outline: &'static ae::AEGP_MaskOutlineSuite3,
    pub camera: &'static ae::AEGP_CameraSuite2,
    pub memory: &'static ae::AEGP_MemorySuite1,
    pub keyframe: Option<&'static ae::AEGP_KeyframeSuite5>,
    pub id: i32,
}

impl Suites {
    pub fn of(m: &Moment<'_>) -> Result<Self, String> {
        fn get<T>(m: &Moment<'_>, name: &[u8], version: u32) -> Result<&'static T, String> {
            let said = m.suite(name, version.into());
            said.map_err(|e| format!("{} v{version}: {e}", String::from_utf8_lossy(name)))
        }
        Ok(Self {
            layer: get(m, ae::kAEGPLayerSuite, ae::kAEGPLayerSuiteVersion9)?,
            comp: get(m, ae::kAEGPCompSuite, ae::kAEGPCompSuiteVersion12)?,
            pf: get(
                m,
                ae::kAEGPPFInterfaceSuite,
                ae::kAEGPPFInterfaceSuiteVersion1,
            )?,
            stream: get(m, ae::kAEGPStreamSuite, ae::kAEGPStreamSuiteVersion6)?,
            dynamic: get(
                m,
                ae::kAEGPDynamicStreamSuite,
                ae::kAEGPDynamicStreamSuiteVersion4,
            )?,
            item: get(m, ae::kAEGPItemSuite, ae::kAEGPItemSuiteVersion9)?,
            effect: get(m, ae::kAEGPEffectSuite, ae::kAEGPEffectSuiteVersion5)?,
            mask: get(m, ae::kAEGPMaskSuite, ae::kAEGPMaskSuiteVersion6)?,
            outline: get(
                m,
                ae::kAEGPMaskOutlineSuite,
                ae::kAEGPMaskOutlineSuiteVersion3,
            )?,
            camera: get(m, ae::kAEGPCameraSuite, ae::kAEGPCameraSuiteVersion2)?,
            memory: get(m, ae::kAEGPMemorySuite, ae::kAEGPMemorySuiteVersion1)?,
            keyframe: get(m, ae::kAEGPKeyframeSuite, ae::kAEGPKeyframeSuiteVersion5).ok(),
            id: ID.load(Ordering::Relaxed),
        })
    }

    /// The UTF-16 text of a memory handle, which goes.
    unsafe fn text(&self, handle: ae::AEGP_MemHandle) -> String {
        if handle.is_null() {
            return "null".into();
        }
        // SAFETY: a handle the host just made for us.
        unsafe {
            let (mut at, mut size) = (std::ptr::null_mut::<c_void>(), 0);
            self.memory.AEGP_LockMemHandle.unwrap()(handle, &mut at);
            self.memory.AEGP_GetMemHandleSize.unwrap()(handle, &mut size);
            let units = std::slice::from_raw_parts(at.cast::<u16>(), size as usize / 2);
            let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..end]);
            self.memory.AEGP_UnlockMemHandle.unwrap()(handle);
            self.memory.AEGP_FreeMemHandle.unwrap()(handle);
            format!("'{text}' in {size} bytes")
        }
    }
}

pub fn time(t: &ae::A_Time) -> String {
    format!("{}/{}", t.value, t.scale)
}

pub fn matrix(x: &ae::A_Matrix4) -> String {
    let row = |r: &[f64; 4]| r.map(|v| format!("{v:.4}")).join(" ");
    x.mat.iter().map(row).collect::<Vec<_>>().join(", ")
}

pub fn numbers(v: &[f64]) -> String {
    v.iter()
        .map(|v| format!("{v:.4}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether this is a scene with a 3D layer: AE does not always come back from
/// `AEGP_GetLayerMaskedBounds` there.
pub fn deep(m: &Moment<'_>) -> bool {
    matches!(m.case, Some(7 | 100..=103 | 116 | 121))
}

/// Calls `$suite.$f(args…, &mut value)`, notes it, gives the value.
macro_rules! get {
    ($m:ident, $names:literal, $at:expr, $s:expr, $f:ident($($arg:expr),*), $ty:ty, $show:expr) => {{
        let mut v: $ty = zeroed();
        match $s.$f {
            Some(f) => {
                crate::log::at(&format!("{}.{} {} {}", $names, stringify!($f), $at, $m.condition()));
                let err = f($($arg,)* &mut v);
                #[allow(clippy::redundant_closure_call)]
                let shown = if err == 0 { ($show)(&v).to_string() } else { String::new() };
                $m.note(concat!($names, ".", stringify!($f)), $at, err, shown);
            }
            None => $m.note(concat!($names, ".", stringify!($f)), $at, "null", ""),
        }
        v
    }};
}
pub(super) use get;

const BAE: &[u8] = b"BAE Probe\0";

pub fn ask(m: &mut Moment<'_>) {
    if m.is(ae::PF_Cmd_GLOBAL_SETUP as u32) && ID.load(Ordering::Relaxed) == 0 {
        let utility = m.suite::<ae::AEGP_UtilitySuite6>(
            ae::kAEGPUtilitySuite,
            ae::kAEGPUtilitySuiteVersion6.into(),
        );
        if let Ok(u) = utility {
            // SAFETY: plain values and a NUL-terminated name.
            unsafe {
                let mut id = 0;
                let register = u.AEGP_RegisterWithAEGP.unwrap();
                let err = register(std::ptr::null_mut(), BAE.as_ptr().cast(), &mut id);
                m.note("AEGP Utility Suite.AEGP_RegisterWithAEGP", "", err, id != 0);
                ID.store(id, Ordering::Relaxed);
                let (mut major, mut minor) = (0, 0);
                let err = u.AEGP_GetDriverPluginInitFuncVersion.unwrap()(&mut major, &mut minor);
                m.note(
                    "AEGP Utility Suite.AEGP_GetDriverPluginInitFuncVersion",
                    "",
                    err,
                    format!("{major}.{minor}"),
                );
                let err = u.AEGP_GetDriverImplementationVersion.unwrap()(&mut major, &mut minor);
                m.note(
                    "AEGP Utility Suite.AEGP_GetDriverImplementationVersion",
                    "",
                    err,
                    format!("{major}.{minor}"),
                );
            }
        }
    }
    let draws = m.renders() || m.is(ae::PF_Cmd_SMART_PRE_RENDER as u32);
    if !draws {
        return;
    }
    let s = match Suites::of(m) {
        Ok(s) => s,
        Err(e) => return m.note("AEGP suites", "", "missing", e),
    };
    // SAFETY: the suites' functions with handles they gave.
    unsafe { project(m, &s) }
}

unsafe fn project(m: &Moment<'_>, s: &Suites) {
    let effect = m.i.effect_ref;
    // SAFETY: as the caller's.
    unsafe {
        let own = get!(
            m,
            "AEGP PF Interface Suite",
            "",
            s.pf,
            AEGP_GetEffectLayer(effect),
            ae::AEGP_LayerH,
            |v: &ae::AEGP_LayerH| null(*v)
        );
        let now = get!(
            m,
            "AEGP PF Interface Suite",
            "now",
            s.pf,
            AEGP_ConvertEffectToCompTime(effect, m.i.current_time, m.i.time_scale),
            ae::A_Time,
            time
        );
        get!(
            m,
            "AEGP PF Interface Suite",
            "0/1",
            s.pf,
            AEGP_ConvertEffectToCompTime(effect, 0, 1),
            ae::A_Time,
            time
        );
        let camera = get!(
            m,
            "AEGP PF Interface Suite",
            "",
            s.pf,
            AEGP_GetEffectCamera(effect, &now),
            ae::AEGP_LayerH,
            |v: &ae::AEGP_LayerH| null(*v)
        );
        if let Some(f) = s.pf.AEGP_GetEffectCameraMatrix {
            let (mut x, mut distance, mut w, mut h): (ae::A_Matrix4, f64, i16, i16) = zeroed();
            let err = f(effect, &now, &mut x, &mut distance, &mut w, &mut h);
            m.note(
                "AEGP PF Interface Suite.AEGP_GetEffectCameraMatrix",
                "",
                err,
                format!("{} | {distance:.4} {w} {h}", matrix(&x)),
            );
        }
        if own.is_null() {
            return;
        }
        let comp = get!(
            m,
            "AEGP Layer Suite",
            "own",
            s.layer,
            AEGP_GetLayerParentComp(own),
            ae::AEGP_CompH,
            |v: &ae::AEGP_CompH| null(*v)
        );
        self::comp(m, s, comp, &now);
        let count = get!(
            m,
            "AEGP Layer Suite",
            "",
            s.layer,
            AEGP_GetCompNumLayers(comp),
            i32,
            |v: &i32| *v
        );
        for index in -1..=count {
            let at = format!("layer {index}");
            let layer = get!(
                m,
                "AEGP Layer Suite",
                &at,
                s.layer,
                AEGP_GetCompLayerByIndex(comp, index),
                ae::AEGP_LayerH,
                |v: &ae::AEGP_LayerH| null(*v)
            );
            if (0..count).contains(&index) && !layer.is_null() {
                self::layer(m, s, comp, layer, &at, &now);
            }
        }
        if !camera.is_null() {
            get!(
                m,
                "AEGP Camera Suite",
                "effect camera",
                s.camera,
                AEGP_GetCameraType(camera),
                ae::AEGP_CameraType,
                |v: &ae::AEGP_CameraType| *v
            );
        }
        get!(
            m,
            "AEGP Camera Suite",
            "",
            s.camera,
            AEGP_GetDefaultCameraDistanceToImagePlane(comp),
            f64,
            |v: &f64| format!("{v:.4}")
        );
        // The whole trees once a scene: at 8 bits, or without SmartFX.
        if m.renders() && m.depth.is_none_or(|d| d == 8) {
            for index in 0..count {
                let mut layer = std::ptr::null_mut();
                s.layer.AEGP_GetCompLayerByIndex.unwrap()(comp, index, &mut layer);
                let root = get!(
                    m,
                    "AEGP Dynamic Stream Suite",
                    &format!("layer {index}"),
                    s.dynamic,
                    AEGP_GetNewStreamRefForLayer(s.id, layer),
                    ae::AEGP_StreamRefH,
                    |v: &ae::AEGP_StreamRefH| null(*v)
                );
                if !root.is_null() {
                    tree(m, s, root, &format!("layer {index} tree"), 0, &now);
                    s.stream.AEGP_DisposeStream.unwrap()(root);
                }
            }
        }
    }
}

unsafe fn comp(m: &Moment<'_>, s: &Suites, comp: ae::AEGP_CompH, now: &ae::A_Time) {
    let c = "AEGP Comp Suite";
    let _ = c;
    // SAFETY: as the caller's.
    unsafe {
        let item = get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetItemFromComp(comp),
            ae::AEGP_ItemH,
            |v: &ae::AEGP_ItemH| null(*v)
        );
        self::item(m, s, item, "comp");
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompDownsampleFactor(comp),
            ae::AEGP_DownsampleFactor,
            |v: &ae::AEGP_DownsampleFactor| format!("{} {}", v.xS, v.yS)
        );
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompBGColor(comp),
            ae::AEGP_ColorVal,
            |v: &ae::AEGP_ColorVal| numbers(&[v.alphaF, v.redF, v.greenF, v.blueF])
        );
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompFlags(comp),
            ae::AEGP_CompFlags,
            |v: &ae::AEGP_CompFlags| format!("{v:#x}")
        );
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompFramerate(comp),
            f64,
            |v: &f64| format!("{v:.4}")
        );
        if let Some(f) = s.comp.AEGP_GetCompShutterAnglePhase {
            let (mut a, mut p): (ae::A_Ratio, ae::A_Ratio) = zeroed();
            let err = f(comp, &mut a, &mut p);
            m.note(
                "AEGP Comp Suite.AEGP_GetCompShutterAnglePhase",
                "",
                err,
                format!("{}/{} {}/{}", a.num, a.den, p.num, p.den),
            );
        }
        if let Some(f) = s.comp.AEGP_GetCompShutterFrameRange {
            let (mut a, mut b): (ae::A_Time, ae::A_Time) = zeroed();
            let err = f(comp, now, &mut a, &mut b);
            m.note(
                "AEGP Comp Suite.AEGP_GetCompShutterFrameRange",
                "",
                err,
                format!("{} {}", time(&a), time(&b)),
            );
        }
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompSuggestedMotionBlurSamples(comp),
            i32,
            |v: &i32| *v
        );
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompMotionBlurAdaptiveSampleLimit(comp),
            i32,
            |v: &i32| *v
        );
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompWorkAreaStart(comp),
            ae::A_Time,
            time
        );
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompWorkAreaDuration(comp),
            ae::A_Time,
            time
        );
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompDisplayStartTime(comp),
            ae::A_Time,
            time
        );
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompFrameDuration(comp),
            ae::A_Time,
            time
        );
        get!(
            m,
            "AEGP Comp Suite",
            "",
            s.comp,
            AEGP_GetCompDisplayDropFrame(comp),
            u8,
            |v: &u8| *v
        );
    }
}

unsafe fn item(m: &Moment<'_>, s: &Suites, item: ae::AEGP_ItemH, at: &str) {
    if item.is_null() {
        return;
    }
    // SAFETY: as the caller's.
    unsafe {
        get!(
            m,
            "AEGP Item Suite",
            at,
            s.item,
            AEGP_GetItemType(item),
            ae::AEGP_ItemType,
            |v: &ae::AEGP_ItemType| *v
        );
        get!(
            m,
            "AEGP Item Suite",
            at,
            s.item,
            AEGP_GetItemName(s.id, item),
            ae::AEGP_MemHandle,
            |v: &ae::AEGP_MemHandle| s.text(*v)
        );
        get!(
            m,
            "AEGP Item Suite",
            at,
            s.item,
            AEGP_GetItemID(item),
            i32,
            |v: &i32| *v > 0
        );
        get!(
            m,
            "AEGP Item Suite",
            at,
            s.item,
            AEGP_GetItemFlags(item),
            ae::AEGP_ItemFlags,
            |v: &ae::AEGP_ItemFlags| format!("{v:#x}")
        );
        let folder = get!(
            m,
            "AEGP Item Suite",
            at,
            s.item,
            AEGP_GetItemParentFolder(item),
            ae::AEGP_ItemH,
            |v: &ae::AEGP_ItemH| null(*v)
        );
        // What the root folder is.
        if at == "comp" && !folder.is_null() {
            let at = "root folder";
            get!(
                m,
                "AEGP Item Suite",
                at,
                s.item,
                AEGP_GetItemType(folder),
                ae::AEGP_ItemType,
                |v: &ae::AEGP_ItemType| *v as i32
            );
            get!(
                m,
                "AEGP Item Suite",
                at,
                s.item,
                AEGP_GetItemID(folder),
                ae::A_long,
                |v: &ae::A_long| *v
            );
            get!(
                m,
                "AEGP Item Suite",
                at,
                s.item,
                AEGP_GetItemLabel(folder),
                ae::AEGP_LabelID,
                |v: &ae::AEGP_LabelID| *v as i32
            );
            get!(
                m,
                "AEGP Item Suite",
                at,
                s.item,
                AEGP_GetItemFlags(folder),
                ae::AEGP_ItemFlags,
                |v: &ae::AEGP_ItemFlags| format!("{:#x}", *v as u32)
            );
            get!(
                m,
                "AEGP Item Suite",
                at,
                s.item,
                AEGP_GetItemParentFolder(folder),
                ae::AEGP_ItemH,
                |v: &ae::AEGP_ItemH| null(*v)
            );
            get!(
                m,
                "AEGP Item Suite",
                at,
                s.item,
                AEGP_GetItemName(s.id, folder),
                ae::AEGP_MemHandle,
                |v: &ae::AEGP_MemHandle| s.text(*v)
            );
            let (mut w, mut h) = (7, 7);
            let err = s.item.AEGP_GetItemDimensions.unwrap()(folder, &mut w, &mut h);
            m.note(
                "AEGP Item Suite.AEGP_GetItemDimensions",
                at,
                err,
                format!("{w}x{h}"),
            );
        }
        get!(
            m,
            "AEGP Item Suite",
            at,
            s.item,
            AEGP_GetItemDuration(item),
            ae::A_Time,
            time
        );
        get!(
            m,
            "AEGP Item Suite",
            at,
            s.item,
            AEGP_GetItemPixelAspectRatio(item),
            ae::A_Ratio,
            |v: &ae::A_Ratio| format!("{}/{}", v.num, v.den)
        );
        get!(
            m,
            "AEGP Item Suite",
            at,
            s.item,
            AEGP_GetItemComment(item),
            ae::AEGP_MemHandle,
            |v: &ae::AEGP_MemHandle| s.text(*v)
        );
        get!(
            m,
            "AEGP Item Suite",
            at,
            s.item,
            AEGP_GetItemLabel(item),
            ae::AEGP_LabelID,
            |v: &ae::AEGP_LabelID| *v
        );
        let (mut w, mut h) = (0, 0);
        let err = s.item.AEGP_GetItemDimensions.unwrap()(item, &mut w, &mut h);
        m.note(
            "AEGP Item Suite.AEGP_GetItemDimensions",
            at,
            err,
            format!("{w} {h}"),
        );
    }
}

unsafe fn layer(
    m: &Moment<'_>,
    s: &Suites,
    comp: ae::AEGP_CompH,
    l: ae::AEGP_LayerH,
    at: &str,
    now: &ae::A_Time,
) {
    let flag = |v: &u8| *v;
    // SAFETY: as the caller's.
    unsafe {
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerIndex(l),
            i32,
            |v: &i32| *v
        );
        let source = get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerSourceItem(l),
            ae::AEGP_ItemH,
            |v: &ae::AEGP_ItemH| null(*v)
        );
        item(m, s, source, &format!("{at} source"));
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerSourceItemID(l),
            i32,
            |v: &i32| (*v).signum()
        );
        let (mut name, mut source_name) = (std::ptr::null_mut(), std::ptr::null_mut());
        let err = s.layer.AEGP_GetLayerName.unwrap()(s.id, l, &mut name, &mut source_name);
        m.note(
            "AEGP Layer Suite.AEGP_GetLayerName",
            at,
            err,
            format!("{} {}", s.text(name), s.text(source_name)),
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerQuality(l),
            ae::AEGP_LayerQuality,
            |v: &ae::AEGP_LayerQuality| *v
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerFlags(l),
            ae::AEGP_LayerFlags,
            |v: &ae::AEGP_LayerFlags| format!("{v:#x}")
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_IsLayerVideoReallyOn(l),
            u8,
            flag
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_IsLayerAudioReallyOn(l),
            u8,
            flag
        );
        for (mode, how) in [(0, "layer time"), (1, "comp time")] {
            let at = format!("{at} {how}");
            get!(
                m,
                "AEGP Layer Suite",
                &at,
                s.layer,
                AEGP_GetLayerInPoint(l, mode),
                ae::A_Time,
                time
            );
            get!(
                m,
                "AEGP Layer Suite",
                &at,
                s.layer,
                AEGP_GetLayerDuration(l, mode),
                ae::A_Time,
                time
            );
            get!(
                m,
                "AEGP Layer Suite",
                &at,
                s.layer,
                AEGP_IsVideoActive(l, mode, now),
                u8,
                flag
            );
            // (AE does not come back from it for the 3D layer, now and then.)
            if m.renders() && !deep(m) {
                get!(
                    m,
                    "AEGP Layer Suite",
                    &at,
                    s.layer,
                    AEGP_GetLayerMaskedBounds(l, mode, now),
                    ae::A_FloatRect,
                    |r: &ae::A_FloatRect| numbers(&[r.left, r.top, r.right, r.bottom])
                );
            }
        }
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerOffset(l),
            ae::A_Time,
            time
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerStretch(l),
            ae::A_Ratio,
            |v: &ae::A_Ratio| format!("{}/{}", v.num, v.den)
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerTransferMode(l),
            ae::AEGP_LayerTransferMode,
            |v: &ae::AEGP_LayerTransferMode| format!("{} {} {}", v.mode, v.flags, v.track_matte)
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerObjectType(l),
            ae::AEGP_ObjectType,
            |v: &ae::AEGP_ObjectType| *v
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_IsLayer3D(l),
            u8,
            flag
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_IsLayer2D(l),
            u8,
            flag
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_IsLayerUsedAsTrackMatte(l, 0),
            u8,
            flag
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_DoesLayerHaveTrackMatte(l),
            u8,
            flag
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_ConvertCompToLayerTime(l, now),
            ae::A_Time,
            time
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_ConvertLayerToCompTime(l, now),
            ae::A_Time,
            time
        );
        let id = get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerID(l),
            i32,
            |v: &i32| *v > 0
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerFromLayerID(comp, id),
            ae::AEGP_LayerH,
            |v: &ae::AEGP_LayerH| if *v == l { "the layer" } else { "another" }
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerToWorldXform(l, now),
            ae::A_Matrix4,
            matrix
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerToWorldXformFromView(l, now, now),
            ae::A_Matrix4,
            matrix
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerParent(l),
            ae::AEGP_LayerH,
            |v: &ae::AEGP_LayerH| null(*v)
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerLabel(l),
            ae::AEGP_LabelID,
            |v: &ae::AEGP_LabelID| *v
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetLayerSamplingQuality(l),
            ae::AEGP_LayerSamplingQuality,
            |v: &ae::AEGP_LayerSamplingQuality| *v
        );
        get!(
            m,
            "AEGP Layer Suite",
            at,
            s.layer,
            AEGP_GetTrackMatteLayer(l),
            ae::AEGP_LayerH,
            |v: &ae::AEGP_LayerH| null(*v)
        );
        for which in 0..ae::AEGP_LayerStream_NUMTYPES as i32 {
            let at = format!("{at} stream {which}");
            let legal = get!(
                m,
                "AEGP Stream Suite",
                &at,
                s.stream,
                AEGP_IsStreamLegal(l, which),
                u8,
                flag
            );
            if legal == 0 {
                continue;
            }
            for before in [0, 1] {
                let (mut value, mut kind): (ae::AEGP_StreamVal2, i32) = zeroed();
                let err = s.stream.AEGP_GetLayerStreamValue.unwrap()(
                    l, which, 1, now, before, &mut value, &mut kind,
                );
                let shown = if err == 0 {
                    show(&value, kind)
                } else {
                    String::new()
                };
                m.note(
                    "AEGP Stream Suite.AEGP_GetLayerStreamValue",
                    &format!("{at} pre-expression {before}"),
                    err,
                    shown,
                );
            }
        }
        masks(m, s, l, at);
        effects(m, s, l, at);
    }
}

unsafe fn masks(m: &Moment<'_>, s: &Suites, l: ae::AEGP_LayerH, at: &str) {
    // SAFETY: as the caller's.
    unsafe {
        let count = get!(
            m,
            "AEGP Layer Mask Suite",
            at,
            s.mask,
            AEGP_GetLayerNumMasks(l),
            i32,
            |v: &i32| *v
        );
        for i in 0..count {
            let at = format!("{at} mask {i}");
            let mask = get!(
                m,
                "AEGP Layer Mask Suite",
                &at,
                s.mask,
                AEGP_GetLayerMaskByIndex(l, i),
                ae::AEGP_MaskRefH,
                |v: &ae::AEGP_MaskRefH| null(*v)
            );
            if mask.is_null() {
                continue;
            }
            get!(
                m,
                "AEGP Layer Mask Suite",
                &at,
                s.mask,
                AEGP_GetMaskInvert(mask),
                u8,
                |v: &u8| *v
            );
            get!(
                m,
                "AEGP Layer Mask Suite",
                &at,
                s.mask,
                AEGP_GetMaskMode(mask),
                ae::PF_MaskMode,
                |v: &ae::PF_MaskMode| *v
            );
            get!(
                m,
                "AEGP Layer Mask Suite",
                &at,
                s.mask,
                AEGP_GetMaskMotionBlurState(mask),
                ae::AEGP_MaskMBlur,
                |v: &ae::AEGP_MaskMBlur| *v
            );
            get!(
                m,
                "AEGP Layer Mask Suite",
                &at,
                s.mask,
                AEGP_GetMaskFeatherFalloff(mask),
                ae::AEGP_MaskFeatherFalloff,
                |v: &ae::AEGP_MaskFeatherFalloff| *v
            );
            get!(
                m,
                "AEGP Layer Mask Suite",
                &at,
                s.mask,
                AEGP_GetMaskID(mask),
                ae::AEGP_MaskIDVal,
                |v: &ae::AEGP_MaskIDVal| *v > 0
            );
            get!(
                m,
                "AEGP Layer Mask Suite",
                &at,
                s.mask,
                AEGP_GetMaskColor(mask),
                ae::AEGP_ColorVal,
                |v: &ae::AEGP_ColorVal| numbers(&[v.alphaF, v.redF, v.greenF, v.blueF])
            );
            get!(
                m,
                "AEGP Layer Mask Suite",
                &at,
                s.mask,
                AEGP_GetMaskLockState(mask),
                u8,
                |v: &u8| *v
            );
            get!(
                m,
                "AEGP Layer Mask Suite",
                &at,
                s.mask,
                AEGP_GetMaskIsRotoBezier(mask),
                u8,
                |v: &u8| *v
            );
            s.mask.AEGP_DisposeMask.unwrap()(mask);
        }
    }
}

unsafe fn effects(m: &Moment<'_>, s: &Suites, l: ae::AEGP_LayerH, at: &str) {
    // SAFETY: as the caller's.
    unsafe {
        let count = get!(
            m,
            "AEGP Effect Suite",
            at,
            s.effect,
            AEGP_GetLayerNumEffects(l),
            i32,
            |v: &i32| *v
        );
        for i in 0..count {
            let at = format!("{at} effect {i}");
            let effect = get!(
                m,
                "AEGP Effect Suite",
                &at,
                s.effect,
                AEGP_GetLayerEffectByIndex(s.id, l, i),
                ae::AEGP_EffectRefH,
                |v: &ae::AEGP_EffectRefH| null(*v)
            );
            if effect.is_null() {
                continue;
            }
            get!(
                m,
                "AEGP Effect Suite",
                &at,
                s.effect,
                AEGP_GetEffectFlags(effect),
                ae::AEGP_EffectFlags,
                |v: &ae::AEGP_EffectFlags| format!("{v:#x}")
            );
            let key = get!(
                m,
                "AEGP Effect Suite",
                &at,
                s.effect,
                AEGP_GetInstalledKeyFromLayerEffect(effect),
                ae::AEGP_InstalledEffectKey,
                |v: &ae::AEGP_InstalledEffectKey| *v != 0
            );
            let mut name = [0; 64];
            let shown = |name: &[ae::A_char; 64]| {
                name.iter()
                    .take_while(|c| **c != 0)
                    .map(|c| char::from(*c as u8))
                    .collect::<String>()
            };
            let err = s.effect.AEGP_GetEffectMatchName.unwrap()(key, name.as_mut_ptr());
            m.note(
                "AEGP Effect Suite.AEGP_GetEffectMatchName",
                &at,
                err,
                shown(&name),
            );
            let err = s.effect.AEGP_GetEffectName.unwrap()(key, name.as_mut_ptr());
            m.note(
                "AEGP Effect Suite.AEGP_GetEffectName",
                &at,
                err,
                shown(&name),
            );
            let err = s.effect.AEGP_GetEffectCategory.unwrap()(key, name.as_mut_ptr());
            m.note(
                "AEGP Effect Suite.AEGP_GetEffectCategory",
                &at,
                err,
                shown(&name),
            );
            let count = get!(
                m,
                "AEGP Stream Suite",
                &at,
                s.stream,
                AEGP_GetEffectNumParamStreams(effect),
                i32,
                |v: &i32| *v
            );
            for p in 0..count.min(12) {
                let at = format!("{at} parameter {p}");
                let stream = get!(
                    m,
                    "AEGP Stream Suite",
                    &at,
                    s.stream,
                    AEGP_GetNewEffectStreamByIndex(s.id, effect, p),
                    ae::AEGP_StreamRefH,
                    |v: &ae::AEGP_StreamRefH| null(*v)
                );
                if !stream.is_null() {
                    self::stream(m, s, stream, &at);
                    s.stream.AEGP_DisposeStream.unwrap()(stream);
                }
            }
            s.effect.AEGP_DisposeEffect.unwrap()(effect);
        }
    }
}

/// What a stream says of itself, and its value at the start and at a second.
unsafe fn stream(m: &Moment<'_>, s: &Suites, x: ae::AEGP_StreamRefH, at: &str) {
    // SAFETY: as the caller's.
    unsafe {
        let name = |english| {
            let mut handle = std::ptr::null_mut();
            let err = s.stream.AEGP_GetStreamName.unwrap()(s.id, x, english, &mut handle);
            (
                err,
                if err == 0 {
                    s.text(handle)
                } else {
                    String::new()
                },
            )
        };
        let (err, english) = name(1);
        m.note(
            "AEGP Stream Suite.AEGP_GetStreamName",
            &format!("{at} English"),
            err,
            english,
        );
        get!(
            m,
            "AEGP Stream Suite",
            at,
            s.stream,
            AEGP_CanVaryOverTime(x),
            u8,
            |v: &u8| *v
        );
        get!(
            m,
            "AEGP Stream Suite",
            at,
            s.stream,
            AEGP_IsStreamTimevarying(x),
            u8,
            |v: &u8| *v
        );
        get!(
            m,
            "AEGP Stream Suite",
            at,
            s.stream,
            AEGP_GetValidInterpolations(x),
            ae::AEGP_KeyInterpolationMask,
            |v: &ae::AEGP_KeyInterpolationMask| format!("{v:#x}")
        );
        let kind = get!(
            m,
            "AEGP Stream Suite",
            at,
            s.stream,
            AEGP_GetStreamType(x),
            i32,
            |v: &i32| *v
        );
        let mut units = [0 as ae::A_char; 64];
        let err = s.stream.AEGP_GetStreamUnitsText.unwrap()(x, 1, units.as_mut_ptr());
        let units: String = units
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| char::from(*c as u8))
            .collect();
        m.note("AEGP Stream Suite.AEGP_GetStreamUnitsText", at, err, units);
        let (mut flags, mut min, mut max) = (0, 0.0, 0.0);
        let err = s.stream.AEGP_GetStreamProperties.unwrap()(x, &mut flags, &mut min, &mut max);
        let shown = if err == 0 {
            format!("{flags:#x} {min} {max}")
        } else {
            String::new()
        };
        m.note("AEGP Stream Suite.AEGP_GetStreamProperties", at, err, shown);
        if kind != ae::AEGP_StreamType_NO_DATA as i32 {
            for t in [0, 1] {
                let when = ae::A_Time { value: t, scale: 1 };
                let mut value: ae::AEGP_StreamValue2 = zeroed();
                let err =
                    s.stream.AEGP_GetNewStreamValue.unwrap()(s.id, x, 0, &when, 0, &mut value);
                let shown = if err == 0 {
                    show(&value.val, kind)
                } else {
                    String::new()
                };
                m.note(
                    "AEGP Stream Suite.AEGP_GetNewStreamValue",
                    &format!("{at} at {t}"),
                    err,
                    shown,
                );
                if err == 0 {
                    s.stream.AEGP_DisposeStreamValue.unwrap()(&mut value);
                }
            }
        }
        if let Some(k) = s.keyframe {
            let count = get!(
                m,
                "AEGP Keyframe Suite",
                at,
                k,
                AEGP_GetStreamNumKFs(x),
                i32,
                |v: &i32| *v
            );
            for i in 0..count.min(3) {
                get!(
                    m,
                    "AEGP Keyframe Suite",
                    &format!("{at} key {i}"),
                    k,
                    AEGP_GetKeyframeTime(x, i, 1),
                    ae::A_Time,
                    time
                );
            }
        }
    }
}

fn show(v: &ae::AEGP_StreamVal2, kind: i32) -> String {
    // SAFETY: the union's member of that kind.
    unsafe {
        match kind as u32 {
            k if k == ae::AEGP_StreamType_ThreeD_SPATIAL as u32
                || k == ae::AEGP_StreamType_ThreeD as u32 =>
            {
                format!(
                    "{kind}: {}",
                    numbers(&[v.three_d.x, v.three_d.y, v.three_d.z])
                )
            }
            k if k == ae::AEGP_StreamType_TwoD_SPATIAL as u32
                || k == ae::AEGP_StreamType_TwoD as u32 =>
            {
                format!("{kind}: {}", numbers(&[v.two_d.x, v.two_d.y]))
            }
            k if k == ae::AEGP_StreamType_OneD as u32 => format!("{kind}: {}", numbers(&[v.one_d])),
            k if k == ae::AEGP_StreamType_COLOR as u32 => format!(
                "{kind}: {}",
                numbers(&[v.color.alphaF, v.color.redF, v.color.greenF, v.color.blueF])
            ),
            k if k == ae::AEGP_StreamType_LAYER_ID as u32 => {
                format!("{kind}: {}", v.layer_id.signum())
            }
            k if k == ae::AEGP_StreamType_MASK_ID as u32 => {
                format!("{kind}: {}", v.mask_id.signum())
            }
            _ => format!("{kind}: {}", null(v.markerP)),
        }
    }
}

/// A stream group and what is in it, by index.
unsafe fn tree(
    m: &Moment<'_>,
    s: &Suites,
    x: ae::AEGP_StreamRefH,
    at: &str,
    depth: usize,
    now: &ae::A_Time,
) {
    // SAFETY: as the caller's.
    unsafe {
        let mut name = [0 as ae::A_char; 64];
        let err = s.dynamic.AEGP_GetMatchName.unwrap()(x, name.as_mut_ptr());
        let name: String = name
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| char::from(*c as u8))
            .collect();
        m.note(
            "AEGP Dynamic Stream Suite.AEGP_GetMatchName",
            at,
            err,
            &name,
        );
        let grouping = get!(
            m,
            "AEGP Dynamic Stream Suite",
            at,
            s.dynamic,
            AEGP_GetStreamGroupingType(x),
            i32,
            |v: &i32| *v
        );
        get!(
            m,
            "AEGP Dynamic Stream Suite",
            at,
            s.dynamic,
            AEGP_GetDynamicStreamFlags(x),
            u32,
            |v: &u32| format!("{v:#x}")
        );
        get!(
            m,
            "AEGP Dynamic Stream Suite",
            at,
            s.dynamic,
            AEGP_GetStreamDepth(x),
            i32,
            |v: &i32| *v
        );
        get!(
            m,
            "AEGP Dynamic Stream Suite",
            at,
            s.dynamic,
            AEGP_GetStreamIsModified(x),
            u8,
            |v: &u8| *v
        );
        if depth > 0 {
            get!(
                m,
                "AEGP Dynamic Stream Suite",
                at,
                s.dynamic,
                AEGP_GetStreamIndexInParent(x),
                i32,
                |v: &i32| *v
            );
        }
        // 0: a value; 1, 2: groups.
        if grouping == 0 {
            stream(m, s, x, at);
            return;
        }
        let count = get!(
            m,
            "AEGP Dynamic Stream Suite",
            at,
            s.dynamic,
            AEGP_GetNumStreamsInGroup(x),
            i32,
            |v: &i32| *v
        );
        if depth == 7 {
            return;
        }
        for i in 0..count {
            let mut child = std::ptr::null_mut();
            let err = s.dynamic.AEGP_GetNewStreamRefByIndex.unwrap()(s.id, x, i, &mut child);
            m.note(
                "AEGP Dynamic Stream Suite.AEGP_GetNewStreamRefByIndex",
                &format!("{at}/{i}"),
                err,
                null(child),
            );
            if !child.is_null() {
                tree(m, s, child, &format!("{at}/{i}"), depth + 1, now);
                s.stream.AEGP_DisposeStream.unwrap()(child);
            }
        }
    }
}
