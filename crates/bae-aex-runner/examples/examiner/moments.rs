//! What the comp is at other times than the frame's: layers with expressions, a mask, a
//! text and a camera that move (the scene `moving`, case 3).

use std::mem::zeroed;

use after_effects_sys as ae;

use crate::{Ask, call, project};

/// How far from the frame's time, in 100ths of a second.
const OFF: [i32; 4] = [0, -40, 40, -100];

/// # Safety
/// Called in a command of an AE host.
pub unsafe fn ask(a: &Ask) {
    if a.is("SMART_RENDER 3") {
        // SAFETY: as the caller says.
        unsafe {
            layers(a);
            masks(a);
            camera(a);
        }
    }
}

/// The frame's comp time as 100ths of a second. (Its layer starts with the comp.)
unsafe fn now(a: &Ask) -> i32 {
    // SAFETY: the host's struct.
    let i = unsafe { &*a.i };
    (f64::from(i.current_time) * 100.0 / f64::from(i.time_scale.max(1))).round() as i32
}

fn matrix(m: &ae::A_Matrix4) -> String {
    let rows = m.mat.iter().flatten();
    rows.map(|v| format!("{v:.3}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The points of a path and their tangents.
unsafe fn path(a: &Ask, p: ae::PF_PathOutlinePtr) -> String {
    // SAFETY: a path of the host's, or null; out values are locals.
    unsafe {
        let data: Option<&ae::PF_PathDataSuite1> =
            a.suite(ae::kPFPathDataSuite, ae::kPFPathDataSuiteVersion1 as u32);
        let (Some(d), false) = (data, p.is_null()) else {
            return "none".into();
        };
        let mut n = 0;
        call!(d, PF_PathNumSegments((*a.i).effect_ref, p, &mut n));
        let mut said = format!("{n}:");
        for i in 0..n.min(6) {
            let mut v: ae::PF_PathVertex = zeroed();
            call!(d, PF_PathVertexInfo((*a.i).effect_ref, p, i, &mut v));
            said += &format!(
                " {:.2},{:.2} {:.2},{:.2} {:.2},{:.2}",
                v.x, v.y, v.tan_in_x, v.tan_in_y, v.tan_out_x, v.tan_out_y
            );
        }
        said
    }
}

unsafe fn layers(a: &Ask) {
    const STREAMS: [(&str, u32); 5] = [
        ("anchor point", ae::AEGP_LayerStream_ANCHORPOINT as u32),
        ("position", ae::AEGP_LayerStream_POSITION as u32),
        ("rotation", ae::AEGP_LayerStream_ROTATION as u32),
        ("opacity", ae::AEGP_LayerStream_OPACITY as u32),
        ("zoom", ae::AEGP_LayerStream_ZOOM as u32),
    ];
    // SAFETY: the host's suites and handles; out values are locals.
    unsafe {
        let streams: Option<&ae::AEGP_StreamSuite6> =
            a.suite(ae::kAEGPStreamSuite, ae::kAEGPStreamSuiteVersion6 as u32);
        let suite: Option<&ae::AEGP_LayerSuite9> =
            a.suite(ae::kAEGPLayerSuite, ae::kAEGPLayerSuiteVersion9 as u32);
        let texts: Option<&ae::AEGP_TextLayerSuite1> = a.suite(ae::kAEGPTextLayerSuite, 1);
        let (Some(s), Some(l), Some(t)) = (streams, suite, texts) else {
            return;
        };
        for (name, layer) in project::layers(a) {
            for off in OFF {
                let time = ae::A_Time {
                    value: now(a) + off,
                    scale: 100,
                };
                let mut m: ae::A_Matrix4 = zeroed();
                let e = call!(l, AEGP_GetLayerToWorldXform(layer, &time, &mut m));
                a.note(
                    "AEGP Layer Suite",
                    &format!("AEGP_GetLayerToWorldXform {name} {off:+}"),
                    e,
                    matrix(&m),
                );
                for (what, which) in STREAMS {
                    if (what == "zoom") != name.contains("camera") {
                        continue;
                    }
                    for before in [0, 1] {
                        let (mut v, mut kind): (ae::AEGP_StreamVal2, _) = (zeroed(), 0);
                        let e = call!(
                            s,
                            AEGP_GetLayerStreamValue(
                                layer,
                                which as _,
                                ae::AEGP_LTimeMode_CompTime as _,
                                &time,
                                before,
                                &mut v,
                                &mut kind
                            )
                        );
                        let v = v.three_d;
                        let said = match what {
                            "anchor point" | "position" => {
                                format!("{:.3} {:.3} {:.3}", v.x, v.y, v.z)
                            }
                            _ => format!("{:.3}", v.x),
                        };
                        a.note(
                            "AEGP Stream Suite",
                            &format!("AEGP_GetLayerStreamValue {name} {what} {off:+} {before}"),
                            e,
                            said,
                        );
                    }
                }
                if !name.contains("text") {
                    continue;
                }
                let mut outlines = std::ptr::null_mut();
                let e = call!(t, AEGP_GetNewTextOutlines(layer, &time, &mut outlines));
                let (mut n, mut first) = (0, std::ptr::null_mut());
                if e == 0 && !outlines.is_null() {
                    call!(t, AEGP_GetNumTextOutlines(outlines, &mut n));
                    call!(t, AEGP_GetIndexedTextOutline(outlines, 0, &mut first));
                }
                a.note(
                    "AEGP Text Layer Suite",
                    &format!("AEGP_GetNewTextOutlines {name} {off:+}"),
                    e,
                    format!("{n} of {}", path(a, first)),
                );
                if !outlines.is_null() {
                    call!(t, AEGP_DisposeTextOutlines(outlines));
                }
            }
        }
    }
}

unsafe fn masks(a: &Ask) {
    // SAFETY: the host's suite and struct; out values are locals.
    unsafe {
        let suite: Option<&ae::PF_PathQuerySuite1> =
            a.suite(ae::kPFPathQuerySuite, ae::kPFPathQuerySuiteVersion1 as u32);
        let Some(q) = suite else { return };
        let i = &*a.i;
        let mut n = 0;
        call!(q, PF_NumPaths(i.effect_ref, &mut n));
        for index in 0..n {
            let mut id = 0;
            call!(q, PF_PathInfo(i.effect_ref, index, &mut id));
            for off in OFF {
                let mut p = std::ptr::null_mut();
                let time =
                    i64::from(i.current_time) + i64::from(off) * i64::from(i.time_scale) / 100;
                let e = call!(
                    q,
                    PF_CheckoutPath(
                        i.effect_ref,
                        id,
                        time as _,
                        i.time_step,
                        i.time_scale,
                        &mut p
                    )
                );
                a.note(
                    "PF Path Query Suite",
                    &format!("PF_CheckoutPath {index} {off:+}"),
                    e,
                    path(a, p),
                );
                if !p.is_null() {
                    call!(q, PF_CheckinPath(i.effect_ref, id, 0, p));
                }
            }
        }
    }
}

unsafe fn camera(a: &Ask) {
    // SAFETY: the host's suite and struct; out values are locals.
    unsafe {
        let suite: Option<&ae::AEGP_PFInterfaceSuite1> = a.suite(ae::kAEGPPFInterfaceSuite, 1);
        let Some(s) = suite else { return };
        for off in OFF {
            let time = ae::A_Time {
                value: now(a) + off,
                scale: 100,
            };
            let (mut m, mut zoom): (ae::A_Matrix4, _) = (zeroed(), 0.0);
            let (mut width, mut height) = (0, 0);
            let e = call!(
                s,
                AEGP_GetEffectCameraMatrix(
                    (*a.i).effect_ref,
                    &time,
                    &mut m,
                    &mut zoom,
                    &mut width,
                    &mut height
                )
            );
            a.note(
                "AEGP PF Interface Suite",
                &format!("AEGP_GetEffectCameraMatrix {off:+}"),
                e,
                format!("{zoom:.3} {width} {height} {}", matrix(&m)),
            );
        }
    }
}
