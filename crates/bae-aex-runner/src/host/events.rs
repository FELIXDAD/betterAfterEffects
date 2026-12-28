//! `PF_Cmd_EVENT`: the controls a plug-in draws itself in Effect Controls, and
//! its handles in the Composition and the Layer panel.
//!
//! AE has a context for each effect shown in each of them, which lives, with the
//! effect's sequence data, from one event to the next: a plug-in may keep in it what is
//! selected or being dragged. So does an [`Editor`].

use super::dialog::{Asks, ui};
use super::*;
use crate::lens::{self, Matrix, affine, inverse, place, without_camera};
use bae_aex_host::ipc::{Dialog, DialogResult, Kept};
use bae_aex_host::ui::{Info, Over, UiAnswer, UiEvent, UiEventKind, Window};
use std::cell::Cell;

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
    /// What the plug-in kept of the effect before the button went down.
    before: Option<Option<Vec<u8>>>,
}

/// The effects whose own controls are shown, the last used one at the end.
#[derive(Default)]
pub struct Editors {
    all: Vec<Editor>,
    /// The plug-in places its handles with the matrix that knows no camera
    /// ([`crate::lens`]), as it did when it last drew them.
    flat: bool,
}

/// How many of them are kept.
const EDITORS: usize = 8;

// SAFETY: the pointers are the plug-in's own; everything is used on the thread
// that runs it.
unsafe impl Send for Editors {}

impl Editor {
    fn new(id: u64, instance: Instance, over: Option<Window>) -> Self {
        // SAFETY: numbers and pointers, for which all-zero is valid.
        let mut record: ae::PF_Context = unsafe { std::mem::zeroed() };
        record.magic = ae::PF_CONTEXT_MAGIC as _;
        record.w_type = match over {
            Some(Window::Comp) => ae::PF_Window_COMP as _,
            Some(Window::Layer) => ae::PF_Window_LAYER as _,
            None => ae::PF_Window_EFFECT as _,
        };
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
            before: None,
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
    crate::gaps::not_yet("tools chosen by themselves");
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
        let hears = match event.over.map(|o| o.window) {
            Some(Window::Comp) => self.ui_events & ae::PF_CustomEFlag_COMP as i32 != 0,
            Some(Window::Layer) => self.ui_events & ae::PF_CustomEFlag_LAYER as i32 != 0,
            None => true,
        };
        if !hears {
            let never = UiAnswer {
                never: true,
                ..UiAnswer::default()
            };
            return Ok(DialogResult {
                ui: Some(never),
                ..DialogResult::default()
            });
        }
        crate::aegp::set_interface(event.interface);
        let (when, size) = Self::when_of(&dialog);
        let Editors { all, flat } = editors;
        let kept = &dialog.context.kept;
        let mut editor = all
            .iter()
            .position(|e| e.id == dialog.instance)
            .map(|i| all.remove(i));
        // Undone, or changed in another panel.
        let dragged = matches!(event.kind, UiEventKind::Drag { .. });
        if let Some(old) = editor.take_if(|e| e.instance.kept != kept.id && !dragged) {
            self.close(old);
        }
        let mut editor = match editor {
            Some(editor) => editor,
            None => {
                let around = Some(Self::around(&dialog));
                let instance = self.instance_in(1, &when, size, kept, around)?;
                Editor::new(dialog.instance, instance, event.over.map(|o| o.window))
            }
        };
        if event.kind == UiEventKind::Click {
            editor.before = self.flattened(&mut editor.instance).ok();
        }
        let mut done = self
            .interactive_call(&editor.instance, when, size, &dialog, asks)
            .and_then(|mut call| {
                let result = self.run_event(&mut call, when, event, &mut editor, flat);
                self.end_frame(&mut call, result)
            });
        if let Ok(DialogResult {
            ui: Some(ui),
            kept,
            values,
            ..
        }) = &mut done
            && event.kind.is_press()
            && !(ui.drag && self.flattens_in_place())
            && let Some(before) = &mut editor.before
            && let Some(now) = self.changed(&mut editor.instance, before, !values.is_empty())
        {
            editor.instance.kept = Kept::new(now.0.clone()).id;
            *before = Some(now.0.clone());
            *kept = Some(now);
        }
        all.push(editor);
        if all.len() > EDITORS {
            let oldest = all.remove(0);
            self.close(oldest);
        }
        done
    }

    /// None of the controls is shown any more.
    pub fn close_all(&self, editors: Editors) {
        for editor in editors.all {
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
        flat: &mut bool,
    ) -> Result<DialogResult, Error> {
        let mut data = self.frame_in_data(call, when);
        let frame = call.frame.as_mut().unwrap();
        let control = |d: &&ae::PF_ParamDef| d.ui_flags & OWN_CONTROL != 0;
        let def = frame.defs.get(event.param as usize).filter(control);
        let (index, area) = match def.map(|d| d.ui_flags & ae::PF_PUI_CONTROL as i32 != 0) {
            _ if event.over.is_some() => (0, ae::PF_EA_NONE),
            Some(true) => (event.param, ae::PF_EA_CONTROL),
            Some(false) => (event.param, ae::PF_EA_PARAM_TITLE),
            None => return Err(load_error("the parameter has no control of its own")),
        };
        let picture = event.over.map(|over| Picture {
            over,
            took_matrix: Cell::new(false),
            took_points: Cell::new(false),
        });
        let refcon = picture
            .as_ref()
            .map_or(std::ptr::null_mut(), |p| (&raw const *p).cast_mut().cast());
        let lens = event
            .over
            .filter(|o| o.window == Window::Comp)
            .and_then(|o| lens::lens(&o.to_comp, o.middle, &affine(o.to_frame)));
        let pointer = match &lens {
            Some(lens) if *flat => lens::pointer(event.point, lens),
            _ => event.point,
        };
        let before: Vec<_> = frame.defs.iter().map(ui).collect();
        let mut list: Vec<_> = frame
            .defs
            .iter_mut()
            .map(|d| d as *mut _)
            .chain([std::ptr::null_mut()])
            .collect();
        let [left, top, right, bottom] = event.frame;
        let rect = ae::PF_Rect {
            left,
            top,
            right,
            bottom,
        };
        let at = |mut extra: ae::PF_EventExtra| {
            extra.cbs.refcon = refcon;
            if event.over.is_some() {
                // In a panel with a picture AE 26.2.1 has a PF_ItemWindowInfo in
                // the same place.
                let port: *mut ae::PF_ItemWindowInfo = (&raw mut extra.effect_win).cast();
                // SAFETY: a rectangle, in the larger one of the SDK's union.
                unsafe { (*port).port_rect = rect };
                return extra;
            }
            extra.effect_win.index = index as _;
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
            let new = at(extra(ae::PF_Event_NEW_CONTEXT as _, editor));
            let _ = self.send(&mut data, &mut list, new, editor);
        }
        let mut result = DialogResult::default();
        let mut answer = UiAnswer::default();
        let during = During::begin();
        if event.kind == UiEventKind::Hover {
            let mut hover = at(extra(ae::PF_Event_ADJUST_CURSOR as _, editor));
            hover.u.adjust_cursor = ae::PF_AdjustCursorEventInfo {
                screen_point: point(pointer),
                modifiers: modifiers(event.modifiers),
                set_cursor: ae::PF_Cursor_NONE as _,
            };
            INVALID.store(false, Ordering::Relaxed);
            let hover = self.send(&mut data, &mut list, hover, editor)?;
            // SAFETY: the member that was set above.
            let cursor = unsafe { hover.u.adjust_cursor }.set_cursor;
            answer.on = cursor != ae::PF_Cursor_NONE as ae::PF_CursorType;
            answer.cursor = cursor as i32;
            answer.same = hover.evt_out_flags & ae::PF_EO_UPDATE_NOW as ae::PF_EventOutFlags == 0
                && !INVALID.load(Ordering::Relaxed);
            if answer.same {
                during.end(&mut answer);
                result.ui = Some(answer);
                return Ok(result);
            }
        }
        let pressed = match event.kind {
            UiEventKind::Draw | UiEventKind::Hover => None,
            UiEventKind::Click => Some((ae::PF_Event_DO_CLICK, false)),
            UiEventKind::Drag { last } => Some((ae::PF_Event_DRAG, last)),
        };
        if let Some((kind, last_time)) = pressed {
            let mut press = at(extra(kind as _, editor));
            let click = kind == ae::PF_Event_DO_CLICK;
            press.u.do_click = ae::PF_DoClickEventInfo {
                when: ticks(),
                screen_point: point(pointer),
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
        let mut draw = at(extra(ae::PF_Event_DRAW as _, editor));
        draw.u.draw = ae::PF_DrawEventInfo {
            update_rect: rect,
            depth: 32,
        };
        let drawn = self.send(&mut data, &mut list, draw, editor);
        answer.drawing = crate::drawbot::end();
        drawn?;
        if let Some(picture) = &picture
            && (picture.took_matrix.get() || picture.took_points.get())
        {
            // (What it asked for point by point is where the camera shows it.)
            *flat = !picture.took_points.get();
        }
        if let Some(lens) = lens.filter(|_| *flat) {
            answer.drawing = lens::through(answer.drawing, &lens);
        }
        during.end(&mut answer);
        result.ui = Some(answer);
        Ok(result)
    }
}

/// The plug-in wants to be drawn again (PF_InvalidateRect).
static INVALID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn invalidate() {
    INVALID.store(true, Ordering::Relaxed);
}

const OWN_CONTROL: i32 = (ae::PF_PUI_CONTROL | ae::PF_PUI_TOPIC) as i32;

fn extra(kind: ae::PF_EventType, editor: &mut Editor) -> ae::PF_EventExtra {
    // SAFETY: numbers, pointers and optional functions: all-zero is valid.
    let mut extra: ae::PF_EventExtra = unsafe { std::mem::zeroed() };
    extra.contextH = &raw mut editor.context.pointer;
    extra.e_type = kind;
    extra.cbs = ae::PF_EventCallbacks {
        refcon: std::ptr::null_mut(),
        layer_to_comp: Some(layer_to_comp),
        comp_to_layer: Some(comp_to_layer),
        get_comp2layer_xform: Some(comp_to_layer_matrix),
        get_layer2comp_xform: Some(layer_to_comp_matrix),
        source_to_frame: Some(source_to_frame),
        frame_to_source: Some(frame_to_source),
        info_draw_color: Some(info_color),
        info_draw_text: Some(info_text),
    };
    extra
}

// Between a point of the effect's input, of the composition and of the panel. In
// Effect Controls there is nothing between them.

/// What the callbacks of an event over a picture go by.
struct Picture {
    over: Over,
    /// The plug-in asked for the way from the layer to the composition (or back)
    /// as a matrix,
    took_matrix: Cell<bool>,
    /// or for points of it.
    took_points: Cell<bool>,
}

/// `None` in Effect Controls.
fn picture<'a>(refcon: *mut c_void) -> Option<&'a Picture> {
    // SAFETY: null, or the one of this event (`run_event`).
    unsafe { refcon.cast::<Picture>().as_ref() }
}

fn point_to_comp(refcon: *mut c_void) -> Option<Matrix> {
    let picture = picture(refcon)?;
    picture.took_points.set(true);
    Some(picture.over.to_comp)
}

fn matrix_to_comp(refcon: *mut c_void) -> Option<Matrix> {
    let picture = picture(refcon)?;
    picture.took_matrix.set(true);
    Some(without_camera(&picture.over.to_comp, picture.over.middle))
}

fn move_point(at: *mut ae::PF_FixedPoint, by: Option<Matrix>) -> ae::PF_Err {
    // SAFETY: the plug-in's point.
    let Some(at) = (unsafe { at.as_mut() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    if let Some(m) = by {
        let there = place([unfixed(at.x), unfixed(at.y)], &m);
        // (Clamped by the cast.)
        [at.x, at.y] = there.map(|v| (v * 65536.0).round() as ae::PF_Fixed);
    }
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn layer_to_comp(
    refcon: *mut c_void,
    _: ae::PF_ContextH,
    _: ae::A_long,
    _: ae::A_long,
    at: *mut ae::PF_FixedPoint,
) -> ae::PF_Err {
    move_point(at, point_to_comp(refcon))
}

unsafe extern "C" fn comp_to_layer(
    refcon: *mut c_void,
    _: ae::PF_ContextH,
    _: ae::A_long,
    _: ae::A_long,
    at: *mut ae::PF_FixedPoint,
) -> ae::PF_Err {
    move_point(at, point_to_comp(refcon).map(|m| inverse(&m)))
}

unsafe extern "C" fn source_to_frame(
    refcon: *mut c_void,
    _: ae::PF_ContextH,
    at: *mut ae::PF_FixedPoint,
) -> ae::PF_Err {
    move_point(at, picture(refcon).map(|p| affine(p.over.to_frame)))
}

unsafe extern "C" fn frame_to_source(
    refcon: *mut c_void,
    _: ae::PF_ContextH,
    at: *mut ae::PF_FixedPoint,
) -> ae::PF_Err {
    move_point(
        at,
        picture(refcon).map(|p| inverse(&affine(p.over.to_frame))),
    )
}

fn give_matrix(out: *mut ae::PF_FloatMatrix, by: Option<Matrix>) -> ae::PF_Err {
    // SAFETY: the plug-in's out matrix.
    let Some(out) = (unsafe { out.as_mut() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    out.mat = by.unwrap_or(affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
    ae::PF_Err_NONE as ae::PF_Err
}

unsafe extern "C" fn comp_to_layer_matrix(
    refcon: *mut c_void,
    _: ae::PF_ContextH,
    _: ae::A_long,
    _: ae::A_long,
    exists: *mut ae::A_long,
    out: *mut ae::PF_FloatMatrix,
) -> ae::PF_Err {
    if !exists.is_null() {
        // SAFETY: the plug-in's out number.
        unsafe { exists.write(1) };
    }
    give_matrix(out, matrix_to_comp(refcon).map(|m| inverse(&m)))
}

unsafe extern "C" fn layer_to_comp_matrix(
    refcon: *mut c_void,
    _: ae::PF_ContextH,
    _: ae::A_long,
    _: ae::A_long,
    out: *mut ae::PF_FloatMatrix,
) -> ae::PF_Err {
    give_matrix(out, matrix_to_comp(refcon))
}

/// What the plug-in wrote into the Info panel during the event that is going on.
static INFO: std::sync::Mutex<Option<Info>> = std::sync::Mutex::new(None);

/// Changes that ([`UiAnswer::info`]). Between events there is nowhere to show it.
pub(crate) fn tell(change: impl FnOnce(&mut Info)) -> ae::PF_Err {
    let mut info = INFO.lock().unwrap_or_else(|e| e.into_inner());
    if !IN_EVENT.load(Ordering::Relaxed) {
        crate::gaps::not_yet("text in the Info panel outside of events");
        return ae::PF_Err_NONE as ae::PF_Err;
    }
    change(info.get_or_insert_default());
    ae::PF_Err_NONE as ae::PF_Err
}

/// Lines for the Info panel: those that are not empty.
pub(crate) fn tell_lines(lines: &[*const ae::A_char]) -> ae::PF_Err {
    let lines = lines.iter().filter(|l| !l.is_null()).map(|l| c_str(*l));
    let lines: Vec<String> = lines.collect();
    tell(|info| info.lines = lines)
}

pub(crate) fn tell_color(c: ae::PF_Pixel) -> ae::PF_Err {
    tell(|info| info.color = Some([c.red, c.green, c.blue, c.alpha]))
}

unsafe extern "C" fn info_color(_: *mut c_void, color: ae::PF_Pixel) -> ae::PF_Err {
    tell_color(color)
}

unsafe extern "C" fn info_text(
    _: *mut c_void,
    one: *const ae::A_char,
    two: *const ae::A_char,
) -> ae::PF_Err {
    tell_lines(&[one, two])
}

/// An event goes on.
static IN_EVENT: AtomicBool = AtomicBool::new(false);

/// The pointer the plug-in set with PF_SetCursor during it (0: none).
static CURSOR: AtomicI32 = AtomicI32::new(0);

pub(crate) fn set_cursor(to: ae::PF_CursorType) {
    CURSOR.store(to as i32, Ordering::Relaxed);
}

/// [`IN_EVENT`] until this is dropped.
struct During;

impl During {
    fn begin() -> Self {
        IN_EVENT.store(true, Ordering::Relaxed);
        CURSOR.store(0, Ordering::Relaxed);
        *INFO.lock().unwrap_or_else(|e| e.into_inner()) = None;
        During
    }

    /// What the plug-in wants of the panel and the pointer.
    fn end(self, answer: &mut UiAnswer) {
        let set = CURSOR.load(Ordering::Relaxed);
        if set != 0 {
            answer.cursor = set;
        }
        answer.info = INFO.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

impl Drop for During {
    fn drop(&mut self) {
        IN_EVENT.store(false, Ordering::Relaxed);
    }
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
pub(super) mod tests {
    use super::super::dialog::tests::{dialog, set_up};
    use super::*;
    use bae_aex_host::ipc::DialogAction;
    use bae_aex_host::ui::{Align, DrawCmd, Interface, PathEl};
    use bae_model::Value;

    /// For a test that draws: a runner has one canvas, and one thread that uses
    /// it.
    pub(in crate::host) fn canvas() -> std::sync::MutexGuard<'static, ()> {
        static CANVAS: std::sync::Mutex<()> = std::sync::Mutex::new(());
        CANVAS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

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

    pub(in crate::host) unsafe fn suite<'a, T>(
        i: &ae::PF_InData,
        name: &[u8],
        version: i32,
    ) -> &'a T {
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
            // As the event says BAE looks.
            let mut color: ae::PF_App_Color = std::mem::zeroed();
            let text = ae::PF_App_Color_TEXT as _;
            assert_eq!(app.PF_AppGetColor.unwrap()(text, &mut color), 0);
            assert_eq!(
                [color.red, color.green, color.blue],
                [0x1414, 0x1e1e, 0x2828]
            );
            assert_eq!(app.PF_AppGetBgColor.unwrap()(&mut color), 0);
            assert_eq!(color.blue, 0xc8c8);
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

    /// An effect with a handle at 10, 20 of its layer, in the panels with a
    /// picture: it multiplies by the matrix it gets and divides by nothing, as
    /// Sapphire does. A click sets its value to where the pointer is.
    unsafe extern "C" fn mark(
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
            if cmd as u32 == ae::PF_Cmd_GLOBAL_SETUP as u32 {
                o.out_flags = ae::PF_OutFlag_CUSTOM_UI as _;
            } else if cmd as u32 == ae::PF_Cmd_PARAMS_SETUP as u32 {
                let mut value: ae::PF_ParamDef = std::mem::zeroed();
                value.param_type = ae::PF_Param_FLOAT_SLIDER;
                i.inter.add_param.unwrap()(i.effect_ref, -1, &mut value);
                let mut ui: ae::PF_CustomUIInfo = std::mem::zeroed();
                ui.events = (ae::PF_CustomEFlag_COMP | ae::PF_CustomEFlag_LAYER) as _;
                i.inter.register_ui.unwrap()(i.effect_ref, &mut ui);
                o.num_params = 2;
            } else if cmd as u32 == ae::PF_Cmd_EVENT as u32 {
                let e = &mut *extra.cast::<ae::PF_EventExtra>();
                let window = (**e.contextH).w_type;
                if e.e_type as i64 == ae::PF_Event_DO_CLICK as i64 {
                    let value = &mut **params.add(1);
                    value.u.fs_d.value = f64::from(e.u.do_click.screen_point.h);
                    value.uu.change_flags = ae::PF_ChangeFlag_CHANGED_VALUE as _;
                } else if e.e_type as i64 == ae::PF_Event_DRAW as i64 {
                    let (cbs, context) = (e.cbs, e.contextH);
                    let fixed = |v: f64| (v * 65536.0) as ae::PF_Fixed;
                    let (mut x, mut y) = (10.0, 20.0);
                    if window == ae::PF_Window_COMP as ae::PF_WindowType {
                        let mut m: ae::PF_FloatMatrix = std::mem::zeroed();
                        let get = cbs.get_layer2comp_xform.unwrap();
                        assert_eq!(get(cbs.refcon, context, 0, 30, &mut m), 0);
                        let m = m.mat;
                        let to = |i: usize| x * m[0][i] + y * m[1][i] + m[2][i];
                        (x, y) = (to(0), to(1));
                    } else {
                        assert_eq!(window, ae::PF_Window_LAYER as ae::PF_WindowType);
                    }
                    let (x, y) = (fixed(x), fixed(y));
                    let mut at = ae::PF_FixedPoint { x, y };
                    let to_frame = cbs.source_to_frame.unwrap();
                    assert_eq!(to_frame(cbs.refcon, context, &mut at), 0);
                    // The panel is where AE has it.
                    let port: *const ae::PF_ItemWindowInfo = (&raw const e.effect_win).cast();
                    let port = (*port).port_rect;
                    assert_eq!([port.left, port.top, port.right], [-30, -20, 610]);

                    let null: *mut c_void = std::ptr::null_mut();
                    let ui: &ae::PF_EffectCustomUISuite1 = suite(i, ae::kPFEffectCustomUISuite, 1);
                    let bot: &ae::DRAWBOT_DrawbotSuite1 = suite(i, ae::kDRAWBOT_DrawSuite, 1);
                    let on: &ae::DRAWBOT_SurfaceSuite1 = suite(i, ae::kDRAWBOT_SurfaceSuite, 2);
                    let (mut drawing, mut canvas) = (null.cast(), null.cast());
                    assert_eq!(ui.PF_GetDrawingReference.unwrap()(context, &mut drawing), 0);
                    assert_eq!(bot.GetSurface.unwrap()(drawing, &mut canvas), 0);
                    let color: ae::DRAWBOT_ColorRGBA = std::mem::zeroed();
                    let spot = ae::DRAWBOT_RectF32 {
                        left: unfixed(at.x) as f32,
                        top: unfixed(at.y) as f32,
                        width: 1.0,
                        height: 1.0,
                    };
                    assert_eq!(on.PaintRect.unwrap()(canvas, &color, &spot), 0);
                }
            }
        }
        0
    }

    /// A handle is where the picture shows its point of the layer, in the
    /// Composition panel also far from the middle of a layer that is turned away
    /// from the camera, and a press there is one on it.
    #[test]
    fn a_handle_is_where_the_layer_is_seen() {
        let _canvas = canvas();
        let module = set_up("Mark", mark);
        let mut editors = Editors::default();
        let turned = [[0.92, 0.155, 0.0017], [0.0, 1.0, 0.0], [13.0, -24.8, 0.724]];
        let to_frame = [2.0, 0.0, 0.0, 2.0, 0.5, 0.25];
        let mut ask = |window, kind, at: [f64; 2]| {
            let to_comp = match window {
                Window::Comp => turned,
                Window::Layer => affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
            };
            let over = Over {
                window,
                to_comp,
                middle: [160.0, 90.0],
                to_frame,
            };
            let event = UiEvent {
                over: Some(over),
                panel: u64::from(window == Window::Layer),
                frame: [-30, -20, 610, 340],
                point: at.map(|v| v.round() as i32),
                ..event(kind, 0, 1)
            };
            let question = dialog(DialogAction::Event(event), vec![ParamValue::Float(0.0)]);
            let question = Dialog {
                instance: 1 + event.panel,
                ..question
            };
            let done = module.event(&mut editors, question, event, Asks::none());
            let done = done.unwrap();
            let Some(DrawCmd::Fill { path, .. }) = done.ui.unwrap().drawing.pop() else {
                panic!("nothing drawn");
            };
            let (PathEl::Move(drawn) | PathEl::Line(drawn)) = path[0] else {
                panic!("{path:?}");
            };
            (drawn.map(f64::from), done.values)
        };
        let [x, y, w] = [0, 1, 2].map(|i| 10.0 * turned[0][i] + 20.0 * turned[1][i] + turned[2][i]);
        let there = [x / w * 2.0 + 0.5, y / w * 2.0 + 0.25];
        for (window, there) in [(Window::Comp, there), (Window::Layer, [20.5, 40.25])] {
            let (drawn, _) = ask(window, UiEventKind::Draw, [0.0; 2]);
            let off = (drawn[0] - there[0]).hypot(drawn[1] - there[1]);
            assert!(off < 0.05, "{window:?}: {drawn:?}, not {there:?}");
        }
        // The plug-in hears that the pointer is on what it drew.
        ask(Window::Comp, UiEventKind::Draw, [0.0; 2]);
        let flat = lens::without_camera(&turned, [160.0, 90.0]);
        let own = place([10.0, 20.0], &flat)[0] * 2.0 + 0.5;
        let (_, values) = ask(Window::Comp, UiEventKind::Click, there);
        let [(1, Value::Float(at))] = values[..] else {
            panic!("{values:?}");
        };
        assert!(
            (at - own).abs() < 2.0 && (own - there[0]).abs() > 4.0,
            "{at} {own} {there:?}"
        );
        module.close_all(editors);
    }

    pub(in crate::host) fn event(kind: UiEventKind, x: i32, clicks: u32) -> UiEvent {
        UiEvent {
            param: 1,
            panel: 1,
            over: None,
            kind,
            frame: [0, 0, 180, 40],
            scale: 2.0,
            interface: Interface {
                panel: [200; 3],
                text: [20, 30, 40],
                ..Interface::DARK
            },
            point: [x, 10],
            clicks,
            modifiers: Default::default(),
        }
    }

    /// The part that shows, in what a plug-in draws in, as AE 26.2.1 says it: a comp
    /// panel's and a control's, then twice as large and moved by 5, 3; and back.
    #[test]
    fn clip_bounds_are_of_what_is_drawn_in() {
        let _canvas = canvas();
        let on = &crate::drawbot::SURFACE_SUITE;
        let none = std::ptr::null_mut::<ae::_DRAWBOT_SurfaceRef>;
        let twice = ae::DRAWBOT_MatrixF32 {
            mat: [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [5.0, 3.0, 1.0]],
        };
        // SAFETY: the runner's own suite, values and out pointers of our own.
        unsafe {
            let shows = || {
                let mut r: ae::DRAWBOT_Rect32 = std::mem::zeroed();
                let mut scale = 0.0;
                assert_eq!(on.GetClipBounds.unwrap()(none(), &mut r), 0);
                let of = on.GetTransformToScreenScale.unwrap();
                assert_eq!(of(none(), &mut scale), 0);
                ([r.left, r.top, r.width, r.height], scale)
            };
            let transform = || assert_eq!(on.Transform.unwrap()(none(), &twice), 0);
            for (frame, first, then) in [
                (
                    [-279, -150, 600, 330],
                    [-279, -150, 879, 480],
                    [-142, -77, 440, 241],
                ),
                ([52, 324, 289, 366], [52, 324, 237, 42], [23, 160, 119, 22]),
            ] {
                crate::drawbot::begin(frame, 1.0);
                assert_eq!(shows(), (first, 1.0));
                assert_eq!(on.PushStateStack.unwrap()(none()), 0);
                transform();
                assert_eq!(shows(), (then, 2.0));
                assert_eq!(on.PopStateStack.unwrap()(none()), 0);
                assert_eq!(shows(), (first, 1.0));
            }
            // What is clipped while it is twice as large is as large as it says.
            crate::drawbot::begin([0, 0, 100, 100], 1.0);
            transform();
            let part = ae::DRAWBOT_Rect32 {
                left: 4,
                top: 0,
                width: 10,
                height: 10,
            };
            let clip = on.Clip.unwrap();
            assert_eq!(clip(none(), std::ptr::null_mut(), &part), 0);
            assert_eq!(shows().0, [4, 0, 10, 10]);
            crate::drawbot::end();
        }
    }

    #[test]
    fn a_plugin_draws_its_control_and_follows_the_pointer() {
        let _canvas = canvas();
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
        assert!(matches!(shadow, DrawCmd::Fill { color, .. } if *color == [0.3, 0.3, 0.3, 0.75]));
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

    /// The callbacks of an event in the Composition panel go from the layer to
    /// the composition to the panel, and back; in Effect Controls nowhere.
    #[test]
    fn points_go_between_the_layer_and_the_panel() {
        let over = Over {
            window: Window::Comp,
            // A quarter turn, twice as large, moved.
            to_comp: affine([0.0, 2.0, -2.0, 0.0, 100.0, 50.0]),
            middle: [100.0, 50.0],
            to_frame: [0.5, 0.0, 0.0, 0.5, 10.0, 20.0],
        };
        let mut picture = Picture {
            over,
            took_matrix: Cell::new(false),
            took_points: Cell::new(false),
        };
        let refcon: *mut c_void = (&raw mut picture).cast();
        let fixed = |v: f64| (v * 65536.0) as ae::PF_Fixed;
        let mut at = ae::PF_FixedPoint {
            x: fixed(10.0),
            y: fixed(5.0),
        };
        let place = |at: &ae::PF_FixedPoint| [unfixed(at.x), unfixed(at.y)];
        let context = std::ptr::null_mut();
        // SAFETY: this event's view, and a point.
        unsafe {
            assert_eq!(layer_to_comp(refcon, context, 0, 30, &mut at), 0);
            assert_eq!(place(&at), [90.0, 70.0]);
            assert_eq!(source_to_frame(refcon, context, &mut at), 0);
            assert_eq!(place(&at), [55.0, 55.0]);
            assert_eq!(frame_to_source(refcon, context, &mut at), 0);
            assert_eq!(comp_to_layer(refcon, context, 0, 30, &mut at), 0);
            assert_eq!(place(&at), [10.0, 5.0]);
            let null = std::ptr::null_mut();
            assert_eq!(layer_to_comp(null, context, 0, 30, &mut at), 0);
            assert_eq!(place(&at), [10.0, 5.0]);
            let (mut exists, mut matrix) = (0, std::mem::zeroed::<ae::PF_FloatMatrix>());
            let done = comp_to_layer_matrix(refcon, context, 0, 30, &mut exists, &mut matrix);
            assert_eq!((done, exists), (0, 1));
            // (90, 70) as a row before it is (10, 5).
            let m = matrix.mat;
            let to = |i: usize| 90.0 * m[0][i] + 70.0 * m[1][i] + m[2][i];
            assert_eq!([to(0), to(1), to(2)], [10.0, 5.0, 1.0]);
            // Further right is further away, seen by a camera.
            picture.over.to_comp = [[2.0, 1.0, 0.01], [0.0, 2.0, 0.0], [0.0, 0.0, 1.0]];
            let refcon: *mut c_void = (&raw mut picture).cast();
            (at.x, at.y) = (fixed(100.0), fixed(50.0));
            assert_eq!(layer_to_comp(refcon, context, 0, 30, &mut at), 0);
            assert_eq!(place(&at), [100.0, 100.0]);
            assert_eq!(comp_to_layer(refcon, context, 0, 30, &mut at), 0);
            assert_eq!(place(&at), [100.0, 50.0]);
            // The matrix is right there, and nearly right next to it.
            assert_eq!(layer_to_comp_matrix(refcon, context, 0, 30, &mut matrix), 0);
            let m = matrix.mat;
            assert_eq!([m[0][2], m[1][2], m[2][2]], [0.0, 0.0, 1.0]);
            for (x, off) in [(100.0, 1e-9), (102.0, 0.03), (98.0, 0.03)] {
                let near = |i: usize| x * m[0][i] + 50.0 * m[1][i] + m[2][i];
                let w = 1.0 + 0.01 * x;
                let exact = [2.0 * x / w, (x + 100.0) / w];
                assert!((near(0) - exact[0]).abs() < off, "{x}");
                assert!((near(1) - exact[1]).abs() < off, "{x}");
            }
        }
    }

    /// Without `PF_CustomEFlag_COMP` there are no handles, and BAE asks once.
    #[test]
    fn a_plugin_without_handles_says_so() {
        let module = set_up("Bar", bar);
        let mut handles = event(UiEventKind::Draw, 0, 0);
        let same = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        handles.over = Some(Over {
            window: Window::Comp,
            to_comp: affine(same),
            middle: [0.0; 2],
            to_frame: same,
        });
        let question = dialog(DialogAction::Event(handles), vec![ParamValue::Float(1.0)]);
        let mut editors = Editors::default();
        let done = module.event(&mut editors, question, handles, Asks::none());
        assert!(done.unwrap().ui.unwrap().never);
        assert!(editors.all.is_empty());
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
