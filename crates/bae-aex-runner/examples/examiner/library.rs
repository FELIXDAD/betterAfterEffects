//! The project's items, footage and keyframes, read and changed while the user works
//! (USER_CHANGED_PARAM 20), and whole frames asked for then (21).

use std::mem::zeroed;

use after_effects_sys as ae;

use crate::{Ask, call, project};

/// # Safety
/// Called in a command of an AE host.
pub unsafe fn ask(a: &Ask) {
    // SAFETY: as the caller says.
    unsafe {
        if a.is("USER_CHANGED_PARAM 20") {
            let all = items(a, "");
            footage(a, &all);
            keyframes(a);
            change(a);
            items(a, "after: ");
        } else if a.is("USER_CHANGED_PARAM 21") {
            frames(a);
        }
    }
}

fn wide(text: &str) -> Vec<ae::A_UTF16Char> {
    text.encode_utf16().chain([0]).map(|u| u as _).collect()
}

fn time(t: &ae::A_Time) -> String {
    format!("{}/{}", t.value, t.scale)
}

unsafe fn item_suite(a: &Ask) -> Option<&'static ae::AEGP_ItemSuite9> {
    // SAFETY: the suite's struct at that version.
    unsafe { a.suite(ae::kAEGPItemSuite, ae::kAEGPItemSuiteVersion9 as u32) }
}

unsafe fn the_project(a: &Ask) -> ae::AEGP_ProjectH {
    let mut p = std::ptr::null_mut();
    // SAFETY: the host's suite.
    unsafe {
        let suite: Option<&ae::AEGP_ProjSuite6> =
            a.suite(ae::kAEGPProjSuite, ae::kAEGPProjSuiteVersion6 as u32);
        if let Some(s) = suite {
            call!(s, AEGP_GetProjectByIndex(0, &mut p));
        }
    }
    p
}

/// Every item with what is said of it.
unsafe fn items(a: &Ask, about: &str) -> Vec<(String, ae::AEGP_ItemH)> {
    const S: &str = "AEGP Item Suite";
    let mut all = Vec::new();
    // SAFETY: the host's suite and handles; out values are locals.
    unsafe {
        let Some(s) = item_suite(a) else { return all };
        let p = the_project(a);
        let mut item = std::ptr::null_mut();
        call!(s, AEGP_GetFirstProjItem(p, &mut item));
        while !item.is_null() && all.len() < 60 {
            let mut name = std::ptr::null_mut();
            call!(s, AEGP_GetItemName(a.id(), item, &mut name));
            let name = a.text(name);
            let (mut kind, mut flags, mut label) = (-7, 0, -7);
            let (mut w, mut h) = (-7, -7);
            let mut parent = std::ptr::null_mut();
            let (mut lasts, mut now): (ae::A_Time, ae::A_Time) = (zeroed(), zeroed());
            let mut selected = 9;
            call!(s, AEGP_GetItemType(item, &mut kind));
            call!(s, AEGP_GetItemFlags(item, &mut flags));
            call!(s, AEGP_GetItemLabel(item, &mut label));
            let sized = call!(s, AEGP_GetItemDimensions(item, &mut w, &mut h));
            call!(s, AEGP_GetItemParentFolder(item, &mut parent));
            let long = call!(s, AEGP_GetItemDuration(item, &mut lasts));
            let at = call!(s, AEGP_GetItemCurrentTime(item, &mut now));
            call!(s, AEGP_IsItemSelected(item, &mut selected));
            let mut folder = std::ptr::null_mut();
            if !parent.is_null() {
                call!(s, AEGP_GetItemName(a.id(), parent, &mut folder));
            }
            let mut comment = std::ptr::null_mut();
            call!(s, AEGP_GetItemComment(item, &mut comment));
            a.note(
                S,
                &format!("{about}item {} {name}", all.len()),
                0,
                format!(
                    "type {kind} flags {flags} label {label} size {sized} {w}x{h} in {} lasts {long} {} now {at} {} selected {selected} comment {}",
                    a.text(folder),
                    time(&lasts),
                    time(&now),
                    a.text(comment)
                ),
            );
            all.push((name, item));
            let mut next = std::ptr::null_mut();
            call!(s, AEGP_GetNextProjItem(p, item, &mut next));
            item = next;
        }
        for kind in 0..=5 {
            let mut name = [0x2a as std::ffi::c_char; 64];
            let e = call!(s, AEGP_GetTypeName(kind, name.as_mut_ptr()));
            let said = std::ffi::CStr::from_ptr(name.as_ptr()).to_string_lossy();
            a.note(S, &format!("AEGP_GetTypeName {kind}"), e, said);
        }
    }
    all
}

fn interpretation(i: &ae::AEGP_FootageInterp) -> String {
    // (A packed struct's.)
    let (kind, order) = ({ i.il.type_ }, { i.il.order });
    format!(
        "fields {} {} alpha {} {} {} {} pulldown {} loops {} aspect {}/{} fps {:.4} conform {:.4} depth {} motion {}",
        kind,
        order,
        i.al.flags,
        i.al.redCu,
        i.al.greenCu,
        i.al.blueCu,
        i.pd,
        i.loop_.loops,
        i.pix_aspect_ratio.num,
        i.pix_aspect_ratio.den,
        i.native_fpsF,
        i.conform_fpsF,
        i.depthL,
        i.motion_dB
    )
}

unsafe fn footage(a: &Ask, all: &[(String, ae::AEGP_ItemH)]) {
    const S: &str = "AEGP Footage Suite";
    // SAFETY: the host's suite and handles; out values are locals.
    unsafe {
        let suite: Option<&ae::AEGP_FootageSuite5> =
            a.suite(ae::kAEGPFootageSuite, ae::kAEGPFootageSuiteVersion5 as u32);
        let Some(s) = suite else { return };
        for (name, item) in all {
            let item = *item;
            let (mut main, mut proxy) = (std::ptr::null_mut(), std::ptr::null_mut());
            let e = call!(s, AEGP_GetMainFootageFromItem(item, &mut main));
            a.note(
                S,
                &format!("AEGP_GetMainFootageFromItem {name}"),
                e,
                !main.is_null(),
            );
            let e = call!(s, AEGP_GetProxyFootageFromItem(item, &mut proxy));
            a.note(
                S,
                &format!("AEGP_GetProxyFootageFromItem {name}"),
                e,
                !proxy.is_null(),
            );
            let mut how: ae::AEGP_FootageInterp = zeroed();
            let e = call!(s, AEGP_GetFootageInterpretation(item, 0, &mut how));
            a.note(
                S,
                &format!("AEGP_GetFootageInterpretation {name}"),
                e,
                interpretation(&how),
            );
            let mut c: ae::AEGP_ColorVal = zeroed();
            let e = call!(s, AEGP_GetSolidFootageColor(item, 0, &mut c));
            a.note(
                S,
                &format!("AEGP_GetSolidFootageColor {name}"),
                e,
                format!(
                    "{:.4} {:.4} {:.4} {:.4}",
                    c.alphaF, c.redF, c.greenF, c.blueF
                ),
            );
            if main.is_null() {
                continue;
            }
            let (mut files, mut each) = (-7, -7);
            let e = call!(s, AEGP_GetFootageNumFiles(main, &mut files, &mut each));
            a.note(
                S,
                &format!("AEGP_GetFootageNumFiles {name}"),
                e,
                format!("{files} {each}"),
            );
            // (Asked for a second file of one, After Effects ends.)
            let mut path = std::ptr::null_mut();
            let e = call!(s, AEGP_GetFootagePath(main, 0, 0, &mut path));
            // (Where it is differs from computer to computer.)
            let path = a.text(path);
            let last = path.rsplit(['/', '\\', ':']).next().unwrap_or_default();
            a.note(S, &format!("AEGP_GetFootagePath {name} 0 0"), e, last);
            let mut kind = -7;
            let e = call!(s, AEGP_GetFootageSignature(main, &mut kind));
            a.note(S, &format!("AEGP_GetFootageSignature {name}"), e, kind);
            let mut key: ae::AEGP_FootageLayerKey = zeroed();
            let e = call!(s, AEGP_GetFootageLayerKey(main, &mut key));
            a.note(
                S,
                &format!("AEGP_GetFootageLayerKey {name}"),
                e,
                format!("{} {}", key.layer_idL, key.layer_indexL),
            );
            let mut sound: ae::AEGP_SoundDataFormat = zeroed();
            let e = call!(s, AEGP_GetFootageSoundDataFormat(main, &mut sound));
            a.note(
                S,
                &format!("AEGP_GetFootageSoundDataFormat {name}"),
                e,
                format!(
                    "{} {} {} {}",
                    sound.sample_rateF,
                    sound.encoding,
                    sound.bytes_per_sampleL,
                    sound.num_channelsL
                ),
            );
        }
    }
}

unsafe fn keyframes(a: &Ask) {
    const S: &str = "AEGP Keyframe Suite";
    // SAFETY: the host's suites and handles; out values are locals.
    unsafe {
        let keys: Option<&ae::AEGP_KeyframeSuite5> = a.suite(
            ae::kAEGPKeyframeSuite,
            ae::kAEGPKeyframeSuiteVersion5 as u32,
        );
        let streams: Option<&ae::AEGP_StreamSuite6> =
            a.suite(ae::kAEGPStreamSuite, ae::kAEGPStreamSuiteVersion6 as u32);
        let (Some(k), Some(s)) = (keys, streams) else {
            return;
        };
        let layers = project::layers(a);
        let Some((_, layer)) = layers.iter().find(|(name, _)| name.contains("changed")) else {
            return;
        };
        for (what, which) in [
            ("position", ae::AEGP_LayerStream_POSITION as i32),
            ("opacity", ae::AEGP_LayerStream_OPACITY as i32),
        ] {
            let mut h = std::ptr::null_mut();
            call!(s, AEGP_GetNewLayerStream(a.id(), *layer, which, &mut h));
            if h.is_null() {
                continue;
            }
            let told = |about: &str| {
                let mut n = -7;
                call!(k, AEGP_GetStreamNumKFs(h, &mut n));
                a.note(S, &format!("{what} {about}: how many"), 0, n);
                for i in 0..n.max(0) {
                    let mut t: ae::A_Time = zeroed();
                    let mode = ae::AEGP_LTimeMode_LayerTime as _;
                    call!(k, AEGP_GetKeyframeTime(h, i, mode, &mut t));
                    let mut v: ae::AEGP_StreamValue2 = zeroed();
                    let e = call!(k, AEGP_GetNewKeyframeValue(a.id(), h, i, &mut v));
                    let v = v.val.three_d;
                    let (mut before, mut after) = (-7, -7);
                    call!(
                        k,
                        AEGP_GetKeyframeInterpolation(h, i, &mut before, &mut after)
                    );
                    let mut flags = -7;
                    call!(k, AEGP_GetKeyframeFlags(h, i, &mut flags));
                    let (mut ein, mut eout): (ae::AEGP_KeyframeEase, ae::AEGP_KeyframeEase) =
                        (zeroed(), zeroed());
                    let eased = call!(
                        k,
                        AEGP_GetKeyframeTemporalEase(h, i, 0, &mut ein, &mut eout)
                    );
                    let (mut tin, mut tout): (ae::AEGP_StreamValue2, ae::AEGP_StreamValue2) =
                        (zeroed(), zeroed());
                    let bent = call!(
                        k,
                        AEGP_GetNewKeyframeSpatialTangents(a.id(), h, i, &mut tin, &mut tout)
                    );
                    let (tin, tout) = (tin.val.three_d, tout.val.three_d);
                    let mut label = -7;
                    call!(k, AEGP_GetKeyframeLabelColorIndex(h, i, &mut label));
                    let place = match what {
                        "position" => format!("{:.3} {:.3} {:.3}", v.x, v.y, v.z),
                        _ => format!("{:.3}", v.x),
                    };
                    let tangents = match bent {
                        0 => format!(
                            "{:.3} {:.3} {:.3}, {:.3} {:.3} {:.3}",
                            tin.x, tin.y, tin.z, tout.x, tout.y, tout.z
                        ),
                        e => format!("error {e}"),
                    };
                    a.note(
                        S,
                        &format!("{what} {about}: {i}"),
                        e,
                        format!(
                            "at {} is {place} interpolated {before} {after} flags {flags} ease {eased} {:.4} {:.4}, {:.4} {:.4} tangents {tangents} label {label}",
                            time(&t),
                            ein.speedF,
                            ein.influenceF,
                            eout.speedF,
                            eout.influenceF
                        ),
                    );
                }
            };
            told("at first");
            let mode = ae::AEGP_LTimeMode_LayerTime as _;
            let mut value: ae::AEGP_StreamValue2 = zeroed();
            value.streamH = h;
            for (at, v) in [(0, [40.0, 50.0]), (25, [90.0, 20.0]), (50, [140.0, 80.0])] {
                let t = ae::A_Time {
                    value: at,
                    scale: 25,
                };
                let mut index = -7;
                let e = call!(k, AEGP_InsertKeyframe(h, mode, &t, &mut index));
                a.note(S, &format!("AEGP_InsertKeyframe {what} {at}/25"), e, index);
                value.val.three_d = ae::AEGP_ThreeDVal {
                    x: v[0],
                    y: v[1],
                    z: 0.0,
                };
                let e = call!(k, AEGP_SetKeyframeValue(h, index, &value));
                a.note(S, &format!("AEGP_SetKeyframeValue {what} {index}"), e, "");
            }
            told("inserted");
            let ease = |speed, influence| ae::AEGP_KeyframeEase {
                speedF: speed,
                influenceF: influence,
            };
            let bezier = ae::AEGP_KeyInterp_BEZIER as _;
            let hold = ae::AEGP_KeyInterp_HOLD as _;
            let e = call!(k, AEGP_SetKeyframeInterpolation(h, 1, bezier, bezier));
            a.note(S, &format!("AEGP_SetKeyframeInterpolation {what} 1"), e, "");
            let (one, two) = (ease(3.0, 0.4), ease(0.0, 0.75));
            let e = call!(k, AEGP_SetKeyframeTemporalEase(h, 1, 0, &one, &two));
            a.note(S, &format!("AEGP_SetKeyframeTemporalEase {what} 1"), e, "");
            let e = call!(k, AEGP_SetKeyframeInterpolation(h, 0, bezier, hold));
            a.note(S, &format!("AEGP_SetKeyframeInterpolation {what} 0"), e, "");
            let tangent = |x, y| {
                let mut v: ae::AEGP_StreamValue2 = zeroed();
                v.streamH = h;
                v.val.three_d = ae::AEGP_ThreeDVal { x, y, z: 0.0 };
                v
            };
            let (before, after) = (tangent(-10.0, 5.0), tangent(12.0, -6.0));
            let e = call!(k, AEGP_SetKeyframeSpatialTangents(h, 1, &before, &after));
            a.note(
                S,
                &format!("AEGP_SetKeyframeSpatialTangents {what} 1"),
                e,
                "",
            );
            let continuous = ae::AEGP_KeyframeFlag_TEMPORAL_CONTINUOUS as _;
            let e = call!(k, AEGP_SetKeyframeFlag(h, 2, continuous, 1));
            a.note(S, &format!("AEGP_SetKeyframeFlag {what} 2"), e, "");
            let e = call!(k, AEGP_SetKeyframeLabelColorIndex(h, 2, 5));
            a.note(
                S,
                &format!("AEGP_SetKeyframeLabelColorIndex {what} 2"),
                e,
                "",
            );
            told("changed");
            let mut many = std::ptr::null_mut();
            let e = call!(k, AEGP_StartAddKeyframes(h, &mut many));
            a.note(
                S,
                &format!("AEGP_StartAddKeyframes {what}"),
                e,
                !many.is_null(),
            );
            if !many.is_null() {
                for at in [60, 70] {
                    let t = ae::A_Time {
                        value: at,
                        scale: 25,
                    };
                    let mut index = -7;
                    let e = call!(k, AEGP_AddKeyframes(many, mode, &t, &mut index));
                    a.note(S, &format!("AEGP_AddKeyframes {what} {at}/25"), e, index);
                    value.val.three_d.x = f64::from(at);
                    let e = call!(k, AEGP_SetAddKeyframe(many, index, &value));
                    a.note(S, &format!("AEGP_SetAddKeyframe {what} {index}"), e, "");
                }
                let e = call!(k, AEGP_EndAddKeyframes(1, many));
                a.note(S, &format!("AEGP_EndAddKeyframes {what}"), e, "");
            }
            let e = call!(k, AEGP_DeleteKeyframe(h, 0));
            a.note(S, &format!("AEGP_DeleteKeyframe {what} 0"), e, "");
            told("at last");
            call!(s, AEGP_DisposeStream(h));
        }
    }
}

/// Folders, solids, placeholders and names made and changed.
unsafe fn change(a: &Ask) {
    const S: &str = "AEGP Item Suite";
    // SAFETY: the host's suites and handles; out values are locals.
    unsafe {
        let suite: Option<&ae::AEGP_FootageSuite5> =
            a.suite(ae::kAEGPFootageSuite, ae::kAEGPFootageSuiteVersion5 as u32);
        let (Some(s), Some(f)) = (item_suite(a), suite) else {
            return;
        };
        let mut folder = std::ptr::null_mut();
        let name = wide("a folder");
        let e = call!(
            s,
            AEGP_CreateNewFolder(name.as_ptr(), std::ptr::null_mut(), &mut folder)
        );
        a.note(S, "AEGP_CreateNewFolder", e, !folder.is_null());
        let mut inside = std::ptr::null_mut();
        let name = wide("inside");
        let e = call!(s, AEGP_CreateNewFolder(name.as_ptr(), folder, &mut inside));
        a.note(S, "AEGP_CreateNewFolder inside", e, !inside.is_null());
        let color = ae::AEGP_ColorVal {
            alphaF: 1.0,
            redF: 0.25,
            greenF: 0.5,
            blueF: 0.75,
        };
        let mut solid = std::ptr::null_mut();
        let e = call!(
            f,
            AEGP_NewSolidFootage(c"a solid".as_ptr(), 64, 32, &color, &mut solid)
        );
        a.note(
            "AEGP Footage Suite",
            "AEGP_NewSolidFootage",
            e,
            !solid.is_null(),
        );
        let long = ae::A_Time { value: 3, scale: 1 };
        let mut place = std::ptr::null_mut();
        let e = call!(
            f,
            AEGP_NewPlaceholderFootage(
                a.id(),
                c"a placeholder".as_ptr(),
                100,
                50,
                &long,
                &mut place
            )
        );
        a.note(
            "AEGP Footage Suite",
            "AEGP_NewPlaceholderFootage",
            e,
            !place.is_null(),
        );
        for (what, h) in [("solid", solid), ("placeholder", place)] {
            if h.is_null() {
                continue;
            }
            let mut item = std::ptr::null_mut();
            let e = call!(f, AEGP_AddFootageToProject(h, folder, &mut item));
            a.note(
                "AEGP Footage Suite",
                &format!("AEGP_AddFootageToProject {what}"),
                e,
                !item.is_null(),
            );
            if item.is_null() {
                continue;
            }
            let text = wide(&format!("said of the {what}"));
            let e = call!(s, AEGP_SetItemComment(item, text.as_ptr()));
            a.note(S, &format!("AEGP_SetItemComment {what}"), e, "");
            let e = call!(s, AEGP_SetItemLabel(item, 3));
            a.note(S, &format!("AEGP_SetItemLabel {what}"), e, "");
            if what == "solid" {
                let c = ae::AEGP_ColorVal { redF: 1.0, ..color };
                let e = call!(f, AEGP_SetSolidFootageColor(item, 0, &c));
                a.note("AEGP Footage Suite", "AEGP_SetSolidFootageColor", e, "");
                let e = call!(f, AEGP_SetSolidFootageDimensions(item, 0, 80, 40));
                a.note(
                    "AEGP Footage Suite",
                    "AEGP_SetSolidFootageDimensions",
                    e,
                    "",
                );
                let name = wide("renamed");
                let e = call!(s, AEGP_SetItemName(item, name.as_ptr()));
                a.note(S, "AEGP_SetItemName", e, "");
                let e = call!(s, AEGP_SetItemParentFolder(item, inside));
                a.note(S, "AEGP_SetItemParentFolder", e, "");
            }
            let e = call!(s, AEGP_SelectItem(item, 1, 1));
            a.note(S, &format!("AEGP_SelectItem {what}"), e, "");
        }
        let comp = crate::project::comp(a);
        let comps: Option<&ae::AEGP_CompSuite11> =
            a.suite(ae::kAEGPCompSuite, ae::kAEGPCompSuiteVersion11 as u32);
        let mut item = std::ptr::null_mut();
        if let Some(c) = comps {
            call!(c, AEGP_GetItemFromComp(comp, &mut item));
        }
        if !item.is_null() {
            let t = ae::A_Time {
                value: 30,
                scale: 25,
            };
            let e = call!(s, AEGP_SetItemCurrentTime(item, &t));
            a.note(S, "AEGP_SetItemCurrentTime", e, "");
            let mut now: ae::A_Time = zeroed();
            let e = call!(s, AEGP_GetItemCurrentTime(item, &mut now));
            a.note(S, "AEGP_GetItemCurrentTime then", e, time(&now));
        }
        if !inside.is_null() {
            let mut gone = std::ptr::null_mut();
            let name = wide("to go");
            call!(s, AEGP_CreateNewFolder(name.as_ptr(), inside, &mut gone));
            let e = call!(s, AEGP_DeleteItem(gone));
            a.note(S, "AEGP_DeleteItem", e, "");
        }
    }
}

/// A frame of the comp: what the options are at first, and some of its pixels.
unsafe fn frames(a: &Ask) {
    const S: &str = "AEGP Render Options Suite";
    // SAFETY: the host's suites and handles; out values are locals.
    unsafe {
        let options: Option<&ae::AEGP_RenderOptionsSuite4> = a.suite(
            ae::kAEGPRenderOptionsSuite,
            ae::kAEGPRenderOptionsSuiteVersion4 as u32,
        );
        let render: Option<&ae::AEGP_RenderSuite5> =
            a.suite(ae::kAEGPRenderSuite, ae::kAEGPRenderSuiteVersion5 as u32);
        let worlds: Option<&ae::AEGP_WorldSuite3> =
            a.suite(ae::kAEGPWorldSuite, ae::kAEGPWorldSuiteVersion3 as u32);
        let comps: Option<&ae::AEGP_CompSuite11> =
            a.suite(ae::kAEGPCompSuite, ae::kAEGPCompSuiteVersion11 as u32);
        let (Some(o), Some(r), Some(w), Some(c)) = (options, render, worlds, comps) else {
            return;
        };
        let mut item = std::ptr::null_mut();
        call!(c, AEGP_GetItemFromComp(project::comp(a), &mut item));
        let mut h = std::ptr::null_mut();
        let e = call!(o, AEGP_NewFromItem(a.id(), item, &mut h));
        a.note(S, "AEGP_NewFromItem", e, !h.is_null());
        if h.is_null() {
            return;
        }
        let (mut t, mut step): (ae::A_Time, ae::A_Time) = (zeroed(), zeroed());
        let (mut field, mut kind, mut matte, mut order) = (-7, -7, -7, -7);
        let (mut x, mut y, mut guides, mut quality) = (-7, -7, 9, -7);
        let mut part: ae::A_LRect = zeroed();
        call!(o, AEGP_GetTime(h, &mut t));
        call!(o, AEGP_GetTimeStep(h, &mut step));
        call!(o, AEGP_GetFieldRender(h, &mut field));
        call!(o, AEGP_GetWorldType(h, &mut kind));
        call!(o, AEGP_GetDownsampleFactor(h, &mut x, &mut y));
        call!(o, AEGP_GetRegionOfInterest(h, &mut part));
        call!(o, AEGP_GetMatteMode(h, &mut matte));
        call!(o, AEGP_GetChannelOrder(h, &mut order));
        call!(o, AEGP_GetRenderGuideLayers(h, &mut guides));
        call!(o, AEGP_GetRenderQuality(h, &mut quality));
        a.note(
            S,
            "a comp's at first",
            0,
            format!(
                "time {} step {} field {field} world {kind} downsample {x} {y} region {} {} {} {} matte {matte} order {order} guides {guides} quality {quality}",
                time(&t),
                time(&step),
                part.left,
                part.top,
                part.right,
                part.bottom
            ),
        );
        for (at, half, deep) in [(0, 1, 1), (25, 1, 1), (25, 2, 1), (25, 1, 2)] {
            let when = ae::A_Time {
                value: at,
                scale: 25,
            };
            call!(o, AEGP_SetTime(h, when));
            call!(o, AEGP_SetDownsampleFactor(h, half, half));
            call!(o, AEGP_SetWorldType(h, deep));
            let mut receipt = std::ptr::null_mut();
            let e = call!(
                r,
                AEGP_RenderAndCheckoutFrame(h, None, std::ptr::null_mut(), &mut receipt)
            );
            let about = format!("AEGP_RenderAndCheckoutFrame {at}/25 1/{half} type {deep}");
            if receipt.is_null() {
                a.note("AEGP Render Suite", &about, e, "no receipt");
                continue;
            }
            let mut world = std::ptr::null_mut();
            call!(r, AEGP_GetReceiptWorld(receipt, &mut world));
            let mut region: ae::A_LRect = zeroed();
            call!(r, AEGP_GetRenderedRegion(receipt, &mut region));
            let (mut width, mut height) = (-7, -7);
            call!(w, AEGP_GetSize(world, &mut width, &mut height));
            let mut pf: ae::PF_EffectWorld = zeroed();
            call!(w, AEGP_FillOutPFEffectWorld(world, &mut pf));
            let mut said = format!(
                "{width}x{height} region {} {} {} {}",
                region.left, region.top, region.right, region.bottom
            );
            for (px, py) in [(0, 0), (width / 2, height / 2), (width / 4, height / 3)] {
                if pf.data.is_null() || width <= 0 || height <= 0 {
                    break;
                }
                let row = pf
                    .data
                    .cast::<u8>()
                    .offset(py as isize * pf.rowbytes as isize);
                let pixel: [u32; 4] = match deep {
                    2 => (*row.cast::<[u16; 4]>().add(px as usize)).map(u32::from),
                    _ => (*row.cast::<[u8; 4]>().add(px as usize)).map(u32::from),
                };
                said += &format!(" ({px},{py}) {pixel:?}");
            }
            a.note("AEGP Render Suite", &about, e, said);
            call!(r, AEGP_CheckinFrame(receipt));
        }
        call!(o, AEGP_Dispose(h));
    }
}
