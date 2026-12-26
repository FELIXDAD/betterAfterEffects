//! Interactive selectors run on the main thread of a dedicated runner.

use super::*;
use bae_aex_host::ipc::{Dialog, DialogAction, DialogResult, ParamUi};
use bae_aex_host::ui::Rgba;
use bae_model::Value;

pub type Frames = Box<dyn FnMut(LayerTime, u32) -> Option<([u32; 2], Vec<u8>)> + Send>;

/// See `bae_aex_host::ipc::PickColor`.
pub type Pick = Box<dyn FnMut(&str, Rgba) -> Option<Rgba> + Send>;

/// What a plug-in may ask BAE for while the user does something with it.
pub struct Asks {
    /// The effect's input.
    pub frames: Frames,
    /// A colour.
    pub pick: Pick,
}

impl Asks {
    /// For a question no pixels and no windows belong to.
    pub fn none() -> Self {
        Asks {
            frames: Box::new(|_, _| None),
            pick: Box::new(|_, _| None),
        }
    }
}

/// Native editors may request frames on worker threads. Each checkout owns
/// its pixels until check-in, even when multiple images are held at once.
pub(crate) struct Session {
    controls: bae_aex_host::ipc::ParamControls,
    frames: std::sync::Mutex<Frames>,
    pick: std::sync::Mutex<Pick>,
    /// Where the pointer is.
    pointer: ae::PF_Point,
    buffers: std::sync::Mutex<std::collections::HashMap<usize, Vec<u8>>>,
}

impl Session {
    pub(crate) fn new(asks: Asks) -> Self {
        Self {
            controls: Default::default(),
            frames: std::sync::Mutex::new(asks.frames),
            pick: std::sync::Mutex::new(asks.pick),
            pointer: ae::PF_Point { h: 0, v: 0 },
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
        let ([width, height], packed) = self.pixels(comp_time, 1)?;
        let mut pixels = vec![0; Depth::Eight.world_bytes(width, height)];
        let rows = pixels.chunks_exact_mut(Depth::Eight.row_bytes(width));
        for (to, from) in rows.zip(packed.chunks_exact(width as usize * 4)) {
            to[..from.len()].copy_from_slice(from);
        }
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

/// The user picks a colour for the plug-in: `None` if they cancel.
pub(crate) fn pick(title: &str, color: Rgba) -> Option<Rgba> {
    // SAFETY: asked by the plug-in, during its command.
    let session = unsafe { running() }?.dialog.as_deref()?;
    let mut pick = session.pick.lock().ok()?;
    pick(title, color)
}

/// Where the pointer is during an event.
pub(crate) fn pointer() -> Option<ae::PF_Point> {
    // SAFETY: as in `pick`.
    Some(unsafe { running() }?.dialog.as_deref()?.pointer)
}

#[cfg(windows)]
pub(super) static OWNER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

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

/// An application that can show windows, without an icon in the Dock.
#[cfg(target_os = "macos")]
pub(super) fn application() -> *mut objc2::runtime::AnyObject {
    use objc2::{class, msg_send};
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}
    // SAFETY: serve() runs on the process main thread. AppKit owns the
    // shared application.
    unsafe {
        let app = msg_send![class!(NSApplication), sharedApplication];
        let _: bool = msg_send![app, setActivationPolicy: 1isize];
        app
    }
}

/// Its windows come to the front.
#[cfg(target_os = "macos")]
pub(super) fn activate() {
    let app = application();
    // SAFETY: as in `application`.
    unsafe {
        let _: () = objc2::msg_send![app, activateIgnoringOtherApps: true];
    }
}

pub(super) fn ui(def: &ae::PF_ParamDef) -> ParamUi {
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
    /// The effect, loaded for one UI command ([`Self::answer`]) in window `owner`: the
    /// parent must be available even during setup.
    pub fn for_dialog(plugin: &Path, effect: usize, owner: usize) -> Result<Self, Error> {
        #[cfg(windows)]
        OWNER.store(owner, Ordering::Relaxed);
        #[cfg(not(windows))]
        let _ = owner;
        #[cfg(target_os = "macos")]
        activate();
        Self::load(plugin, effect)
    }

    /// Runs a UI command of the effect.
    pub fn answer(&self, dialog: Dialog, asks: Asks) -> Result<DialogResult, Error> {
        if dialog.action == DialogAction::About {
            let out = self.command(ae::PF_Cmd_ABOUT as u32, "ABOUT", &mut Call::default())?;
            return Ok(DialogResult {
                message: c_text(&out.return_msg),
                ..Default::default()
            });
        }
        let (when, size) = Self::when_of(&dialog);
        let mut instance = self.instance(1, &when, size, &dialog.context.kept)?;
        if dialog.action == DialogAction::New {
            let kept = self.flattened(&mut instance);
            self.forget(instance);
            return Ok(DialogResult {
                kept: kept?.map(bae_aex_host::ipc::KeptData),
                ..Default::default()
            });
        }
        if dialog.action == DialogAction::Watermark {
            let marks = self
                .interactive_call(&instance, when, size, &dialog, asks)
                .and_then(|mut call| {
                    let marks = self.marks_output(&mut call, when);
                    self.end_frame(&mut call, marks)
                });
            self.forget(instance);
            return Ok(DialogResult {
                watermarked: marks?,
                ..Default::default()
            });
        }
        // Which controls to show is no change.
        let watched = dialog.action != DialogAction::Update;
        let before = watched.then(|| self.flattened(&mut instance));
        let mut result = self
            .interactive_call(&instance, when, size, &dialog, asks)
            .and_then(|mut call| {
                let result = self.run_dialog(&mut call, when, dialog.action);
                instance.sequence = call.sequence;
                self.end_frame(&mut call, result)
            });
        if let (Some(Ok(before)), Ok(result)) = (before, &mut result) {
            let edited = !result.values.is_empty();
            result.kept = self.changed(&mut instance, &before, edited);
        }
        self.forget(instance);
        result
    }

    /// Whether there is a watermark on the output now: what it said at its setup, unless it
    /// answers that at any time (QUERY_DYNAMIC_FLAGS).
    fn marks_output(&self, call: &mut Call, when: When) -> Result<bool, Error> {
        let caps = self.caps();
        if !caps.query_dynamic_flags {
            return Ok(caps.output_is_watermarked);
        }
        let mut data = self.frame_in_data(call, when);
        let defs = &mut call.frame.as_mut().expect("of a frame").defs;
        let end = std::ptr::null_mut();
        let mut list: Vec<_> = defs.iter_mut().map(|d| d as *mut _).chain([end]).collect();
        // SAFETY: all-zero is a valid PF_OutData.
        let mut out: ae::PF_OutData = unsafe { std::mem::zeroed() };
        (out.out_flags, out.out_flags2) = (self.out_flags as _, self.out_flags2 as _);
        let none = std::ptr::null_mut();
        let out = self.run_with(
            ae::PF_Cmd_QUERY_DYNAMIC_FLAGS as u32,
            "QUERY_DYNAMIC_FLAGS",
            &mut data,
            list.as_mut_ptr(),
            none,
            none.cast(),
            out,
        )?;
        Ok(out.out_flags2 as u32 & ae::PF_OutFlag2_OUTPUT_IS_WATERMARKED as u32 != 0)
    }

    /// When it happens, and the size of the effect's input.
    pub(super) fn when_of(dialog: &Dialog) -> (When, [i32; 2]) {
        let when = When {
            at: dialog.at,
            layer: dialog.layer,
            scale: 1.0,
            linear: false,
            asked: None,
        };
        (when, layer_size(when.layer.bounds, false, [1, 1], 1.0))
    }

    /// The call of a command that is not about a frame.
    pub(super) fn interactive_call(
        &self,
        instance: &Instance,
        when: When,
        [w, h]: [i32; 2],
        dialog: &Dialog,
        asks: Asks,
    ) -> Result<Call, Error> {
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
        let mut session = Session::new(asks);
        if let DialogAction::Event(event) = dialog.action {
            session.pointer = events::point(event.point);
        }
        call.dialog = Some(Box::new(session));
        Ok(call)
    }

    fn run_dialog(
        &self,
        call: &mut Call,
        when: When,
        action: DialogAction,
    ) -> Result<DialogResult, Error> {
        let mut data = self.frame_in_data(call, when);
        let frame = call.frame.as_mut().unwrap();
        let changed = |i: u32| {
            (
                ae::PF_Cmd_USER_CHANGED_PARAM,
                "USER_CHANGED_PARAM",
                ae::PF_UserChangedParamExtra {
                    param_index: i as _,
                },
            )
        };
        let command = match action {
            DialogAction::Button(i)
                if frame.defs.get(i as usize).is_some_and(|d| {
                    d.param_type == ae::PF_Param_BUTTON
                        && d.flags & ae::PF_ParamFlag_SUPERVISE as i32 != 0
                        && d.ui_flags & (ae::PF_PUI_DISABLED | ae::PF_PUI_INVISIBLE) as i32 == 0
                }) =>
            {
                Some(changed(i))
            }
            DialogAction::Changed(i)
                if frame
                    .defs
                    .get(i as usize)
                    .is_some_and(|d| d.flags & ae::PF_ParamFlag_SUPERVISE as i32 != 0) =>
            {
                Some(changed(i))
            }
            DialogAction::Update | DialogAction::New | DialogAction::Watermark => None,
            DialogAction::Options if self.caps().has_dialog => Some((
                ae::PF_Cmd_DO_DIALOG,
                "DO_DIALOG",
                ae::PF_UserChangedParamExtra { param_index: 0 },
            )),
            _ => return Err(load_error("unavailable effect control")),
        };
        let before: Vec<_> = frame.defs.iter().map(ui).collect();
        let mut list: Vec<_> = frame
            .defs
            .iter_mut()
            .map(|d| d as *mut _)
            .chain([std::ptr::null_mut()])
            .collect();
        let mut result = DialogResult::default();
        if let Some((cmd, name, mut extra)) = command {
            let extra = match cmd {
                ae::PF_Cmd_DO_DIALOG => std::ptr::null_mut(),
                _ => (&raw mut extra).cast(),
            };
            let out = match self.run(
                cmd as u32,
                name,
                &mut data,
                list.as_mut_ptr(),
                std::ptr::null_mut(),
                extra,
            ) {
                Err(Error::Plugin { code, message, .. })
                    if code == ae::PF_Interrupt_CANCEL as i32 && message.is_empty() =>
                {
                    return Ok(DialogResult::default());
                }
                result => result?,
            };
            result.message = c_text(&out.return_msg);
            if !out.sequence_data.is_null() {
                call.sequence = out.sequence_data;
                data.sequence_data = out.sequence_data;
            }
        }
        // UPDATE_PARAMS_UI may only update cosmetics. Capture authored data first.
        result.values = self.edited(call)?;
        self.update_params_ui(&mut data, &mut list)?;
        result.controls = Self::changed_controls(call, &before);
        Ok(result)
    }

    /// The values the plug-in changed.
    pub(super) fn edited(&self, call: &Call) -> Result<Vec<(u32, Value)>, Error> {
        let mut values = Vec::new();
        for (i, def) in call.frame.as_ref().unwrap().defs.iter().enumerate().skip(1) {
            // SAFETY: after setup this union holds the change flags.
            if unsafe { def.uu.change_flags } & ae::PF_ChangeFlag_CHANGED_VALUE as i32 != 0
                && let Some(value) = self.edited_value(i, def)?
            {
                values.push((i as u32, value));
            }
        }
        Ok(values)
    }

    /// Asks which controls to show, if the plug-in wants to say.
    pub(super) fn update_params_ui(
        &self,
        data: &mut ae::PF_InData,
        params: &mut [*mut ae::PF_ParamDef],
    ) -> Result<(), Error> {
        if self.caps().send_update_params_ui {
            self.run(
                ae::PF_Cmd_UPDATE_PARAMS_UI as u32,
                "UPDATE_PARAMS_UI",
                data,
                params.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )?;
        }
        Ok(())
    }

    /// The controls that are not as `before`.
    pub(super) fn changed_controls(
        call: &mut Call,
        before: &[ParamUi],
    ) -> bae_aex_host::ipc::ParamControls {
        let mut controls = bae_aex_host::ipc::ParamControls::new();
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
                controls.insert(index, after);
            }
        }
        controls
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
pub(super) mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// The effect `entry` as if it were a plug-in's.
    pub(in crate::host) fn set_up(name: &str, entry: EntryPoint) -> Module {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let process = std::process::id();
        let dir = std::env::temp_dir().join(format!("bae-aex-{name}-{process}-{number}"));
        let path = dir.join(format!("{name}.plugin"));
        bae_aex_host::testing::effect_bundle(&path, name, name, 1);
        let descriptor = read_plugin(&path).unwrap().effects[0].clone();
        std::fs::remove_dir_all(dir).unwrap();
        #[cfg(unix)]
        let this = libloading::os::unix::Library::this();
        #[cfg(windows)]
        let this = libloading::os::windows::Library::this().unwrap();
        Module::set_up(entry, descriptor, this.into()).unwrap()
    }

    /// `action` on a small layer, with the parameters at `values`.
    pub(in crate::host) fn dialog(action: DialogAction, values: Vec<ParamValue>) -> Dialog {
        Dialog {
            action,
            instance: 1,
            owner: 0,
            at: FrameTime {
                time: 0,
                step: 1,
                scale: 30,
            },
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
                bounds: [0.0, 0.0, 64.0, 32.0],
                comp_background: [0.0; 3],
                to_world: None,
                kind: LayerKind::Av,
                id: 1,
            },
            values,
            controls: Default::default(),
            comp: Vec::new(),
            context: FrameContext::default(),
        }
    }

    /// An effect with a preset menu (1, watched) that sets slider 2 to ten times
    /// its choice, and shows slider 3 only with the second preset.
    unsafe extern "C" fn presets(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        params: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags = ae::PF_OutFlag_SEND_UPDATE_PARAMS_UI as _;
                }
                c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                    let add = i.inter.add_param.unwrap();
                    let mut menu: ae::PF_ParamDef = std::mem::zeroed();
                    menu.param_type = ae::PF_Param_POPUP;
                    menu.flags = ae::PF_ParamFlag_SUPERVISE as _;
                    menu.u.pd.num_choices = 2;
                    menu.u.pd.u.namesptr = c"One|Two".as_ptr();
                    add(i.effect_ref, -1, &mut menu);
                    let mut slider: ae::PF_ParamDef = std::mem::zeroed();
                    slider.param_type = ae::PF_Param_FLOAT_SLIDER;
                    add(i.effect_ref, -1, &mut slider);
                    add(i.effect_ref, -1, &mut slider);
                    o.num_params = 4;
                }
                c if c == ae::PF_Cmd_USER_CHANGED_PARAM as u32 => {
                    let changed = (*extra.cast::<ae::PF_UserChangedParamExtra>()).param_index;
                    assert_eq!(changed, 1);
                    let choice = (**params.add(1)).u.pd.value;
                    let slider = &mut **params.add(2);
                    slider.u.fs_d.value = f64::from(choice) * 10.0;
                    slider.uu.change_flags = ae::PF_ChangeFlag_CHANGED_VALUE as _;
                }
                c if c == ae::PF_Cmd_UPDATE_PARAMS_UI as u32 => {
                    let mut suite = std::ptr::null();
                    let basic = &*i.pica_basicP;
                    let name = ae::kPFParamUtilsSuite.as_ptr().cast();
                    let version = ae::kPFParamUtilsSuiteVersion3 as _;
                    assert_eq!(basic.AcquireSuite.unwrap()(name, version, &mut suite), 0);
                    let suite = &*suite.cast::<ae::PF_ParamUtilsSuite3>();
                    let mut shown = **params.add(3);
                    shown.ui_flags = match (**params.add(1)).u.pd.value {
                        2 => 0,
                        _ => ae::PF_PUI_INVISIBLE as _,
                    };
                    suite.PF_UpdateParamUI.unwrap()(i.effect_ref, 3, &shown);
                }
                _ => {}
            }
        }
        0
    }

    /// The plug-in hears that its menu changed, and answers with the slider the
    /// preset sets and what it shows now; asked only for that, it says nothing
    /// about values. A parameter it does not watch is no question.
    #[test]
    fn a_plugin_answers_a_changed_parameter() {
        let module = set_up("Presets", presets);
        let ask = |action, choice, controls| {
            let values = vec![
                ParamValue::Choice(choice),
                ParamValue::Float(1.0),
                ParamValue::Float(2.0),
            ];
            let dialog = Dialog {
                controls,
                ..dialog(action, values)
            };
            module.answer(dialog, Asks::none())
        };
        let hidden = |r: &DialogResult| {
            let controls = r.controls.iter();
            controls.map(|(i, u)| (*i, u.hidden)).collect::<Vec<_>>()
        };
        let first = ask(DialogAction::Changed(1), 1, Default::default()).unwrap();
        assert_eq!(first.values, [(2, Value::Float(10.0))]);
        assert_eq!(hidden(&first), [(3, true)]);
        let second = ask(DialogAction::Changed(1), 2, first.controls).unwrap();
        assert_eq!(second.values, [(2, Value::Float(20.0))]);
        assert_eq!(hidden(&second), [(3, false)]);
        let only = ask(DialogAction::Update, 1, Default::default()).unwrap();
        assert!(only.values.is_empty());
        assert_eq!(hidden(&only), [(3, true)]);
        assert!(ask(DialogAction::Changed(2), 1, Default::default()).is_err());
    }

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
