//! `PF_Cmd_EVENT`: the controls a plug-in draws itself in Effect Controls.
//!
//! AE has a context for each effect shown there, which lives, with the effect's
//! sequence data, from one event to the next: a plug-in may keep in it what is
//! selected or being dragged. So does an [`Editor`].

use super::dialog::{Asks, ui};
use super::*;
use bae_aex_host::ipc::{Dialog, DialogResult};
use bae_aex_host::ui::{UiAnswer, UiEvent, UiEventKind};

/// AE's context of one effect in Effect Controls.
struct Context {
    record: ae::PF_Context,
    /// A handle is a pointer to this.
    pointer: *mut ae::PF_Context,
}

struct Editor {
    id: u64,
    instance: Instance,
    context: Box<Context>,
    /// The plug-in was told of it.
    begun: bool,
    /// What it wants to have again with the next drag.
    refcon: [ae::A_intptr_t; 4],
}

/// The effects whose own controls are shown, the last used one at the end.
#[derive(Default)]
pub struct Editors(Vec<Editor>);

/// How many of them are kept.
const EDITORS: usize = 8;

// SAFETY: the pointers are the plug-in's own; everything is used on the thread
// that runs it.
unsafe impl Send for Editors {}

impl Editor {
    fn new(id: u64, instance: Instance) -> Self {
        // SAFETY: numbers and pointers, for which all-zero is valid.
        let mut record: ae::PF_Context = unsafe { std::mem::zeroed() };
        record.magic = ae::PF_CONTEXT_MAGIC as _;
        record.w_type = ae::PF_Window_EFFECT as _;
        let mut context = Box::new(Context {
            record,
            pointer: std::ptr::null_mut(),
        });
        context.pointer = &raw mut context.record;
        Editor {
            id,
            instance,
            context,
            begun: false,
            refcon: [0; 4],
        }
    }
}

pub(super) static CUSTOM_UI_SUITE: ae::PF_EffectCustomUISuite2 = ae::PF_EffectCustomUISuite2 {
    PF_GetDrawingReference: Some(crate::drawbot::drawing_reference),
    PF_GetContextAsyncManager: missing!(PF_EffectCustomUISuite2.PF_GetContextAsyncManager),
};

/// Which of AE's tools is chosen: a control in Effect Controls only ever sees
/// the arrow.
unsafe extern "C" fn tool(out: *mut ae::PF_SuiteTool) -> ae::PF_Err {
    if out.is_null() {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
    // SAFETY: the plug-in's out value.
    unsafe { out.write(ae::PF_SuiteTool_ARROW as _) };
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn extended_tool(out: *mut ae::PF_ExtendedSuiteTool) -> ae::PF_Err {
    const _: () = assert!(ae::PF_SuiteTool_ARROW as u32 == ae::PF_ExtendedSuiteTool_ARROW as u32);
    // SAFETY: the same number.
    unsafe { tool(out.cast()) }
}

unsafe extern "C" fn set_tool(_: ae::PF_ExtendedSuiteTool) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn parse_clipboard() -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

pub(super) static HELPER_SUITE: ae::PF_HelperSuite1 = ae::PF_HelperSuite1 {
    PF_GetCurrentTool: Some(tool),
};

pub(super) static HELPER_SUITE2: ae::PF_HelperSuite2 = ae::PF_HelperSuite2 {
    PF_ParseClipboard: Some(parse_clipboard),
    PF_SetCurrentExtendedTool: Some(set_tool),
    PF_GetCurrentExtendedTool: Some(extended_tool),
};

impl Module {
    /// An event on a control the plug-in draws itself: what it changed, and the
    /// control as it looks after that.
    pub fn event(
        &self,
        editors: &mut Editors,
        dialog: Dialog,
        event: UiEvent,
        asks: Asks,
    ) -> Result<DialogResult, Error> {
        #[cfg(windows)]
        dialog::OWNER.store(dialog.owner, Ordering::Relaxed);
        let (when, size) = Self::when_of(&dialog);
        let all = &mut editors.0;
        let mut editor = match all.iter().position(|e| e.id == dialog.instance) {
            Some(i) => all.remove(i),
            None => Editor::new(dialog.instance, self.instance(1, &when, size)?),
        };
        let done = self
            .interactive_call(&editor.instance, when, size, &dialog, asks)
            .and_then(|mut call| {
                let result = self.run_event(&mut call, when, event, &mut editor);
                self.end_frame(&mut call, result)
            });
        all.push(editor);
        if all.len() > EDITORS {
            let oldest = all.remove(0);
            self.close(oldest);
        }
        done
    }

    /// None of the controls is shown any more.
    pub fn close_all(&self, editors: Editors) {
        for editor in editors.0 {
            self.close(editor);
        }
    }

    fn close(&self, mut editor: Editor) {
        if editor.begun {
            let mut call = Call {
                sequence: editor.instance.sequence,
                ..Call::default()
            };
            let mut data = self.in_data(&mut call);
            data.sequence_data = editor.instance.sequence;
            // A plug-in may look at its parameters first, whatever the event is.
            let mut params = self.params.clone();
            let mut list: Vec<_> = params
                .iter_mut()
                .map(|d| d as *mut _)
                .chain([std::ptr::null_mut()])
                .collect();
            let kind = ae::PF_Event_CLOSE_CONTEXT as _;
            let _ = self.send(&mut data, &mut list, extra(kind, &mut editor), &mut editor);
        }
        self.forget(editor.instance);
    }

    fn send(
        &self,
        data: &mut ae::PF_InData,
        params: &mut [*mut ae::PF_ParamDef],
        mut extra: ae::PF_EventExtra,
        editor: &mut Editor,
    ) -> Result<ae::PF_EventExtra, Error> {
        let out = self.run(
            ae::PF_Cmd_EVENT as u32,
            "EVENT",
            data,
            params.as_mut_ptr(),
            std::ptr::null_mut(),
            (&raw mut extra).cast(),
        )?;
        if !out.sequence_data.is_null() {
            editor.instance.sequence = out.sequence_data;
            data.sequence_data = out.sequence_data;
            // SAFETY: the call of this event.
            unsafe { call(data.effect_ref) }.sequence = out.sequence_data;
        }
        Ok(extra)
    }

    fn run_event(
        &self,
        call: &mut Call,
        when: When,
        event: UiEvent,
        editor: &mut Editor,
    ) -> Result<DialogResult, Error> {
        let mut data = self.frame_in_data(call, when);
        let frame = call.frame.as_mut().unwrap();
        let control = |d: &&ae::PF_ParamDef| d.ui_flags & OWN_CONTROL != 0;
        let def = frame.defs.get(event.param as usize).filter(control);
        let area = match def.map(|d| d.ui_flags & ae::PF_PUI_CONTROL as i32 != 0) {
            Some(true) => ae::PF_EA_CONTROL,
            Some(false) => ae::PF_EA_PARAM_TITLE,
            None => return Err(load_error("the parameter has no control of its own")),
        };
        let before: Vec<_> = frame.defs.iter().map(ui).collect();
        let mut list: Vec<_> = frame
            .defs
            .iter_mut()
            .map(|d| d as *mut _)
            .chain([std::ptr::null_mut()])
            .collect();
        let place = |mut extra: ae::PF_EventExtra| {
            let [left, top, right, bottom] = event.frame;
            let rect = ae::PF_Rect {
                left,
                top,
                right,
                bottom,
            };
            extra.effect_win.index = event.param as _;
            extra.effect_win.area = area as _;
            extra.effect_win.current_frame = rect;
            extra.effect_win.param_title_frame = ae::PF_Rect {
                bottom: top,
                ..rect
            };
            extra
        };

        if !editor.begun {
            editor.begun = true;
            // (One that knows no such event may say so.)
            let new = place(extra(ae::PF_Event_NEW_CONTEXT as _, editor));
            let _ = self.send(&mut data, &mut list, new, editor);
        }
        let mut result = DialogResult::default();
        let mut answer = UiAnswer::default();
        let pressed = match event.kind {
            UiEventKind::Draw => None,
            UiEventKind::Click => Some((ae::PF_Event_DO_CLICK, false)),
            UiEventKind::Drag { last } => Some((ae::PF_Event_DRAG, last)),
        };
        if let Some((kind, last_time)) = pressed {
            let mut press = place(extra(kind as _, editor));
            let click = kind == ae::PF_Event_DO_CLICK;
            press.u.do_click = ae::PF_DoClickEventInfo {
                when: ticks(),
                screen_point: point(event.point),
                num_clicks: event.clicks.max(1) as _,
                modifiers: modifiers(event.modifiers),
                continue_refcon: match click {
                    true => [0; 4],
                    false => editor.refcon,
                },
                send_drag: u8::from(!click) as _,
                last_time: u8::from(last_time) as _,
            };
            let window = click.then(window::Watch::begin);
            let press = self.send(&mut data, &mut list, press, editor)?;
            answer.window = window.is_some_and(window::Watch::end);
            // SAFETY: the member that was set above.
            let press = unsafe { press.u.do_click };
            editor.refcon = press.continue_refcon;
            answer.drag = press.send_drag != 0 && !last_time;
            result.values = self.edited(call)?;
            if !result.values.is_empty() {
                self.update_params_ui(&mut data, &mut list)?;
            }
            result.controls = Self::changed_controls(call, &before);
        }
        crate::drawbot::begin(event.frame, event.scale);
        let mut draw = place(extra(ae::PF_Event_DRAW as _, editor));
        draw.u.draw = ae::PF_DrawEventInfo {
            update_rect: draw.effect_win.current_frame,
            depth: 32,
        };
        let drawn = self.send(&mut data, &mut list, draw, editor);
        answer.drawing = crate::drawbot::end();
        drawn?;
        result.ui = Some(answer);
        Ok(result)
    }
}

const OWN_CONTROL: i32 = (ae::PF_PUI_CONTROL | ae::PF_PUI_TOPIC) as i32;

fn extra(kind: ae::PF_EventType, editor: &mut Editor) -> ae::PF_EventExtra {
    // SAFETY: numbers, pointers and optional functions: all-zero is valid.
    let mut extra: ae::PF_EventExtra = unsafe { std::mem::zeroed() };
    extra.contextH = &raw mut editor.context.pointer;
    extra.e_type = kind;
    extra.cbs = ae::PF_EventCallbacks {
        refcon: std::ptr::null_mut(),
        layer_to_comp: Some(same_point),
        comp_to_layer: Some(same_point),
        get_comp2layer_xform: Some(no_transform),
        get_layer2comp_xform: Some(no_transform_back),
        source_to_frame: Some(same_place),
        frame_to_source: Some(same_place),
        info_draw_color: Some(info_color),
        info_draw_text: Some(info_text),
    };
    extra
}

// The callbacks are about the Composition and Layer panels: in Effect Controls
// there is nothing between a point and itself.

unsafe extern "C" fn same_point(
    _: *mut c_void,
    _: ae::PF_ContextH,
    _: ae::A_long,
    _: ae::A_long,
    _: *mut ae::PF_FixedPoint,
) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn same_place(
    _: *mut c_void,
    _: ae::PF_ContextH,
    _: *mut ae::PF_FixedPoint,
) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

fn identity(matrix: *mut ae::PF_FloatMatrix) -> ae::PF_Err {
    // SAFETY: the plug-in's out matrix.
    let Some(matrix) = (unsafe { matrix.as_mut() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    matrix.mat = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn no_transform(
    _: *mut c_void,
    _: ae::PF_ContextH,
    _: ae::A_long,
    _: ae::A_long,
    exists: *mut ae::A_long,
    matrix: *mut ae::PF_FloatMatrix,
) -> ae::PF_Err {
    if !exists.is_null() {
        // SAFETY: the plug-in's out number.
        unsafe { exists.write(1) };
    }
    identity(matrix)
}

unsafe extern "C" fn no_transform_back(
    _: *mut c_void,
    _: ae::PF_ContextH,
    _: ae::A_long,
    _: ae::A_long,
    matrix: *mut ae::PF_FloatMatrix,
) -> ae::PF_Err {
    identity(matrix)
}

unsafe extern "C" fn info_color(_: *mut c_void, _: ae::PF_Pixel) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn info_text(
    _: *mut c_void,
    _: *const ae::A_char,
    _: *const ae::A_char,
) -> ae::PF_Err {
    ae::PF_Err_NONE as ae::PF_Err
}

pub(super) fn point([h, v]: [i32; 2]) -> ae::PF_Point {
    ae::PF_Point { h, v }
}

fn modifiers(held: bae_aex_host::ui::Modifiers) -> ae::PF_Modifiers {
    [
        (held.command, ae::PF_Mod_CMD_CTRL_KEY),
        (held.shift, ae::PF_Mod_SHIFT_KEY),
        (held.option, ae::PF_Mod_OPT_ALT_KEY),
        (held.control, ae::PF_Mod_MAC_CONTROL_KEY),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(0, |all, (_, key)| all | key as ae::PF_Modifiers)
}

/// Milliseconds since the runner's first event.
fn ticks() -> ae::A_u_long {
    static FIRST: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let first = FIRST.get_or_init(std::time::Instant::now);
    first.elapsed().as_millis() as ae::A_u_long
}

/// A window a plug-in opens during a click, and waits for (a number to type).
mod window {
    #[cfg(target_os = "macos")]
    use std::{
        ffi::c_void,
        sync::atomic::{AtomicBool, Ordering},
    };

    /// On macOS the runner is an application of its own, behind BAE: it comes
    /// to the front once a window waits for the user, not with every click.
    /// (Windows puts a window in front of the one it belongs to.)
    pub struct Watch {
        #[cfg(target_os = "macos")]
        timer: *mut c_void,
    }

    #[cfg(target_os = "macos")]
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
        fn CFRunLoopGetMain() -> *mut c_void;
        fn CFRunLoopTimerCreate(
            allocator: *const c_void,
            fires: f64,
            interval: f64,
            flags: usize,
            order: isize,
            callout: extern "C" fn(*mut c_void, *mut c_void),
            context: *mut c_void,
        ) -> *mut c_void;
        fn CFRunLoopAddTimer(run_loop: *mut c_void, timer: *mut c_void, mode: *const c_void);
        fn CFRunLoopTimerInvalidate(timer: *mut c_void);
        fn CFRelease(object: *const c_void);
    }

    #[cfg(target_os = "macos")]
    static OPEN: AtomicBool = AtomicBool::new(false);

    /// Only a window that waits runs the run loop meanwhile.
    #[cfg(target_os = "macos")]
    extern "C" fn open(_: *mut c_void, _: *mut c_void) {
        OPEN.store(true, Ordering::Relaxed);
        super::super::dialog::activate();
    }

    #[cfg(target_os = "macos")]
    impl Watch {
        pub fn begin() -> Self {
            OPEN.store(false, Ordering::Relaxed);
            // SAFETY: no arguments.
            let main: bool = unsafe { objc2::msg_send![objc2::class!(NSThread), isMainThread] };
            if !main {
                // No window can open there (a test; the runner's is the main one).
                let timer = std::ptr::null_mut();
                return Watch { timer };
            }
            super::super::dialog::application();
            // SAFETY: a timer that is due at once, on the main run loop; `end`
            // removes it.
            let timer = unsafe {
                let null: *mut c_void = std::ptr::null_mut();
                let timer = CFRunLoopTimerCreate(null, 0.0, 0.0, 0, 0, open, null);
                CFRunLoopAddTimer(CFRunLoopGetMain(), timer, kCFRunLoopCommonModes);
                timer
            };
            Watch { timer }
        }

        /// Whether there was one.
        pub fn end(self) -> bool {
            if self.timer.is_null() {
                return false;
            }
            // SAFETY: the timer `begin` made.
            unsafe {
                CFRunLoopTimerInvalidate(self.timer);
                CFRelease(self.timer);
            }
            OPEN.load(Ordering::Relaxed)
        }
    }

    #[cfg(not(target_os = "macos"))]
    impl Watch {
        pub fn begin() -> Self {
            Watch {}
        }

        pub fn end(self) -> bool {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::dialog::tests::{dialog, set_up};
    use super::*;
    use bae_aex_host::ipc::DialogAction;
    use bae_aex_host::ui::{Align, DrawCmd, PathEl};
    use bae_model::Value;

    /// How many contexts are open.
    static OPEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

    /// An effect with a bar it draws itself: as wide as its value, which a
    /// click and the drag after it set; a double-click asks for a colour, and
    /// its red is the value.
    unsafe extern "C" fn bar(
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
                    o.out_flags = ae::PF_OutFlag_CUSTOM_UI as _;
                }
                c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                    let mut value: ae::PF_ParamDef = std::mem::zeroed();
                    value.param_type = ae::PF_Param_FLOAT_SLIDER;
                    value.ui_flags = ae::PF_PUI_CONTROL as _;
                    (value.ui_width, value.ui_height) = (200, 40);
                    i.inter.add_param.unwrap()(i.effect_ref, -1, &mut value);
                    o.num_params = 2;
                }
                c if c == ae::PF_Cmd_EVENT as u32 => {
                    let e = &mut *extra.cast::<ae::PF_EventExtra>();
                    let context = &mut **e.contextH;
                    let value = &mut **params.add(1);
                    let mut set = |v: f64| {
                        value.u.fs_d.value = v;
                        value.uu.change_flags = ae::PF_ChangeFlag_CHANGED_VALUE as _;
                    };
                    match e.e_type as i64 {
                        k if k == ae::PF_Event_NEW_CONTEXT as i64 => {
                            context.plugin_state[0] = 7;
                            OPEN.fetch_add(1, Ordering::Relaxed);
                        }
                        k if k == ae::PF_Event_CLOSE_CONTEXT as i64 => {
                            assert_eq!(context.plugin_state[0], 7);
                            OPEN.fetch_sub(1, Ordering::Relaxed);
                        }
                        k if k == ae::PF_Event_DO_CLICK as i64 => {
                            assert_eq!(context.plugin_state[0], 7);
                            let click = &mut e.u.do_click;
                            if click.num_clicks == 2 {
                                let app: &ae::PFAppSuite4 =
                                    suite(i, ae::kPFAppSuite, ae::kPFAppSuiteVersion4 as i32);
                                let mut color = ae::PF_PixelFloat {
                                    alpha: 1.0,
                                    red: 0.5,
                                    green: 0.0,
                                    blue: 0.0,
                                };
                                let pick = app.PF_AppColorPickerDialog.unwrap();
                                let color = &raw mut color;
                                if pick(c"Bar".as_ptr(), color, 1, color) == 0 {
                                    set(f64::from((*color).red));
                                }
                                return 0;
                            }
                            set(f64::from(click.screen_point.h));
                            click.continue_refcon[0] = 42;
                            click.send_drag = 1;
                        }
                        k if k == ae::PF_Event_DRAG as i64 => {
                            assert_eq!(e.u.do_click.continue_refcon[0], 42);
                            set(f64::from(e.u.do_click.screen_point.h));
                        }
                        k if k == ae::PF_Event_DRAW as i64 => draw(i, e, value.u.fs_d.value),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        0
    }

    unsafe fn suite<'a, T>(i: &ae::PF_InData, name: &[u8], version: i32) -> &'a T {
        let mut suite = std::ptr::null();
        // SAFETY: the runner's own suites.
        unsafe {
            let acquire = (*i.pica_basicP).AcquireSuite.unwrap();
            assert_eq!(acquire(name.as_ptr().cast(), version, &mut suite), 0);
            &*suite.cast()
        }
    }

    unsafe fn draw(i: &ae::PF_InData, e: &ae::PF_EventExtra, value: f64) {
        let null: *mut c_void = std::ptr::null_mut();
        // SAFETY: Drawbot as a plug-in uses it.
        unsafe {
            let ui: &ae::PF_EffectCustomUISuite1 = suite(i, ae::kPFEffectCustomUISuite, 1);
            let bot: &ae::DRAWBOT_DrawbotSuite1 = suite(i, ae::kDRAWBOT_DrawSuite, 1);
            let tools: &ae::DRAWBOT_SupplierSuite1 = suite(i, ae::kDRAWBOT_SupplierSuite, 1);
            let surface: &ae::DRAWBOT_SurfaceSuite1 = suite(i, ae::kDRAWBOT_SurfaceSuite, 2);
            let paths: &ae::DRAWBOT_PathSuite1 = suite(i, ae::kDRAWBOT_PathSuite, 1);
            let (mut drawing, mut canvas, mut supplier) = (null.cast(), null.cast(), null.cast());
            let app: &ae::PFAppSuite4 = suite(i, ae::kPFAppSuite, ae::kPFAppSuiteVersion4 as i32);
            let color_of = |kind: i32| {
                let mut color = std::mem::zeroed();
                let get = app.PF_AppGetColor.unwrap();
                assert_eq!(get(kind as _, &mut color), 0);
                color.red
            };
            let text = color_of(ae::PF_App_Color_TEXT as i32);
            assert!(text > color_of(ae::PF_App_Color_PANEL_BACKGROUND as i32) + 0x4000);
            let theme: &ae::PF_EffectCustomUIOverlayThemeSuite1 =
                suite(i, ae::kPFEffectCustomUIOverlayThemeSuite, 1);
            let context = e.contextH;
            assert_eq!(ui.PF_GetDrawingReference.unwrap()(context, &mut drawing), 0);
            assert_eq!(bot.GetSurface.unwrap()(drawing, &mut canvas), 0);
            assert_eq!(bot.GetSupplier.unwrap()(drawing, &mut supplier), 0);
            let color = ae::DRAWBOT_ColorRGBA {
                red: 1.0,
                green: 0.5,
                blue: 0.0,
                alpha: 1.0,
            };
            let frame = e.effect_win.current_frame;
            let bar = ae::DRAWBOT_RectF32 {
                left: frame.left as f32,
                top: frame.top as f32,
                width: value as f32,
                height: (frame.bottom - frame.top) as f32,
            };
            assert_eq!(surface.PaintRect.unwrap()(canvas, &color, &bar), 0);
            let (mut brush, mut font, mut path) = (null.cast(), null.cast(), null.cast());
            assert_eq!(tools.NewBrush.unwrap()(supplier, &color, &mut brush), 0);
            assert_eq!(tools.NewDefaultFont.unwrap()(supplier, 11.0, &mut font), 0);
            assert_eq!(tools.NewPath.unwrap()(supplier, &mut path), 0);
            assert_eq!(paths.MoveTo.unwrap()(path, 1.0, 2.0), 0);
            assert_eq!(paths.LineTo.unwrap()(path, 3.0, 4.0), 0);
            assert_eq!(surface.FillPath.unwrap()(canvas, brush, path, 0), 0);
            // What is drawn with is not what is drawn on.
            assert_ne!(surface.FillPath.unwrap()(canvas, path.cast(), path, 0), 0);
            let text: Vec<u16> = "宽度\0".encode_utf16().collect();
            let at = ae::DRAWBOT_PointF32 { x: 5.0, y: 12.0 };
            let write = surface.DrawString.unwrap();
            assert_eq!(
                write(canvas, brush, font, text.as_ptr(), &at, 2, 1, 50.0),
                0
            );
            let vertex = ae::A_FloatPoint { x: 9.0, y: 9.0 };
            assert_eq!(theme.PF_FillVertex.unwrap()(drawing, &vertex, 1), 0);
            let release = tools.ReleaseObject.unwrap();
            for object in [
                brush.cast(),
                font.cast(),
                path.cast::<ae::_DRAWBOT_ObjectRef>(),
            ] {
                assert_eq!(release(object), 0);
            }
            assert_ne!(release(brush.cast()), 0, "it is gone");
        }
    }

    fn event(kind: UiEventKind, x: i32, clicks: u32) -> UiEvent {
        UiEvent {
            param: 1,
            kind,
            frame: [0, 0, 180, 40],
            scale: 2.0,
            point: [x, 10],
            clicks,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn a_plugin_draws_its_control_and_follows_the_pointer() {
        let module = set_up("Bar", bar);
        let mut editors = Editors::default();
        let mut ask = |instance, kind, x, clicks, value| {
            let event = event(kind, x, clicks);
            let question = dialog(DialogAction::Event(event), vec![ParamValue::Float(value)]);
            let question = Dialog {
                instance,
                ..question
            };
            let asks = Asks {
                pick: Box::new(|title, color| {
                    assert_eq!((title, color), ("Bar", [0.5, 0.0, 0.0, 1.0]));
                    Some([0.25, 0.0, 0.0, 1.0])
                }),
                ..Asks::none()
            };
            let result = module.event(&mut editors, question, event, asks).unwrap();
            (result.values, result.ui.unwrap())
        };
        let wide = |ui: &UiAnswer| match &ui.drawing[0] {
            DrawCmd::Fill { path, color, .. } => {
                assert_eq!(*color, [1.0, 0.5, 0.0, 1.0]);
                match path[1] {
                    PathEl::Line([x, _]) => x,
                    _ => panic!("{path:?}"),
                }
            }
            other => panic!("{other:?}"),
        };
        let (values, ui) = ask(1, UiEventKind::Draw, 0, 0, 30.0);
        assert!(values.is_empty() && !ui.drag);
        assert_eq!(wide(&ui), 30.0);
        let DrawCmd::Fill { path, even_odd, .. } = &ui.drawing[1] else {
            panic!("{:?}", ui.drawing[1]);
        };
        let line = [PathEl::Move([1.0, 2.0]), PathEl::Line([3.0, 4.0])];
        assert_eq!((path.as_slice(), *even_odd), (line.as_slice(), true));
        assert_eq!(
            ui.drawing[2],
            DrawCmd::Text {
                origin: [5.0, 12.0],
                text: "宽度".into(),
                size: 11.0,
                color: [1.0, 0.5, 0.0, 1.0],
                align: Align::Right,
                width: Some(50.0),
                ellipsis: false,
            }
        );
        // A handle as AE draws its own: its shadow first.
        let [
            DrawCmd::Save,
            DrawCmd::Transform(_),
            shadow,
            DrawCmd::Restore,
            handle,
        ] = &ui.drawing[3..]
        else {
            panic!("{:?}", &ui.drawing[3..]);
        };
        assert!(matches!(shadow, DrawCmd::Fill { color, .. } if color[0] == 0.0));
        assert!(matches!(handle, DrawCmd::Fill { color, path, .. }
            if color[0] > 0.5 && path[0] == PathEl::Move([6.5, 6.5])));
        // It is drawn with what the click changed.
        let (values, ui) = ask(1, UiEventKind::Click, 70, 1, 30.0);
        assert_eq!(values, [(1, Value::Float(70.0))]);
        assert!(ui.drag && wide(&ui) == 70.0);
        let (values, ui) = ask(1, UiEventKind::Drag { last: false }, 80, 1, 70.0);
        assert_eq!(values, [(1, Value::Float(80.0))]);
        assert!(ui.drag);
        let (values, ui) = ask(1, UiEventKind::Drag { last: true }, 90, 1, 80.0);
        assert_eq!(values, [(1, Value::Float(90.0))]);
        assert!(!ui.drag);
        let (values, _) = ask(1, UiEventKind::Click, 90, 2, 90.0);
        assert_eq!(values, [(1, Value::Float(0.25))]);
        // Another effect has a context of its own; the oldest is closed.
        for instance in 2..=10 {
            ask(instance, UiEventKind::Draw, 0, 0, 1.0);
        }
        assert_eq!(OPEN.load(Ordering::Relaxed), EDITORS as i32);
        module.close_all(editors);
        assert_eq!(OPEN.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn only_a_control_of_its_own_gets_events() {
        let module = set_up("Bar", bar);
        let mut elsewhere = event(UiEventKind::Draw, 0, 0);
        elsewhere.param = 0;
        let question = dialog(DialogAction::Event(elsewhere), vec![ParamValue::Float(1.0)]);
        let mut editors = Editors::default();
        let done = module.event(&mut editors, question, elsewhere, Asks::none());
        assert!(done.is_err());
        module.close_all(editors);
    }
}
