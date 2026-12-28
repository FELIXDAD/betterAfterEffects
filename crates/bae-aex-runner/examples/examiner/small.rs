//! What a plug-in asks of the application itself: the Utility, Persistent Data, App, Adv
//! Time and Color Settings suites and the older callbacks.

use std::ffi::{CStr, c_char, c_void};
use std::mem::zeroed;

use after_effects_sys as ae;

use crate::{Ask, call};

/// # Safety
/// Called in a command or the idle hook of an AE host.
pub unsafe fn ask(a: &Ask) {
    // SAFETY: as the caller says.
    unsafe {
        utility(a);
        persistent(a);
        app(a);
        time(a);
        color(a);
        if !a.i.is_null() {
            callbacks(a);
        }
    }
}

fn text(buffer: &[c_char]) -> String {
    let bytes: Vec<u8> = buffer
        .iter()
        .map(|c| *c as u8)
        .take_while(|b| *b != 0)
        .collect();
    format!("{:?}", String::from_utf8_lossy(&bytes))
}

fn color_text(c: &ae::AEGP_ColorVal) -> String {
    format!(
        "{:.4} {:.4} {:.4} {:.4}",
        c.alphaF, c.redF, c.greenF, c.blueF
    )
}

unsafe fn utility(a: &Ask) {
    const S: &str = "AEGP Utility Suite";
    // SAFETY: the host's suite; out values are locals.
    unsafe {
        let suite: Option<&ae::AEGP_UtilitySuite6> =
            a.suite(ae::kAEGPUtilitySuite, ae::kAEGPUtilitySuiteVersion6 as u32);
        let Some(u) = suite else { return };
        // The last error, before and after one.
        let last = |about: &str, size: usize| {
            let (mut said, mut number) = ([0x2a as c_char; 256], 77);
            let e = call!(
                u,
                AEGP_GetLastErrorMessage(size as _, said.as_mut_ptr(), &mut number)
            );
            a.note(
                S,
                &format!("AEGP_GetLastErrorMessage {about}"),
                e,
                format!("{number} {}", text(&said)),
            );
        };
        last("at first", 256);
        let mut none = std::ptr::null_mut();
        let items: Option<&ae::AEGP_ProjSuite6> =
            a.suite(ae::kAEGPProjSuite, ae::kAEGPProjSuiteVersion6 as u32);
        // (After Effects tells the script of it that caused the command: only where that goes on.)
        if let Some(p) = items.filter(|_| a.is("USER_CHANGED_PARAM")) {
            let e = call!(p, AEGP_GetProjectByIndex(5, &mut none));
            a.note(
                "AEGP Proj Suite",
                "AEGP_GetProjectByIndex 5",
                e,
                none.is_null(),
            );
        }
        last("after an error", 256);
        last("after an error, 4 bytes", 4);
        for v in [
            0.0,
            1.0,
            -1.0,
            0.5,
            0.9091,
            10.0 / 11.0,
            1.0667,
            1.0940,
            1.2121,
            1.3333,
            1.4222,
            1.4587,
            1.5,
            1.8182,
            1.9999,
            2.0,
            2.39,
            23.976,
            29.97,
            30.0,
            59.94,
            std::f64::consts::PI,
            0.0001,
            100000.5,
        ] {
            let mut r = ae::A_Ratio { num: 7, den: 7 };
            let e = call!(u, AEGP_ConvertFpLongToHSFRatio(v, &mut r));
            a.note(
                S,
                &format!("AEGP_ConvertFpLongToHSFRatio {v}"),
                e,
                format!("{}/{}", r.num, r.den),
            );
        }
        for (num, den) in [
            (1, 1),
            (10, 11),
            (59, 54),
            (40, 33),
            (0, 1),
            (-3, 2),
            (30000, 1001),
        ] {
            let mut v = 7.0;
            let e = call!(
                u,
                AEGP_ConvertHSFRatioToFpLong(ae::A_Ratio { num, den }, &mut v)
            );
            a.note(
                S,
                &format!("AEGP_ConvertHSFRatioToFpLong {num}/{den}"),
                e,
                format!("{v:.9}"),
            );
        }
        let mut is = 9;
        let e = call!(u, AEGP_IsScriptingAvailable(&mut is));
        a.note(S, "AEGP_IsScriptingAvailable", e, is);
        is = 9;
        let e = call!(u, AEGP_HostIsActivated(&mut is));
        a.note(S, "AEGP_HostIsActivated", e, is);
        is = 9;
        let e = call!(u, AEGP_GetSuppressInteractiveUI(&mut is));
        a.note(S, "AEGP_GetSuppressInteractiveUI", e, is);
        a.note(
            S,
            "AEGP_WriteToOSConsole",
            call!(u, AEGP_WriteToOSConsole(c"examiner".as_ptr())),
            "",
        );
        let e = call!(
            u,
            AEGP_WriteToDebugLog(c"Examiner".as_ptr(), c"Asks".as_ptr(), c"it".as_ptr())
        );
        a.note(S, "AEGP_WriteToDebugLog", e, "");
        a.note(
            S,
            "AEGP_CauseIdleRoutinesToBeCalled",
            call!(u, AEGP_CauseIdleRoutinesToBeCalled()),
            "",
        );
        // The colours of the palettes, and other ones when they may be changed.
        let palettes = |about: &str| {
            let mut c: ae::AEGP_ColorVal = zeroed();
            let e = call!(u, AEGP_PaintPalGetForeColor(&mut c));
            a.note(
                S,
                &format!("AEGP_PaintPalGetForeColor {about}"),
                e,
                color_text(&c),
            );
            let mut c: ae::AEGP_ColorVal = zeroed();
            let e = call!(u, AEGP_PaintPalGetBackColor(&mut c));
            a.note(
                S,
                &format!("AEGP_PaintPalGetBackColor {about}"),
                e,
                color_text(&c),
            );
            let (mut c, mut there): (ae::AEGP_ColorVal, _) = (zeroed(), 9);
            let e = call!(u, AEGP_CharPalGetFillColor(&mut there, &mut c));
            a.note(
                S,
                &format!("AEGP_CharPalGetFillColor {about}"),
                e,
                format!("{there} {}", color_text(&c)),
            );
            let (mut c, mut there): (ae::AEGP_ColorVal, _) = (zeroed(), 9);
            let e = call!(u, AEGP_CharPalGetStrokeColor(&mut there, &mut c));
            a.note(
                S,
                &format!("AEGP_CharPalGetStrokeColor {about}"),
                e,
                format!("{there} {}", color_text(&c)),
            );
            let mut fill = 9;
            let e = call!(u, AEGP_CharPalIsFillColorUIFrontmost(&mut fill));
            a.note(
                S,
                &format!("AEGP_CharPalIsFillColorUIFrontmost {about}"),
                e,
                fill,
            );
        };
        palettes("");
        if a.may_change() {
            let other = |r, g, b| ae::AEGP_ColorVal {
                alphaF: 1.0,
                redF: r,
                greenF: g,
                blueF: b,
            };
            let c = other(0.25, 0.5, 0.75);
            a.note(
                S,
                "AEGP_PaintPalSetForeColor",
                call!(u, AEGP_PaintPalSetForeColor(&c)),
                "",
            );
            let c = other(1.0, 0.0, 0.5);
            a.note(
                S,
                "AEGP_PaintPalSetBackColor",
                call!(u, AEGP_PaintPalSetBackColor(&c)),
                "",
            );
            let c = other(0.1, 0.2, 0.3);
            a.note(
                S,
                "AEGP_CharPalSetFillColor",
                call!(u, AEGP_CharPalSetFillColor(&c)),
                "",
            );
            let c = other(0.4, 0.6, 0.8);
            a.note(
                S,
                "AEGP_CharPalSetStrokeColor",
                call!(u, AEGP_CharPalSetStrokeColor(&c)),
                "",
            );
            palettes("set");
            a.note(
                S,
                "AEGP_UpdateFontList",
                call!(u, AEGP_UpdateFontList()),
                "",
            );
        }
    }
}

unsafe fn persistent(a: &Ask) {
    const S: &str = "AEGP Persistent Data Suite";
    let (section, key) = (c"BAE Examiner".as_ptr(), c"Data".as_ptr());
    // SAFETY: the host's suites; out values are locals; handles are used as they say.
    unsafe {
        let suite: Option<&ae::AEGP_PersistentDataSuite4> = a.suite(
            ae::kAEGPPersistentDataSuite,
            ae::kAEGPPersistentDataSuiteVersion4 as u32,
        );
        let memory: Option<&ae::AEGP_MemorySuite1> = a.suite(ae::kAEGPMemorySuite, 1);
        let (Some(s), Some(memory)) = (suite, memory) else {
            return;
        };
        for kind in -1..=10 {
            let mut blob = std::ptr::null_mut();
            let e = call!(s, AEGP_GetApplicationBlob(kind, &mut blob));
            a.note(
                S,
                &format!("AEGP_GetApplicationBlob {kind}"),
                e,
                !blob.is_null(),
            );
        }
        let mut blob = std::ptr::null_mut();
        if call!(
            s,
            AEGP_GetApplicationBlob(ae::AEGP_PersistentType_MACHINE_SPECIFIC as _, &mut blob)
        ) != 0
        {
            return;
        }
        call!(s, AEGP_DeleteEntry(blob, section, key));
        let handle = |bytes: &[u8]| {
            let (mut h, mut at) = (std::ptr::null_mut(), std::ptr::null_mut());
            call!(
                memory,
                AEGP_NewMemHandle(a.id(), c"examiner".as_ptr(), bytes.len() as _, 0, &mut h)
            );
            call!(memory, AEGP_LockMemHandle(h, &mut at));
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast(), bytes.len());
            call!(memory, AEGP_UnlockMemHandle(h));
            h
        };
        let get = |about: &str, default: ae::AEGP_MemHandle| {
            let mut h = std::ptr::null_mut();
            let e = call!(
                s,
                AEGP_GetDataHandle(a.id(), blob, section, key, default, &mut h)
            );
            let said = match h.is_null() {
                true => "none".to_owned(),
                false => format!("{:?} own {}", a.bytes(h), h != default),
            };
            a.note(S, &format!("AEGP_GetDataHandle {about}"), e, said);
        };
        get("not there, no default", std::ptr::null_mut());
        let mut is = 9;
        let e = call!(s, AEGP_DoesKeyExist(blob, section, key, &mut is));
        a.note(S, "AEGP_DoesKeyExist after that", e, is);
        let default = handle(&[1, 2, 3]);
        get("not there, a default", default);
        let e = call!(s, AEGP_DoesKeyExist(blob, section, key, &mut is));
        a.note(S, "AEGP_DoesKeyExist after the default", e, is);
        call!(memory, AEGP_FreeMemHandle(default));
        let given = handle(&[9, 0, 8, 255]);
        a.note(
            S,
            "AEGP_SetDataHandle",
            call!(s, AEGP_SetDataHandle(blob, section, key, given)),
            "",
        );
        call!(memory, AEGP_FreeMemHandle(given));
        get("set", std::ptr::null_mut());
        // Read as data of another size.
        for size in [4, 2, 6] {
            let mut said = [7u8; 8];
            let e = call!(
                s,
                AEGP_GetData(
                    blob,
                    section,
                    key,
                    size,
                    std::ptr::null(),
                    said.as_mut_ptr().cast()
                )
            );
            a.note(
                S,
                &format!("AEGP_GetData of it, {size} bytes"),
                e,
                format!("{said:?}"),
            );
        }
        let (mut n, mut at) = (-7, None);
        let e = call!(s, AEGP_GetNumSections(blob, &mut n));
        a.note(S, "AEGP_GetNumSections", e, n > 0);
        let mut names = Vec::new();
        for i in 0..n {
            let mut name = [0 as c_char; 256];
            let e = call!(
                s,
                AEGP_GetSectionKeyByIndex(blob, i, 256, name.as_mut_ptr())
            );
            if e != 0 {
                a.note(S, "AEGP_GetSectionKeyByIndex of one there is", e, "");
                break;
            }
            let name = CStr::from_ptr(name.as_ptr()).to_bytes().to_vec();
            if name == b"BAE Examiner" {
                at = Some(i);
            }
            names.push(name);
        }
        a.note(
            S,
            "AEGP_GetSectionKeyByIndex",
            0,
            format!("own there {}, sorted {}", at.is_some(), names.is_sorted()),
        );
        for (i, about) in [(-1, "-1"), (n, "one too many")] {
            let mut name = [0x2a as c_char; 32];
            let e = call!(s, AEGP_GetSectionKeyByIndex(blob, i, 32, name.as_mut_ptr()));
            a.note(
                S,
                &format!("AEGP_GetSectionKeyByIndex {about}"),
                e,
                text(&name),
            );
        }
        if let Some(i) = at {
            let mut name = [0x2a as c_char; 32];
            let e = call!(s, AEGP_GetSectionKeyByIndex(blob, i, 5, name.as_mut_ptr()));
            a.note(S, "AEGP_GetSectionKeyByIndex in 5 bytes", e, text(&name));
        }
        call!(s, AEGP_DeleteEntry(blob, section, key));
        let mut folder = std::ptr::null_mut();
        let e = call!(s, AEGP_GetPrefsDirectory(&mut folder));
        // (Not whose it is.)
        let said = a.text(folder);
        let said = said.trim_matches('"').replace('\\', "/");
        let ends_open = said.ends_with('/');
        let last: Vec<&str> = said.trim_end_matches('/').rsplit('/').take(2).collect();
        a.note(
            S,
            "AEGP_GetPrefsDirectory",
            e,
            format!("{last:?} a slash at its end {ends_open}"),
        );
    }
}

unsafe fn app(a: &Ask) {
    const S: &str = "PF AE App Suite";
    // SAFETY: the host's suite; out values are locals.
    unsafe {
        let suite: Option<&ae::PFAppSuite6> =
            a.suite(ae::kPFAppSuite, ae::kPFAppSuiteVersion6 as u32);
        let Some(s) = suite else { return };
        for sheet in -1..=9 {
            let mut name: ae::PF_FontName = zeroed();
            let (mut number, mut size, mut style) = (-7, -7, -7);
            let e = call!(
                s,
                PF_GetFontStyleSheet(sheet as _, &mut name, &mut number, &mut size, &mut style)
            );
            a.note(
                S,
                &format!("PF_GetFontStyleSheet {sheet}"),
                e,
                format!("{} {number} {size} {style}", text(&name.font_nameAC)),
            );
        }
        let e = call!(
            s,
            PF_GetFontStyleSheet(
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            )
        );
        a.note(S, "PF_GetFontStyleSheet nothing asked", e, "");
        if a.may_change() {
            let point = ae::PF_Point { h: 40, v: 40 };
            for (eye, mode) in [(1, 0), (3, 1), (5, 2), (0, 0)] {
                let mut c: ae::PF_PixelFloat = zeroed();
                let e = call!(s, PF_GetColorAtGlobalPoint(&point, eye, mode as _, &mut c));
                // (What is there on the screen nobody knows.)
                a.note(
                    S,
                    &format!("PF_GetColorAtGlobalPoint {eye} {mode}"),
                    e,
                    format!("alpha {}", c.alpha),
                );
            }
            let title: Vec<u16> = "Examiner".encode_utf16().chain([0]).collect();
            for endless in [0, 1] {
                let mut dialog = std::ptr::null_mut();
                let e = call!(
                    s,
                    PF_CreateNewAppProgressDialog(
                        title.as_ptr().cast(),
                        std::ptr::null(),
                        endless,
                        &mut dialog
                    )
                );
                a.note(
                    S,
                    &format!("PF_CreateNewAppProgressDialog {endless}"),
                    e,
                    !dialog.is_null(),
                );
                if dialog.is_null() {
                    continue;
                }
                for (count, total) in [(0, 10), (5, 10), (10, 10), (11, 10)] {
                    let e = call!(s, PF_AppProgressDialogUpdate(dialog, count, total));
                    a.note(
                        S,
                        &format!("PF_AppProgressDialogUpdate {endless} {count}/{total}"),
                        e,
                        "",
                    );
                }
                a.note(
                    S,
                    &format!("PF_DisposeAppProgressDialog {endless}"),
                    call!(s, PF_DisposeAppProgressDialog(dialog)),
                    "",
                );
            }
        }
    }
}

/// Times a plug-in shows: seconds as a value of a scale.
const TIMES: [(i32, u32); 13] = [
    (0, 1),
    (1, 1),
    (-1, 1),
    (59, 1),
    (60, 1),
    (3600, 1),
    (1, 25),
    (24, 25),
    (1001, 30000),
    (59 * 1001, 30000),
    (1800 * 1001, 30000),
    (7, 3),
    (100_000, 1),
];

unsafe fn time(a: &Ask) {
    const S: &str = "PF AE Adv Time Suite";
    // SAFETY: the host's suite; out values are locals; a null world is asked about, too.
    unsafe {
        let suite: Option<&ae::PF_AdvTimeSuite4> =
            a.suite(ae::kPFAdvTimeSuite, ae::kPFAdvTimeSuiteVersion4 as u32);
        let Some(s) = suite else { return };
        for (value, scale) in TIMES {
            for lasts in [0, 1] {
                let mut said = [0x2a as c_char; 64];
                let e = call!(
                    s,
                    PF_FormatTimeActiveItem(value, scale as _, lasts, said.as_mut_ptr())
                );
                a.note(
                    S,
                    &format!("PF_FormatTimeActiveItem {value}/{scale} {lasts}"),
                    e,
                    text(&said),
                );
                if a.i.is_null() {
                    continue;
                }
                let world = std::ptr::null_mut();
                let mut said = [0x2a as c_char; 64];
                let e = call!(
                    s,
                    PF_FormatTime(a.i, world, value, scale as _, lasts, said.as_mut_ptr())
                );
                a.note(
                    S,
                    &format!("PF_FormatTime {value}/{scale} {lasts}"),
                    e,
                    text(&said),
                );
                for of_comp in [0, 1] {
                    let mut said = [0x2a as c_char; 64];
                    let e = call!(
                        s,
                        PF_FormatTimePlus(
                            a.i,
                            world,
                            value,
                            scale as _,
                            of_comp,
                            lasts,
                            said.as_mut_ptr()
                        )
                    );
                    a.note(
                        S,
                        &format!("PF_FormatTimePlus {value}/{scale} {of_comp} {lasts}"),
                        e,
                        text(&said),
                    );
                }
            }
        }
        let (mut p, mut first): (ae::PF_TimeDisplayPrefVersion3, _) = (zeroed(), -7);
        let e = call!(s, PF_GetTimeDisplayPref(&mut p, &mut first));
        a.note(S, "PF_GetTimeDisplayPref", e, format!(
            "mode {} framemax {} per foot {} starts {} nondrop {} source {} feet {} first {first}",
            p.display_mode, p.framemax, p.frames_per_foot, p.frames_start, p.nondrop30B, p.honor_source_timecodeB, p.use_feet_framesB,
        ));
        let older: Option<&ae::PF_AdvTimeSuite2> =
            a.suite(ae::kPFAdvTimeSuite, ae::kPFAdvTimeSuiteVersion2 as u32);
        if let Some(s) = older {
            let (mut p, mut first): (ae::PF_TimeDisplayPrefVersion2, _) = (zeroed(), -7);
            let e = call!(s, PF_GetTimeDisplayPref(&mut p, &mut first));
            let bytes = std::slice::from_raw_parts((&raw const p).cast::<u8>(), size_of_val(&p));
            a.note(
                S,
                "PF_GetTimeDisplayPref version 2",
                e,
                format!("{bytes:?} first {first}"),
            );
        }
        let oldest: Option<&ae::PF_AdvTimeSuite1> =
            a.suite(ae::kPFAdvTimeSuite, ae::kPFAdvTimeSuiteVersion1 as u32);
        if let Some(s) = oldest {
            let (mut p, mut first): (ae::PF_TimeDisplayPref, _) = (zeroed(), -7);
            let e = call!(s, PF_GetTimeDisplayPref(&mut p, &mut first));
            a.note(
                S,
                "PF_GetTimeDisplayPref version 1",
                e,
                format!(
                    "format {} framemax {} nondrop {} per foot {} first {first}",
                    p.time_display_format, p.framemax, p.nondrop30, p.frames_per_foot,
                ),
            );
        }
        let t = |value, scale| ae::A_Time { value, scale };
        for (start, step) in [
            (t(0, 1), t(1, 25)),
            (t(1, 1), t(1, 25)),
            (t(1, 25), t(1, 25)),
            (t(3, 50), t(1, 25)),
            (t(1001, 1000), t(1001, 30000)),
            (t(-1, 1), t(1, 25)),
            (t(1, 1), t(0, 1)),
            (t(10, 1), t(1, 3)),
        ] {
            for partial in [0, 1] {
                let mut n = -7;
                let e = call!(s, PF_TimeCountFrames(&start, &step, partial, &mut n));
                a.note(
                    S,
                    &format!(
                        "PF_TimeCountFrames {}/{} by {}/{} {partial}",
                        start.value, start.scale, step.value, step.scale
                    ),
                    e,
                    n,
                );
            }
        }
    }
}

unsafe fn color(a: &Ask) {
    const S: &str = "PF Color Settings Suite";
    // SAFETY: the host's suites; out values are locals; profiles are disposed of once.
    unsafe {
        let suite: Option<&ae::AEGP_ColorSettingsSuite6> = a.suite(
            ae::kAEGPColorSettingsSuite,
            ae::kAEGPColorSettingsSuiteVersion6 as u32,
        );
        let Some(s) = suite else { return };
        let mut n = 77;
        let e = call!(s, AEGPD_GetLUTInterpolationMethod(a.id(), &mut n));
        a.note(S, "AEGPD_GetLUTInterpolationMethod", e, n);
        n = 77;
        let e = call!(s, AEGPD_GetGraphicsWhiteLuminance(a.id(), &mut n));
        a.note(S, "AEGPD_GetGraphicsWhiteLuminance", e, n);
        // (How large it is the bindings do not say.)
        let mut bytes = [0xa5u8; 64];
        let guid = bytes.as_mut_ptr().cast();
        let e = call!(s, AEGPD_GetWorkingColorSpaceId(a.id(), guid));
        a.note(
            S,
            "AEGPD_GetWorkingColorSpaceId",
            e,
            format!("{bytes:02x?}"),
        );
        let about = |what: &str, p: ae::AEGP_ColorProfileP| {
            let mut said = std::ptr::null_mut();
            let e = call!(s, AEGP_GetNewColorProfileDescription(a.id(), p, &mut said));
            a.note(
                S,
                &format!("AEGP_GetNewColorProfileDescription {what}"),
                e,
                a.text(said),
            );
            let (mut rgb, mut gamma) = (9, -7.0);
            let e = call!(s, AEGP_IsRGBColorProfile(p, &mut rgb));
            a.note(S, &format!("AEGP_IsRGBColorProfile {what}"), e, rgb);
            let e = call!(s, AEGP_GetColorProfileApproximateGamma(p, &mut gamma));
            a.note(
                S,
                &format!("AEGP_GetColorProfileApproximateGamma {what}"),
                e,
                format!("{gamma:.4}"),
            );
            let mut icc = std::ptr::null_mut();
            let e = call!(
                s,
                AEGP_GetNewICCProfileFromColorProfile(a.id(), p, &mut icc)
            );
            if icc.is_null() {
                a.note(
                    S,
                    &format!("AEGP_GetNewICCProfileFromColorProfile {what}"),
                    e,
                    "none",
                );
                return Vec::new();
            }
            let bytes = a.bytes(icc);
            let stamp = |at: usize| {
                bytes
                    .get(at..at + 4)
                    .map(|b| String::from_utf8_lossy(b).into_owned())
            };
            // (Its kind, colours and what they are linked through.)
            a.note(
                S,
                &format!("AEGP_GetNewICCProfileFromColorProfile {what}"),
                e,
                format!("{:?} {:?} {:?}", stamp(12), stamp(16), stamp(20)),
            );
            bytes
        };
        let comp = crate::project::comp(a);
        let mut working = std::ptr::null_mut();
        let e = call!(
            s,
            AEGP_GetNewWorkingSpaceColorProfile(a.id(), comp, &mut working)
        );
        a.note(
            S,
            "AEGP_GetNewWorkingSpaceColorProfile",
            e,
            !working.is_null(),
        );
        if working.is_null() {
            return;
        }
        let icc = about("of the working space", working);
        a.note(
            S,
            "AEGP_DisposeColorProfile",
            call!(s, AEGP_DisposeColorProfile(working)),
            "",
        );
        for (what, bytes) in [
            ("of that ICC profile", icc),
            ("of no ICC profile", vec![0; 128]),
        ] {
            if bytes.is_empty() {
                continue;
            }
            let mut p = std::ptr::null_mut();
            let e = call!(
                s,
                AEGP_GetNewColorProfileFromICCProfile(
                    a.id(),
                    bytes.len() as _,
                    bytes.as_ptr().cast(),
                    &mut p
                )
            );
            a.note(
                S,
                &format!("AEGP_GetNewColorProfileFromICCProfile {what}"),
                e,
                !p.is_null(),
            );
            if e == 0 && !p.is_null() {
                about(what, p);
                if a.is("USER_CHANGED_PARAM 9") {
                    let e = call!(s, AEGP_SetWorkingColorSpace(a.id(), comp, p));
                    a.note(S, "AEGP_SetWorkingColorSpace", e, "");
                }
                call!(s, AEGP_DisposeColorProfile(p));
            }
        }
    }
}

/// The callbacks in in_data that only older plug-ins use.
unsafe fn callbacks(a: &Ask) {
    const S: &str = "in_data->utils";
    // SAFETY: the host's in_data and callbacks; the buffers are larger than what is asked.
    unsafe {
        let (i, u) = (&*a.i, &*(*a.i).utils);
        for which in 0..=8 {
            let mut said = [0u8; 2048];
            let e = call!(
                u,
                get_platform_data(i.effect_ref, which as _, said.as_mut_ptr().cast::<c_void>())
            );
            let some = said[..8].iter().any(|b| *b != 0);
            a.note(S, &format!("get_platform_data {which}"), e, some);
        }
        // Kernels: radius, flags, multiplier; one row of them.
        for radius in [0.0, 0.5, 1.0, 2.0, 3.7, 10.0] {
            for (flags, what) in [
                (1u32, "1D long"),
                (1 | 2, "1D long normalized"),
                (1 | 2 | 8, "1D char normalized"),
                (1 | 2 | 16, "1D fixed normalized"),
                (1 | 16, "1D fixed"),
                (1 | 4 | 8, "1D char unclamped"),
                (2 | 8, "2D char normalized"),
                (2 | 16, "2D fixed normalized"),
            ] {
                let mut kernel = vec![0u32; 64 * 64];
                let mut across = -7;
                let e = call!(
                    u,
                    gaussian_kernel(
                        i.effect_ref,
                        radius,
                        flags as _,
                        1.0,
                        &mut across,
                        kernel.as_mut_ptr().cast()
                    )
                );
                let n = across.clamp(0, 63) as usize;
                let row = |i: usize| match flags & 24 {
                    8 => u32::from(*kernel.as_ptr().cast::<u8>().add(i)),
                    _ => kernel[i],
                };
                let row: Vec<u32> = (0..n).map(row).collect();
                a.note(
                    S,
                    &format!("gaussian_kernel {radius} {what}"),
                    e,
                    format!("{across}: {row:?}"),
                );
            }
        }
        let mut kernel = vec![0u32; 256];
        let mut across = -7;
        let e = call!(
            u,
            gaussian_kernel(
                i.effect_ref,
                2.0,
                (1 | 2 | 16) as _,
                0.5,
                &mut across,
                kernel.as_mut_ptr().cast()
            )
        );
        a.note(
            S,
            "gaussian_kernel 2 1D fixed normalized, half",
            e,
            format!("{across}: {:?}", &kernel[..across.clamp(0, 63) as usize]),
        );
    }
}
