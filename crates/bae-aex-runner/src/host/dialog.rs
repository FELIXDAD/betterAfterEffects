//! Interactive selectors run on the main thread of a dedicated runner.

use super::*;
use bae_aex_host::ipc::{Dialog, DialogAction, DialogResult, ParamUi};
use bae_model::Value;

pub type Frames = Box<dyn FnMut(LayerTime, u32) -> Option<([u32; 2], Vec<u8>)> + Send>;

/// Native editors may request frames on worker threads. Each checkout owns
/// its pixels until check-in, even when multiple images are held at once.
pub(crate) struct Session {
    controls: bae_aex_host::ipc::ParamControls,
    frames: std::sync::Mutex<Frames>,
    buffers: std::sync::Mutex<std::collections::HashMap<usize, Vec<u8>>>,
}

impl Session {
    pub(crate) fn new(frames: Frames) -> Self {
        Self {
            controls: Default::default(),
            frames: std::sync::Mutex::new(frames),
            buffers: Default::default(),
        }
    }

    pub(crate) fn pixels(&self, time: LayerTime, scale: u32) -> Option<([u32; 2], Vec<u8>)> {
        let (size, bytes) = self.frames.lock().ok()?(time, scale)?;
        let [w, h] = size;
        let len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        (len > 0 && len == bytes.len()).then_some((size, bytes))
    }

    pub(super) fn checkout(&self, layer: LayerInfo, at: LayerTime) -> Option<ae::PF_LayerDef> {
        let comp_time = LayerTime {
            time: ((layer.start + at.seconds() * layer.stretch) * f64::from(at.scale)).round() as _,
            ..at
        };
        let ([width, height], mut pixels) = self.pixels(comp_time, 1)?;
        let world = World {
            width,
            height,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels: &mut pixels,
        }
        .layer();
        self.buffers
            .lock()
            .ok()?
            .insert(world.data as usize, pixels);
        Some(world)
    }

    pub(super) fn checkin(&self, data: usize) {
        if let Ok(mut buffers) = self.buffers.lock() {
            buffers.remove(&data);
        }
    }
}

#[cfg(windows)]
static OWNER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(windows)]
pub(super) fn owner() -> Option<*mut c_void> {
    let hwnd = OWNER.load(Ordering::Relaxed) as *mut c_void;
    // SAFETY: IsWindow checks an opaque handle even if the editor closed.
    (!hwnd.is_null() && unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindow(hwnd) } != 0)
        .then_some(hwnd)
}

#[cfg(windows)]
pub(crate) unsafe extern "C" fn main_hwnd(out: *mut c_void) -> ae::A_Err {
    // SAFETY: this suite takes the same HWND out pointer as get_platform_data.
    unsafe { get_platform_data(std::ptr::null_mut(), ae::PF_PlatData_MAIN_WND as _, out) }
}

#[cfg(target_os = "macos")]
fn activate() {
    use objc2::{class, msg_send, runtime::AnyObject};
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}
    // SAFETY: serve() runs on the process main thread. AppKit owns the
    // shared application. An accessory can present dialogs without a Dock icon.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![app, setActivationPolicy: 1isize];
        let _: () = msg_send![app, activateIgnoringOtherApps: true];
    }
}

fn ui(def: &ae::PF_ParamDef) -> ParamUi {
    // SAFETY: the selector or PF_UpdateParamUI caller owns the strings.
    let (choices, caption) = unsafe {
        match def.param_type {
            ae::PF_Param_POPUP => (
                Some(
                    c_str(def.u.pd.u.namesptr)
                        .split('|')
                        .map(String::from)
                        .collect(),
                ),
                None,
            ),
            ae::PF_Param_BUTTON => (None, Some(c_str(def.u.button_d.u.namesptr))),
            _ => (None, None),
        }
    };
    ParamUi {
        name: c_text(&def.name_do_not_use_directly),
        disabled: def.ui_flags & ae::PF_PUI_DISABLED as i32 != 0,
        hidden: def.ui_flags & ae::PF_PUI_INVISIBLE as i32 != 0,
        choices,
        caption,
    }
}

pub(crate) fn update(call: &mut Call, index: u32, def: &ae::PF_ParamDef) {
    if let Some(session) = &mut call.dialog
        && let Some(frame) = &call.frame
        && frame
            .defs
            .get(index as usize)
            .is_some_and(|d| d.param_type == def.param_type)
    {
        session.controls.insert(index, ui(def));
    }
}

/// Dynamic Stream edits are only allowed on this effect during an interaction.
pub(crate) fn control(call: &mut Call, i: usize) -> Option<&mut ParamUi> {
    let controls = &mut call.dialog.as_mut()?.controls;
    let def = call.frame.as_ref()?.defs.get(i)?;
    Some(controls.entry(i as u32).or_insert_with(|| ui(def)))
}

/// AEGP writes target the same parameter list as USER_CHANGED_PARAM.
pub(crate) fn set_stream(call: &mut Call, i: usize, v: &ae::AEGP_StreamVal2) -> Option<()> {
    call.dialog.as_ref()?;
    let def = call.frame.as_mut()?.defs.get_mut(i)?;
    // SAFETY: the stream's type selects the union member. Interactive
    // selectors use full resolution, as do AEGP points.
    let value = unsafe {
        match def.param_type {
            ae::PF_Param_SLIDER => ParamValue::Int(v.one_d as _),
            ae::PF_Param_FLOAT_SLIDER | ae::PF_Param_FIX_SLIDER | ae::PF_Param_ANGLE => {
                ParamValue::Float(v.one_d)
            }
            ae::PF_Param_CHECKBOX => ParamValue::Bool(v.one_d != 0.0),
            ae::PF_Param_POPUP => ParamValue::Choice(v.one_d as _),
            ae::PF_Param_COLOR => {
                let c = v.color;
                ParamValue::Color([c.redF, c.greenF, c.blueF, c.alphaF])
            }
            ae::PF_Param_POINT => ParamValue::Point([v.two_d.x, v.two_d.y]),
            ae::PF_Param_POINT_3D => ParamValue::Point3([v.three_d.x, v.three_d.y, v.three_d.z]),
            _ => return None,
        }
    };
    set_value(def, &value);
    // SAFETY: after setup the union stores change flags.
    unsafe { def.uu.change_flags |= ae::PF_ChangeFlag_CHANGED_VALUE as i32 };
    Some(())
}

fn restore(def: &mut ae::PF_ParamDef, u: &ParamUi, strings: &mut Vec<CString>) {
    for (flag, set) in [
        (ae::PF_PUI_DISABLED, u.disabled),
        (ae::PF_PUI_INVISIBLE, u.hidden),
    ] {
        if set {
            def.ui_flags |= flag as i32;
        } else {
            def.ui_flags &= !(flag as i32);
        }
    }
    let name = &mut def.name_do_not_use_directly;
    name.fill(0);
    let n = name.len() - 1;
    for (dst, b) in name[..n].iter_mut().zip(to_platform_text(&u.name)) {
        *dst = b as c_char;
    }
    let mut keep = |s: &str| {
        let owned = CString::new(to_platform_text(s)).unwrap_or_default();
        let ptr = owned.as_ptr();
        strings.push(owned);
        ptr
    };
    if def.param_type == ae::PF_Param_POPUP
        && let Some(items) = &u.choices
    {
        def.u.pd.num_choices = items.len() as _;
        def.u.pd.u.namesptr = keep(&items.join("|"));
    }
    if def.param_type == ae::PF_Param_BUTTON
        && let Some(label) = &u.caption
    {
        def.u.button_d.u.namesptr = keep(label);
    }
}

impl Module {
    /// Invoke one UI command. The parent must be available even during setup.
    pub fn dialog(
        plugin: &Path,
        effect: usize,
        dialog: Dialog,
        frames: Frames,
    ) -> Result<DialogResult, Error> {
        #[cfg(windows)]
        OWNER.store(dialog.owner, Ordering::Relaxed);
        #[cfg(target_os = "macos")]
        activate();
        let module = Self::load(plugin, effect)?;
        if dialog.action == DialogAction::About {
            let out = module.command(ae::PF_Cmd_ABOUT as u32, "ABOUT", &mut Call::default())?;
            return Ok(DialogResult {
                message: c_text(&out.return_msg),
                ..Default::default()
            });
        }
        let when = When {
            at: dialog.at,
            layer: dialog.layer,
            scale: 1.0,
            linear: false,
        };
        let size = layer_size(when.layer.bounds, false, [1, 1], 1.0);
        let instance = module.instance(1, &when, size)?;
        let result = module.interact(&instance, when, size, dialog, frames);
        module.forget(instance);
        result
    }

    fn interact(
        &self,
        instance: &Instance,
        when: When,
        [w, h]: [i32; 2],
        dialog: Dialog,
        frames: Frames,
    ) -> Result<DialogResult, Error> {
        if dialog.values.len() + 1 != self.params.len() {
            return Err(load_error("effect parameters changed since registration"));
        }
        let world = |pixels| World {
            width: w as u32,
            height: h as u32,
            depth: Depth::Eight,
            origin: [0, 0],
            pixels,
        };
        let mut call = self.frame_call(
            instance,
            when,
            &dialog.values,
            &mut world(&mut []),
            &mut [],
            &mut [],
            &dialog.comp,
            &dialog.context,
            &mut world(&mut []),
        )?;
        let frame = call.frame.as_mut().unwrap();
        // Interactive selectors carry geometry, not a render buffer.
        frame.input.data = std::ptr::null_mut();
        frame.output.data = std::ptr::null_mut();
        for (i, def) in frame.defs.iter_mut().enumerate() {
            // The same union holds the disk id during PARAMS_SETUP only.
            def.uu.change_flags = 0;
            if i == 0 || def.param_type == ae::PF_Param_LAYER {
                def.u.ld.data = std::ptr::null_mut();
            }
            if let Some(u) = dialog.controls.get(&(i as u32)) {
                restore(def, u, &mut call.strings);
            }
        }
        call.dialog = Some(Box::new(Session::new(frames)));
        let result = self.run_dialog(&mut call, when, dialog.action);
        self.end_frame(&mut call, result)
    }

    fn run_dialog(
        &self,
        call: &mut Call,
        when: When,
        action: DialogAction,
    ) -> Result<DialogResult, Error> {
        let mut data = self.frame_in_data(call, when);
        let frame = call.frame.as_mut().unwrap();
        let mut extra = ae::PF_UserChangedParamExtra { param_index: 0 };
        let (cmd, name, ptr) = match action {
            DialogAction::Button(i)
                if frame.defs.get(i as usize).is_some_and(|d| {
                    d.param_type == ae::PF_Param_BUTTON
                        && d.flags & ae::PF_ParamFlag_SUPERVISE as i32 != 0
                        && d.ui_flags & (ae::PF_PUI_DISABLED | ae::PF_PUI_INVISIBLE) as i32 == 0
                }) =>
            {
                extra.param_index = i as _;
                (
                    ae::PF_Cmd_USER_CHANGED_PARAM,
                    "USER_CHANGED_PARAM",
                    (&raw mut extra).cast(),
                )
            }
            DialogAction::Options if self.caps().has_dialog => {
                (ae::PF_Cmd_DO_DIALOG, "DO_DIALOG", std::ptr::null_mut())
            }
            _ => return Err(load_error("unavailable effect control")),
        };
        let before: Vec<_> = frame.defs.iter().map(ui).collect();
        let mut list: Vec<_> = frame
            .defs
            .iter_mut()
            .map(|d| d as *mut _)
            .chain([std::ptr::null_mut()])
            .collect();
        let out = match self.run(
            cmd as u32,
            name,
            &mut data,
            list.as_mut_ptr(),
            std::ptr::null_mut(),
            ptr,
        ) {
            Err(Error::Plugin { code, message, .. })
                if code == ae::PF_Interrupt_CANCEL as i32 && message.is_empty() =>
            {
                return Ok(DialogResult::default());
            }
            result => result?,
        };
        let mut result = DialogResult {
            message: c_text(&out.return_msg),
            ..Default::default()
        };
        // UPDATE_PARAMS_UI may only update cosmetics. Capture authored data first.
        for (i, def) in call.frame.as_ref().unwrap().defs.iter().enumerate().skip(1) {
            // SAFETY: after setup this union holds the change flags.
            if unsafe { def.uu.change_flags } & ae::PF_ChangeFlag_CHANGED_VALUE as i32 != 0
                && let Some(value) = self.edited_value(i, def)?
            {
                result.values.push((i as u32, value));
            }
        }
        if self.caps().send_update_params_ui {
            self.run(
                ae::PF_Cmd_UPDATE_PARAMS_UI as u32,
                "UPDATE_PARAMS_UI",
                &mut data,
                list.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )?;
        }
        for (i, def) in call.frame.as_ref().unwrap().defs.iter().enumerate().skip(1) {
            let index = i as u32;
            let after = call
                .dialog
                .as_mut()
                .unwrap()
                .controls
                .remove(&index)
                .unwrap_or_else(|| ui(def));
            if after != before[i] {
                result.controls.insert(index, after);
            }
        }
        Ok(result)
    }

    fn edited_value(&self, i: usize, def: &ae::PF_ParamDef) -> Result<Option<Value>, Error> {
        let u = &def.u;
        // SAFETY: read the member selected by the parameter type, flatten
        // arbitrary values before the frame's handles are disposed.
        unsafe {
            Ok(Some(match def.param_type {
                ae::PF_Param_SLIDER => Value::Int(i64::from(u.sd.value)),
                ae::PF_Param_FIX_SLIDER => Value::Float(unfixed(u.fd.value)),
                ae::PF_Param_FLOAT_SLIDER => Value::Float(u.fs_d.value),
                ae::PF_Param_ANGLE => Value::Float(unfixed(u.ad.value)),
                ae::PF_Param_CHECKBOX => Value::Bool(u.bd.value != 0),
                ae::PF_Param_POPUP => Value::Int(i64::from(u.pd.value)),
                ae::PF_Param_COLOR => {
                    let c = float_color(def);
                    Value::Color([c.red, c.green, c.blue, c.alpha].map(f64::from))
                }
                ae::PF_Param_POINT => Value::Vec2([unfixed(u.td.x_value), unfixed(u.td.y_value)]),
                ae::PF_Param_POINT_3D => Value::Vec3([
                    u.point3d_d.x_value,
                    u.point3d_d.y_value,
                    u.point3d_d.z_value,
                ]),
                ae::PF_Param_ARBITRARY_DATA => Value::Bytes(self.flatten(i, u.arb_d.value)?),
                _ => return Ok(None),
            }))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_owns_menu_text_and_restores_ui_flags() {
        // SAFETY: zeroed definition, initialized as a popup below.
        let mut param: ae::PF_ParamDef = unsafe { std::mem::zeroed() };
        param.param_type = ae::PF_Param_POPUP;
        let original = ParamUi {
            name: "Style".into(),
            disabled: true,
            hidden: false,
            choices: Some(vec!["First".into(), "(-".into(), "Last".into()]),
            caption: None,
        };
        let mut strings = Vec::new();
        restore(&mut param, &original, &mut strings);
        let captured = ui(&param);
        drop(strings);
        assert_eq!(captured, original);
        let mut updated = captured;
        updated.disabled = false;
        updated.hidden = true;
        updated.name = "New".into();
        let mut strings = Vec::new();
        restore(&mut param, &updated, &mut strings);
        assert_eq!(ui(&param), updated);
        // SAFETY: the definition is a popup.
        let num_choices = unsafe { param.u.pd.num_choices };
        assert_eq!(num_choices, 3);
    }
}
