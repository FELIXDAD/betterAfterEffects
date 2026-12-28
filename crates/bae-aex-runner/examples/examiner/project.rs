//! What a plug-in asks of comps and layers, and changes in them, outside the picture:
//! lights, the switches of a comp and of a layer.

use std::ffi::c_char;

use after_effects_sys as ae;

use crate::{Ask, call};

/// # Safety
/// Called in a command or the idle hook of an AE host.
pub unsafe fn ask(a: &Ask) {
    // SAFETY: as the caller says.
    unsafe {
        display(a);
        lights(a);
        // (Asked for them while it draws, After Effects ends.)
        if !a.is("SMART_") {
            switches(a);
        }
        qualities(a);
    }
}

/// The name of the comp that is open, for the idle hook.
///
/// # Safety
/// As [`ask`].
pub unsafe fn open_comp(a: &Ask) -> String {
    // SAFETY: the host's suites; out values are locals.
    unsafe {
        let items: Option<&ae::AEGP_ItemSuite9> =
            a.suite(ae::kAEGPItemSuite, ae::kAEGPItemSuiteVersion9 as u32);
        let (mut item, mut name) = (std::ptr::null_mut(), std::ptr::null_mut());
        let Some(items) = items else {
            return String::new();
        };
        if call!(items, AEGP_GetActiveItem(&mut item)) != 0 || item.is_null() {
            return String::new();
        }
        call!(items, AEGP_GetItemName(a.id(), item, &mut name));
        a.text(name)
    }
}

/// The comp of the effect's layer; in idle time the one that is open.
///
/// # Safety
/// As [`ask`].
pub unsafe fn comp(a: &Ask) -> ae::AEGP_CompH {
    let mut comp = std::ptr::null_mut();
    if a.is("GLOBAL_SETUP") {
        return comp;
    }
    // SAFETY: the host's suites; out values are locals.
    unsafe {
        if a.i.is_null() {
            let items: Option<&ae::AEGP_ItemSuite9> =
                a.suite(ae::kAEGPItemSuite, ae::kAEGPItemSuiteVersion9 as u32);
            let comps: Option<&ae::AEGP_CompSuite12> =
                a.suite(ae::kAEGPCompSuite, ae::kAEGPCompSuiteVersion12 as u32);
            let (Some(items), Some(comps)) = (items, comps) else {
                return comp;
            };
            let mut item = std::ptr::null_mut();
            call!(items, AEGP_GetActiveItem(&mut item));
            if !item.is_null() {
                call!(comps, AEGP_GetCompFromItem(item, &mut comp));
            }
            return comp;
        }
        let own: Option<&ae::AEGP_PFInterfaceSuite1> = a.suite(ae::kAEGPPFInterfaceSuite, 1);
        let layers: Option<&ae::AEGP_LayerSuite9> =
            a.suite(ae::kAEGPLayerSuite, ae::kAEGPLayerSuiteVersion9 as u32);
        let (Some(own), Some(layers)) = (own, layers) else {
            return comp;
        };
        let mut layer = std::ptr::null_mut();
        call!(own, AEGP_GetEffectLayer((*a.i).effect_ref, &mut layer));
        if !layer.is_null() {
            call!(layers, AEGP_GetLayerParentComp(layer, &mut comp));
        }
        comp
    }
}

/// The comp's layers and what they are called, the top one first.
///
/// # Safety
/// As [`ask`].
pub unsafe fn layers(a: &Ask) -> Vec<(String, ae::AEGP_LayerH)> {
    let mut out = Vec::new();
    // SAFETY: the host's suites; out values are locals.
    unsafe {
        let comp = comp(a);
        let suite: Option<&ae::AEGP_LayerSuite9> =
            a.suite(ae::kAEGPLayerSuite, ae::kAEGPLayerSuiteVersion9 as u32);
        let (Some(s), false) = (suite, comp.is_null()) else {
            return out;
        };
        let mut n = 0;
        call!(s, AEGP_GetCompNumLayers(comp, &mut n));
        for i in 0..n {
            let mut layer = std::ptr::null_mut();
            call!(s, AEGP_GetCompLayerByIndex(comp, i, &mut layer));
            if layer.is_null() {
                continue;
            }
            let (mut own, mut source) = (std::ptr::null_mut(), std::ptr::null_mut());
            call!(s, AEGP_GetLayerName(a.id(), layer, &mut own, &mut source));
            let (own, source) = (a.text(own), a.text(source));
            out.push((if own.len() > 2 { own } else { source }, layer));
        }
    }
    out
}

/// How the project shows time, and its depth.
unsafe fn display(a: &Ask) {
    const S: &str = "AEGP Proj Suite";
    // SAFETY: the host's suite; out values are locals.
    unsafe {
        let suite: Option<&ae::AEGP_ProjSuite6> =
            a.suite(ae::kAEGPProjSuite, ae::kAEGPProjSuiteVersion6 as u32);
        let Some(s) = suite else { return };
        let mut p = std::ptr::null_mut();
        if call!(s, AEGP_GetProjectByIndex(0, &mut p)) != 0 {
            return;
        }
        let is = |about: &str| {
            let mut t: ae::AEGP_TimeDisplay3 = std::mem::zeroed();
            let e = call!(s, AEGP_GetProjectTimeDisplay(p, &mut t));
            let bytes = std::slice::from_raw_parts((&raw const t).cast::<u8>(), size_of_val(&t));
            a.note(
                S,
                &format!("AEGP_GetProjectTimeDisplay {about}"),
                e,
                format!("{bytes:?}"),
            );
            let mut depth = -7;
            let e = call!(s, AEGP_GetProjectBitDepth(p, &mut depth));
            a.note(S, &format!("AEGP_GetProjectBitDepth {about}"), e, depth);
            t
        };
        let was = is("");
        if a.is("USER_CHANGED_PARAM 10") {
            let mut t = was;
            t.display_mode = ae::AEGP_TimeDisplay_FRAMES as _;
            let e = call!(s, AEGP_SetProjectTimeDisplay(p, &t));
            a.note(S, "AEGP_SetProjectTimeDisplay frames", e, "");
            is("set to frames");
            call!(s, AEGP_SetProjectTimeDisplay(p, &was));
            for depth in [1, 2, 0, 7] {
                let e = call!(s, AEGP_SetProjectBitDepth(p, depth));
                a.note(S, &format!("AEGP_SetProjectBitDepth {depth}"), e, "");
                is(&format!("set to depth {depth}"));
            }
        }
    }
}

unsafe fn lights(a: &Ask) {
    const S: &str = "AEGP Light Suite";
    // SAFETY: the host's suites; out values are locals.
    unsafe {
        let suite: Option<&ae::AEGP_LightSuite3> =
            a.suite(ae::kAEGPLightSuite, ae::kAEGPLightSuiteVersion3 as u32);
        let Some(s) = suite else { return };
        let all = layers(a);
        let named = |h: ae::AEGP_LayerH| {
            let found = all.iter().find(|(_, other)| *other == h);
            found.map_or("none".to_owned(), |(name, _)| name.clone())
        };
        for (name, layer) in &all {
            let mut kind = 77;
            let e = call!(s, AEGP_GetLightType(*layer, &mut kind));
            a.note(S, &format!("AEGP_GetLightType of {name}"), e, kind as i32);
            let mut source = std::ptr::null_mut();
            let e = call!(s, AEGP_GetLightSource(*layer, &mut source));
            a.note(
                S,
                &format!("AEGP_GetLightSource of {name}"),
                e,
                named(source),
            );
        }
        if !a.is("USER_CHANGED_PARAM 1") && !a.is("idle") && !a.is("SMART_RENDER 2 ") {
            return;
        }
        let light = |what: &str| all.iter().find(|(n, _)| n.contains(what)).map(|(_, h)| *h);
        if let Some(h) = light("changed light") {
            for kind in [0, 1, 3, 4, 2, 5, -1] {
                let e = call!(s, AEGP_SetLightType(h, kind as _));
                let mut is = 77;
                call!(s, AEGP_GetLightType(h, &mut is));
                a.note(S, &format!("AEGP_SetLightType {kind}"), e, is as i32);
            }
        }
        if let (Some(h), Some(to)) = (light("environment"), light("still")) {
            for (to, about) in [
                (to, "another layer"),
                (h, "itself"),
                (std::ptr::null_mut(), "none"),
            ] {
                let e = call!(s, AEGP_SetLightSource(h, to));
                let mut is = std::ptr::null_mut();
                call!(s, AEGP_GetLightSource(h, &mut is));
                a.note(S, &format!("AEGP_SetLightSource {about}"), e, named(is));
            }
        }
    }
}

unsafe fn switches(a: &Ask) {
    const S: &str = "AEGP Comp Suite";
    // SAFETY: the host's suite; out values are locals.
    unsafe {
        let suite: Option<&ae::AEGP_CompSuite12> =
            a.suite(ae::kAEGPCompSuite, ae::kAEGPCompSuiteVersion12 as u32);
        let comp = comp(a);
        let (Some(s), false) = (suite, comp.is_null()) else {
            return;
        };
        let shows = |about: &str| {
            let (mut names, mut modes) = (9, 9);
            let e = call!(s, AEGP_GetShowLayerNameOrSourceName(comp, &mut names));
            a.note(
                S,
                &format!("AEGP_GetShowLayerNameOrSourceName {about}"),
                e,
                names,
            );
            let e = call!(s, AEGP_GetShowBlendModes(comp, &mut modes));
            a.note(S, &format!("AEGP_GetShowBlendModes {about}"), e, modes);
        };
        shows("");
        if a.may_change() {
            for on in [1, 0] {
                let e = call!(s, AEGP_SetShowLayerNameOrSourceName(comp, on));
                a.note(S, &format!("AEGP_SetShowLayerNameOrSourceName {on}"), e, "");
                let e = call!(s, AEGP_SetShowBlendModes(comp, on));
                a.note(S, &format!("AEGP_SetShowBlendModes {on}"), e, "");
                shows(&format!("set to {on}"));
            }
        }
    }
}

unsafe fn qualities(a: &Ask) {
    const S: &str = "AEGP Layer Suite";
    // SAFETY: the host's suite; out values are locals.
    unsafe {
        let suite: Option<&ae::AEGP_LayerSuite9> =
            a.suite(ae::kAEGPLayerSuite, ae::kAEGPLayerSuiteVersion9 as u32);
        let Some(s) = suite else { return };
        let all = layers(a);
        let is = |about: &str, name: &str, layer: ae::AEGP_LayerH| {
            let (mut q, mut sampling) = (-7, -7);
            let e = call!(s, AEGP_GetLayerQuality(layer, &mut q));
            a.note(S, &format!("AEGP_GetLayerQuality of {name} {about}"), e, q);
            let e = call!(s, AEGP_GetLayerSamplingQuality(layer, &mut sampling));
            a.note(
                S,
                &format!("AEGP_GetLayerSamplingQuality of {name} {about}"),
                e,
                sampling,
            );
            let mut mode: ae::AEGP_LayerTransferMode = std::mem::zeroed();
            let e = call!(s, AEGP_GetLayerTransferMode(layer, &mut mode));
            a.note(
                S,
                &format!("AEGP_GetLayerTransferMode of {name} {about}"),
                e,
                format!("{} {} {}", mode.mode, mode.flags, mode.track_matte),
            );
            let mut heard = 9 as ae::A_Boolean;
            let e = call!(s, AEGP_IsLayerAudioReallyOn(layer, &mut heard));
            a.note(
                S,
                &format!("AEGP_IsLayerAudioReallyOn of {name} {about}"),
                e,
                heard,
            );
        };
        for (name, layer) in &all {
            is("", name, *layer);
            let mut numbers = Vec::new();
            for (value, scale) in [(0, 1), (1, 25), (1, 1), (1, 1)] {
                let (t, mut n) = (ae::A_Time { value, scale }, -7);
                let e = call!(s, AEGP_GetLayerDancingRandValue(*layer, &t, &mut n));
                a.note(
                    S,
                    &format!("AEGP_GetLayerDancingRandValue of {name}"),
                    e,
                    "",
                );
                numbers.push(n);
            }
            // (Which numbers they are is nobody's business.)
            let differ = numbers[0] != numbers[1] && numbers[1] != numbers[2];
            a.note(
                S,
                &format!("AEGP_GetLayerDancingRandValue of {name}, its numbers"),
                0,
                format!(
                    "differ {differ}, again the same {}",
                    numbers[2] == numbers[3]
                ),
            );
        }
        let changed = all.iter().find(|(n, _)| n.contains("changed layer"));
        let Some((name, layer)) = changed.filter(|_| a.may_change() || a.is("SMART_RENDER 2 "))
        else {
            return;
        };
        for q in [0, 1, 2, 3, -1] {
            let e = call!(s, AEGP_SetLayerQuality(*layer, q));
            a.note(S, &format!("AEGP_SetLayerQuality {q}"), e, "");
            is(&format!("quality {q}"), name, *layer);
        }
        for q in [1, 0, 2] {
            let e = call!(s, AEGP_SetLayerSamplingQuality(*layer, q));
            a.note(S, &format!("AEGP_SetLayerSamplingQuality {q}"), e, "");
            is(&format!("sampling {q}"), name, *layer);
        }
        let modes = [
            (ae::PF_Xfer_MULTIPLY as i64, 0, 0),
            (ae::PF_Xfer_DISSOLVE as i64, 2, 0),
            (ae::PF_Xfer_SCREEN as i64, 1, 0),
            (ae::PF_Xfer_ADD as i64, 0, 1),
            (ae::PF_Xfer_OVERLAY as i64, 0, 4),
            (ae::PF_Xfer_COLOR_DODGE2 as i64, 0, 0),
            (ae::PF_Xfer_IN_FRONT as i64, 0, 0),
            (99, 0, 0),
        ];
        for (mode, flags, matte) in modes {
            let to = ae::AEGP_LayerTransferMode {
                mode: mode as _,
                flags: flags as _,
                track_matte: matte as _,
            };
            let e = call!(s, AEGP_SetLayerTransferMode(*layer, &to));
            a.note(
                S,
                &format!("AEGP_SetLayerTransferMode {mode} {flags} {matte}"),
                e,
                "",
            );
            is(&format!("mode {mode} {flags} {matte}"), name, *layer);
        }
        // What the script can see of it.
        let utility: Option<&ae::AEGP_UtilitySuite6> =
            a.suite(ae::kAEGPUtilitySuite, ae::kAEGPUtilitySuiteVersion6 as u32);
        if let Some(u) = utility.filter(|_| a.may_change()) {
            let (mut said, mut error) = (std::ptr::null_mut(), std::ptr::null_mut());
            let script = c"var c = app.project.activeItem, t = []; if (c instanceof CompItem) for (var i = 1; i <= c.numLayers; i++) t.push(c.layer(i).name + ' ' + c.layer(i).quality + ' ' + c.layer(i).blendingMode); t.join('; ')";
            let script: *const c_char = script.as_ptr();
            let e = call!(
                u,
                AEGP_ExecuteScript(a.id(), script, 0, &mut said, &mut error)
            );
            let narrow = |h: ae::AEGP_MemHandle| match h.is_null() {
                true => "none".to_owned(),
                false => String::from_utf8_lossy(&a.bytes(h))
                    .trim_end_matches('\0')
                    .to_owned(),
            };
            a.note(
                "AEGP Utility Suite",
                "AEGP_ExecuteScript about the layers",
                e,
                format!("{} {}", narrow(said), narrow(error)),
            );
        }
    }
}
