//! Markers: those a plug-in makes, those of layers and comps.

use after_effects_sys as ae;

use crate::{Ask, call};

const S: &str = "AEGP Marker Suite";

/// # Safety
/// Called in a command or the idle hook of an AE host.
pub unsafe fn ask(a: &Ask) {
    // SAFETY: the host's suites; out values are locals.
    unsafe {
        let suite: Option<&ae::AEGP_MarkerSuite3> =
            a.suite(ae::kAEGPMarkerSuite, ae::kAEGPMarkerSuiteVersion3 as u32);
        let Some(s) = suite else { return };
        if a.is("GLOBAL_SETUP") || a.is("SMART_RENDER 1 ") {
            own(a, s);
        }
        of_the_project(a, s);
    }
}

/// All there is in a marker.
unsafe fn said(a: &Ask, s: &ae::AEGP_MarkerSuite3, marker: ae::AEGP_MarkerValP) -> String {
    let mut out = Vec::new();
    // SAFETY: a marker of the host's; out values are locals.
    unsafe {
        for kind in 1..=5 {
            let mut text = std::ptr::null_mut();
            let e = call!(s, AEGP_GetMarkerString(a.id(), marker, kind, &mut text));
            out.push(if e == 0 {
                a.text(text)
            } else {
                format!("error {e}")
            });
        }
        for flag in 1..=2 {
            let mut on = 9;
            let e = call!(s, AEGP_GetMarkerFlag(marker, flag, &mut on));
            out.push(format!("flag {flag} {e} {on}"));
        }
        let mut n = -7;
        let e = call!(s, AEGP_CountCuePointParams(marker, &mut n));
        out.push(format!("params {e} {n}"));
        for i in 0..n.clamp(0, 9) {
            let (mut key, mut value) = (std::ptr::null_mut(), std::ptr::null_mut());
            let e = call!(
                s,
                AEGP_GetIndCuePointParam(a.id(), marker, i, &mut key, &mut value)
            );
            out.push(format!("{e} {}={}", a.text(key), a.text(value)));
        }
        let mut t = ae::A_Time {
            value: -7,
            scale: 7,
        };
        let e = call!(s, AEGP_GetMarkerDuration(marker, &mut t));
        let seconds = f64::from(t.value) / f64::from(t.scale.max(1));
        out.push(format!("lasts {e} {seconds:.4}"));
        let mut label = -7;
        let e = call!(s, AEGP_GetMarkerLabel(marker, &mut label));
        out.push(format!("label {e} {label}"));
    }
    out.join(" ")
}

unsafe fn own(a: &Ask, s: &ae::AEGP_MarkerSuite3) {
    let wide = |t: &str| -> Vec<u16> { t.encode_utf16().collect() };
    // SAFETY: as in `ask`; texts are as long as is said.
    unsafe {
        let mut m = std::ptr::null_mut();
        let e = call!(s, AEGP_NewMarker(&mut m));
        a.note(S, "AEGP_NewMarker", e, !m.is_null());
        if m.is_null() {
            return;
        }
        a.note(S, "a new marker", 0, said(a, s, m));
        for (kind, text) in [
            (1, "word 标记"),
            (2, "part"),
            (3, "https://example.org"),
            (4, "_top"),
            (5, "cue"),
            (0, "none"),
            (6, "too far"),
        ] {
            let t = wide(text);
            let e = call!(
                s,
                AEGP_SetMarkerString(m, kind, t.as_ptr().cast(), t.len() as _)
            );
            a.note(S, &format!("AEGP_SetMarkerString {kind}"), e, "");
        }
        for (kind, about) in [(0, "0"), (6, "6")] {
            let mut text = std::ptr::null_mut();
            let e = call!(s, AEGP_GetMarkerString(a.id(), m, kind, &mut text));
            a.note(S, &format!("AEGP_GetMarkerString {about}"), e, a.text(text));
        }
        for (flag, on) in [(1, 1), (2, 1), (0, 1), (3, 1), (4, 1)] {
            let e = call!(s, AEGP_SetMarkerFlag(m, flag, on));
            a.note(S, &format!("AEGP_SetMarkerFlag {flag}"), e, "");
            let mut is = 9;
            let e = call!(s, AEGP_GetMarkerFlag(m, flag, &mut is));
            a.note(S, &format!("AEGP_GetMarkerFlag {flag} after that"), e, is);
        }
        for (i, about) in [
            (0, "first"),
            (0, "before it"),
            (2, "at the end"),
            (9, "too far"),
            (-1, "-1"),
        ] {
            let e = call!(s, AEGP_InsertCuePointParam(m, i));
            a.note(
                S,
                &format!("AEGP_InsertCuePointParam {about}"),
                e,
                said(a, s, m),
            );
        }
        for i in [0, 2, 7] {
            let (key, value) = (wide(&format!("key {i}")), wide("值"));
            let e = call!(
                s,
                AEGP_SetIndCuePointParam(
                    m,
                    i,
                    key.as_ptr().cast(),
                    key.len() as _,
                    value.as_ptr().cast(),
                    value.len() as _
                )
            );
            a.note(S, &format!("AEGP_SetIndCuePointParam {i}"), e, "");
        }
        for (value, scale) in [(5, 2), (-1, 1), (0, 1)] {
            let t = ae::A_Time { value, scale };
            let e = call!(s, AEGP_SetMarkerDuration(m, &t));
            a.note(
                S,
                &format!("AEGP_SetMarkerDuration {value}/{scale}"),
                e,
                said(a, s, m),
            );
        }
        for label in [7, 16, 17, -1] {
            let e = call!(s, AEGP_SetMarkerLabel(m, label));
            let mut is = -7;
            call!(s, AEGP_GetMarkerLabel(m, &mut is));
            a.note(S, &format!("AEGP_SetMarkerLabel {label}"), e, is);
        }
        let mut copy = std::ptr::null_mut();
        let e = call!(s, AEGP_DuplicateMarker(m, &mut copy));
        a.note(S, "AEGP_DuplicateMarker", e, !copy.is_null() && copy != m);
        a.note(S, "the marker with all of it", 0, said(a, s, m));
        for i in [1, 9] {
            let e = call!(s, AEGP_DeleteIndCuePointParam(m, i));
            a.note(
                S,
                &format!("AEGP_DeleteIndCuePointParam {i}"),
                e,
                said(a, s, m),
            );
        }
        if !copy.is_null() {
            a.note(S, "its copy", 0, said(a, s, copy));
            a.note(
                S,
                "AEGP_DisposeMarker",
                call!(s, AEGP_DisposeMarker(copy)),
                "",
            );
        }
        call!(s, AEGP_DisposeMarker(m));
    }
}

/// The keyframes of a marker stream, and their markers.
unsafe fn stream(a: &Ask, s: &ae::AEGP_MarkerSuite3, about: &str, h: ae::AEGP_StreamRefH) {
    // SAFETY: a stream of the host's; out values are locals; values are given back.
    unsafe {
        let keys: Option<&ae::AEGP_KeyframeSuite5> = a.suite(
            ae::kAEGPKeyframeSuite,
            ae::kAEGPKeyframeSuiteVersion5 as u32,
        );
        let streams: Option<&ae::AEGP_StreamSuite6> =
            a.suite(ae::kAEGPStreamSuite, ae::kAEGPStreamSuiteVersion6 as u32);
        let (Some(keys), Some(streams)) = (keys, streams) else {
            return;
        };
        let (mut kind, mut n) = (-7, -7);
        call!(streams, AEGP_GetStreamType(h, &mut kind));
        let e = call!(keys, AEGP_GetStreamNumKFs(h, &mut n));
        a.note(
            S,
            &format!("{about}, how many"),
            e,
            format!("{n} of type {kind}"),
        );
        for i in 0..n.clamp(0, 9) {
            let mut t = ae::A_Time {
                value: -7,
                scale: 7,
            };
            call!(
                keys,
                AEGP_GetKeyframeTime(h, i, ae::AEGP_LTimeMode_CompTime as _, &mut t)
            );
            let mut v: ae::AEGP_StreamValue2 = std::mem::zeroed();
            let e = call!(keys, AEGP_GetNewKeyframeValue(a.id(), h, i, &mut v));
            let m = v.val.markerP;
            let text = match e == 0 && !m.is_null() {
                true => said(a, s, m),
                false => "none".into(),
            };
            a.note(
                S,
                &format!("{about}, marker {i}"),
                e,
                format!(
                    "{:.4} s {text}",
                    f64::from(t.value) / f64::from(t.scale.max(1))
                ),
            );
            if e == 0 {
                call!(streams, AEGP_DisposeStreamValue(&mut v));
            }
        }
        call!(streams, AEGP_DisposeStream(h));
    }
}

unsafe fn of_the_project(a: &Ask, s: &ae::AEGP_MarkerSuite3) {
    // SAFETY: as in `ask`.
    unsafe {
        let comp = crate::project::comp(a);
        if comp.is_null() {
            return;
        }
        let comps: Option<&ae::AEGP_CompSuite12> =
            a.suite(ae::kAEGPCompSuite, ae::kAEGPCompSuiteVersion12 as u32);
        let streams: Option<&ae::AEGP_StreamSuite6> =
            a.suite(ae::kAEGPStreamSuite, ae::kAEGPStreamSuiteVersion6 as u32);
        let (Some(comps), Some(streams)) = (comps, streams) else {
            return;
        };
        let mut h = std::ptr::null_mut();
        let e = call!(comps, AEGP_GetNewCompMarkerStream(a.id(), comp, &mut h));
        a.note(
            "AEGP Comp Suite",
            "AEGP_GetNewCompMarkerStream",
            e,
            !h.is_null(),
        );
        if !h.is_null() {
            stream(a, s, "the comp's markers", h);
        }
        for (name, layer) in crate::project::layers(a) {
            let mut h = std::ptr::null_mut();
            let e = call!(
                streams,
                AEGP_GetNewLayerStream(a.id(), layer, ae::AEGP_LayerStream_MARKER as _, &mut h)
            );
            a.note(S, &format!("the marker stream of {name}"), e, !h.is_null());
            if !h.is_null() {
                stream(a, s, &format!("the markers of {name}"), h);
            }
        }
    }
}
