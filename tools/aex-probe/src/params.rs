//! The probe's parameters. A group may add its own at the end of [`add`]: the
//! ids stay what they are, so that scenes made earlier still open.

use after_effects_sys as ae;

use crate::Moment;

/// Their places in the list (the input layer is 0).
pub const CASE: usize = 1;
pub const LAYER: usize = 2;
pub const POINT: usize = 3;
pub const ANGLE: usize = 4;
pub const COLOR: usize = 5;
pub const CHECKBOX: usize = 6;
pub const POPUP: usize = 7;
pub const FLOAT: usize = 8;
pub const PATH: usize = 14;
pub const DATA: usize = 18;

/// How many there are, the input layer too: `in_data` does not say it (0 in AE).
pub static COUNT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

/// PARAMS_SETUP.
pub fn add(m: &mut Moment<'_>) {
    let add_param = m.i.inter.add_param.expect("a host has it");
    let effect = m.i.effect_ref;
    let mut count = 1;
    let mut add = |name: &str, kind: i64, fill: &dyn Fn(&mut ae::PF_ParamDef)| {
        // SAFETY: all-zero is a definition; the union's member is the kind's.
        unsafe {
            let mut def: ae::PF_ParamDef = std::mem::zeroed();
            def.uu.id = count;
            def.param_type = kind as _;
            for (to, from) in def.name_do_not_use_directly.iter_mut().zip(name.bytes()) {
                *to = from as _;
            }
            fill(&mut def);
            add_param(effect, -1, &mut def);
        }
        count += 1;
    };
    // SAFETY: each writes the member of its kind.
    unsafe {
        add("Case", ae::PF_Param_SLIDER as i64, &|p| {
            let s = &mut p.u.sd;
            (s.valid_min, s.valid_max, s.slider_min, s.slider_max) = (0, 1000, 0, 100);
        });
        add("Layer", ae::PF_Param_LAYER as i64, &|p| p.u.ld.dephault = 0);
        add("Point", ae::PF_Param_POINT as i64, &|p| {
            (p.u.td.x_dephault, p.u.td.y_dephault) = (25 << 16, 75 << 16);
        });
        add("Angle", ae::PF_Param_ANGLE as i64, &|p| {
            p.u.ad.dephault = 30 << 16
        });
        add("Color", ae::PF_Param_COLOR as i64, &|p| {
            p.u.cd.dephault = ae::PF_Pixel {
                alpha: 255,
                red: 200,
                green: 100,
                blue: 50,
            };
            p.u.cd.value = p.u.cd.dephault;
        });
        add("Checkbox", ae::PF_Param_CHECKBOX as i64, &|p| {
            p.u.bd.dephault = 1;
            p.u.bd.value = 1;
            p.u.bd.u.nameptr = c"On".as_ptr();
        });
        add("Popup", ae::PF_Param_POPUP as i64, &|p| {
            (p.u.pd.num_choices, p.u.pd.dephault, p.u.pd.value) = (3, 2, 2);
            p.u.pd.u.namesptr = c"One|Two|Three".as_ptr();
        });
        add("Float", ae::PF_Param_FLOAT_SLIDER as i64, &|p| {
            let s = &mut p.u.fs_d;
            (s.valid_min, s.valid_max, s.slider_min, s.slider_max) = (-1000.0, 1000.0, 0.0, 100.0);
            (s.dephault, s.value, s.precision) = (12.5, 12.5, 2);
        });
        add("Fixed", ae::PF_Param_FIX_SLIDER as i64, &|p| {
            let s = &mut p.u.fd;
            (s.valid_min, s.valid_max, s.slider_min, s.slider_max) = (0, 100 << 16, 0, 50 << 16);
            (s.dephault, s.value, s.precision, s.display_flags) = (5 << 15, 5 << 15, 1, 1);
        });
        add("Topic", ae::PF_Param_GROUP_START as i64, &|_| {});
        add("Point 3D", ae::PF_Param_POINT_3D as i64, &|p| {
            let t = &mut p.u.point3d_d;
            (t.x_dephault, t.y_dephault, t.z_dephault) = (50.0, 25.0, 10.0);
        });
        add("Still", ae::PF_Param_SLIDER as i64, &|p| {
            let s = &mut p.u.sd;
            (s.valid_min, s.valid_max, s.slider_min, s.slider_max) = (-5, 5, -5, 5);
            (s.dephault, s.value) = (3, 3);
            p.flags = (ae::PF_ParamFlag_CANNOT_TIME_VARY | ae::PF_ParamFlag_SUPERVISE) as _;
        });
        add("", ae::PF_Param_GROUP_END as i64, &|_| {});
        add("Path", ae::PF_Param_PATH as i64, &|p| {
            p.u.path_d.dephault = 0
        });
        add("Button", ae::PF_Param_BUTTON as i64, &|p| {
            p.u.button_d.u.namesptr = c"Press".as_ptr();
            p.flags = ae::PF_ParamFlag_SUPERVISE as _;
        });
        add("Hidden", ae::PF_Param_SLIDER as i64, &|p| {
            p.u.sd.valid_max = 9;
            p.u.sd.slider_max = 9;
            p.ui_flags = ae::PF_PUI_INVISIBLE as _;
        });
        let [drawn, data] = crate::groups::events::definitions(m.i);
        add("Drawn", drawn.param_type as i64, &|p| {
            (p.ui_flags, p.ui_width, p.ui_height) =
                (drawn.ui_flags, drawn.ui_width, drawn.ui_height);
        });
        add("Data", data.param_type as i64, &|p| {
            (p.ui_flags, p.ui_width, p.ui_height) = (data.ui_flags, data.ui_width, data.ui_height);
            p.u.arb_d = data.u.arb_d;
        });
        // AE keeps pictures from one run to the next: another number, another picture.
        add("Salt", ae::PF_Param_FLOAT_SLIDER as i64, &|p| {
            (p.u.fs_d.valid_max, p.u.fs_d.slider_max) = (1e6, 1e6);
            p.ui_flags = ae::PF_PUI_INVISIBLE as _;
        });
    }
    COUNT.store(count, std::sync::atomic::Ordering::Relaxed);
    m.o.num_params = count;
}
