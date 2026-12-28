//! What a plug-in keeps of an effect besides its parameters: AE's sequence data. A
//! plug-in works with it as it likes and packs it up ("flattens" it) for the
//! project, where it is the effect's [`bae_model::effect::STATE_ATTR`].

use super::*;
use bae_aex_host::ipc::{Kept, KeptData};

/// What there is around an effect that is set up, as BAE sends it with a frame: AE answers
/// about the comp in SEQUENCE_SETUP too (26.2.1).
#[derive(Clone, Copy)]
pub struct Around<'a> {
    /// The parameters' values, the input layer left out.
    pub values: &'a [ParamValue],
    /// The layers of its comp.
    pub comp: &'a [CompLayer],
    pub context: &'a FrameContext,
    /// Of the frame it is set up for.
    pub depth: Depth,
}

impl Module {
    /// An instance of the effect, BAE's `id`, on the layer of `when` (its
    /// sequence setup, given the layer's size and timing as AE gives them): one
    /// that has what the plug-in `kept` of it, or else a new one.
    pub fn instance(
        &self,
        id: u64,
        when: &When,
        input: [i32; 2],
        kept: &Kept,
    ) -> Result<Instance, Error> {
        self.instance_in(id, when, input, kept, None)
    }

    /// [`Self::instance`], with what there is `around` it.
    pub fn instance_in(
        &self,
        id: u64,
        when: &When,
        input: [i32; 2],
        kept: &Kept,
        around: Option<Around<'_>>,
    ) -> Result<Instance, Error> {
        self.instance_for(id, when, input, kept, false, around)
    }

    /// [`Self::instance`] for rendering only. AE (26.2.1) never renders with what
    /// SEQUENCE_SETUP made, whatever the plug-in's flags say and also when it made
    /// nothing: it has it packed up and renders with what the plug-in unpacks. A
    /// plug-in may get ready to render only there.
    pub fn render_instance(
        &self,
        id: u64,
        when: &When,
        input: [i32; 2],
        kept: &Kept,
    ) -> Result<Instance, Error> {
        self.render_instance_in(id, when, input, kept, None)
    }

    /// [`Self::render_instance`], with what there is `around` it.
    pub fn render_instance_in(
        &self,
        id: u64,
        when: &When,
        input: [i32; 2],
        kept: &Kept,
        around: Option<Around<'_>>,
    ) -> Result<Instance, Error> {
        let mut instance = self.instance_for(id, when, input, kept, true, around)?;
        if kept.data.is_some() {
            return Ok(instance);
        }
        match self.pack(when, input, instance.sequence) {
            Ok(flat) => {
                let made = instance.sequence;
                instance.sequence = std::ptr::null_mut();
                if !self.flattens_in_place() && flat != made {
                    instance.first = made;
                }
                match self.sequence(&instance, when, input, Some(flat), around) {
                    Ok(sequence) => instance.sequence = sequence,
                    Err(e) => {
                        self.forget(instance);
                        return Err(e);
                    }
                }
            }
            Err(e) => eprintln!("bae-aex-runner: it renders as it was set up: {e}"),
        }
        Ok(instance)
    }

    fn instance_for(
        &self,
        id: u64,
        when: &When,
        input: [i32; 2],
        kept: &Kept,
        render_only: bool,
        around: Option<Around<'_>>,
    ) -> Result<Instance, Error> {
        let flat = kept.data.as_ref().map(|KeptData(data)| packed(data));
        let mut instance = Instance {
            id,
            sequence: std::ptr::null_mut(),
            first: std::ptr::null_mut(),
            render_only,
            made_on: (*when, input),
            kept: kept.id,
            pre_renders: Vec::new(),
            asked_values: Vec::new(),
            asked_moments: Vec::new(),
            unheard: Vec::new(),
            handed: Vec::new(),
            times: Default::default(),
            renders: Default::default(),
            missed: 0,
        };
        instance.sequence = self.sequence(&instance, when, input, flat, around)?;
        Ok(instance)
    }

    /// Has the plug-in pack up `sequence`, as a copy or else in place.
    /// It is told about the layer as when it was set up (AE).
    fn pack(
        &self,
        when: &When,
        input: [i32; 2],
        sequence: ae::PF_Handle,
    ) -> Result<ae::PF_Handle, Error> {
        let mut call = Call {
            setup_layer: Some(*when),
            sequence,
            ..Call::default()
        };
        let mut in_data = self.in_data(&mut call);
        layer_in_data(&mut in_data, when, self.smart(), input);
        in_data.sequence_data = sequence;
        let (cmd, name) = if self.flattens_in_place() {
            (ae::PF_Cmd_SEQUENCE_FLATTEN as u32, "SEQUENCE_FLATTEN")
        } else {
            let copy = ae::PF_Cmd_GET_FLATTENED_SEQUENCE_DATA as u32;
            (copy, "GET_FLATTENED_SEQUENCE_DATA")
        };
        let null = std::ptr::null_mut();
        let out = self.run(cmd, name, &mut in_data, null, null.cast(), null.cast())?;
        Ok(out.sequence_data)
    }

    /// The sequence data of `instance`, from the `flat` one AE has in a
    /// project (null: it has nothing), or new.
    fn sequence(
        &self,
        instance: &Instance,
        when: &When,
        input: [i32; 2],
        flat: Option<ae::PF_Handle>,
        around: Option<Around<'_>>,
    ) -> Result<ae::PF_Handle, Error> {
        let run = |cmd, name, sequence, in_flags| {
            let mut call = Call {
                setup_layer: Some(*when),
                sequence,
                ..Call::default()
            };
            if let Some(Around {
                values,
                comp,
                context,
                depth,
            }) = around
            {
                let none = || World {
                    width: 0,
                    height: 0,
                    depth,
                    origin: [0, 0],
                    pixels: &mut [],
                };
                let (mut a, mut b) = (none(), none());
                let frame = self.frame_call(
                    instance,
                    *when,
                    values,
                    &mut a,
                    &mut [],
                    &mut [],
                    comp,
                    context,
                    &mut b,
                );
                call.frame = frame?.frame;
            }
            let mut in_data = self.in_data(&mut call);
            layer_in_data(&mut in_data, when, self.smart(), input);
            in_data.current_time = 0;
            in_data.sequence_data = sequence;
            in_data.in_flags = in_flags;
            let null = std::ptr::null_mut();
            let out = self.run(cmd, name, &mut in_data, null, null.cast(), null.cast());
            let mut wanted = None;
            if let Some(frame) = call.frame.as_mut() {
                wanted = frame.layers_wanted;
                let made = std::mem::take(&mut frame.arbitrary);
                self.dispose_arbitrary(made);
            }
            let made = out?.sequence_data;
            // It is set up again once BAE has sent what it asked about the comp's layers.
            if let Some(what) = wanted {
                self.set_down(made);
                return Err(Error::NeedsLayers(what));
            }
            Ok(made)
        };
        if let Some(flat) = flat {
            let flags = match instance.render_only {
                true => ae::PF_InFlag_PROJECT_IS_RENDER_ONLY as _,
                false => ae::PF_InFlag_NONE as _,
            };
            let cmd = ae::PF_Cmd_SEQUENCE_RESETUP as u32;
            let again = run(cmd, "SEQUENCE_RESETUP", flat, flags);
            match again {
                // (The same one: it has nothing to unpack.)
                Ok(live) => return Ok(live),
                Err(e @ Error::NeedsLayers(_)) => return Err(e),
                // Of another version, say.
                Err(e) => eprintln!("bae-aex-runner: what the plug-in kept is left out: {e}"),
            }
        }
        run(
            ae::PF_Cmd_SEQUENCE_SETUP as u32,
            "SEQUENCE_SETUP",
            std::ptr::null_mut(),
            ae::PF_InFlag_NONE as _,
        )
    }

    /// What the plug-in keeps of `instance` besides its parameters, as AE saves
    /// it with a project. `None`: nothing.
    pub(crate) fn flattened(&self, instance: &mut Instance) -> Result<Option<Vec<u8>>, Error> {
        if instance.sequence.is_null() {
            return Ok(None);
        }
        let bytes = |flat| {
            // SAFETY: a handle of the runner's.
            unsafe { block(flat) }.map(|b| b.bytes().to_vec())
        };
        let (when, input) = instance.made_on;
        let flat = self.pack(&when, input, instance.sequence)?;
        let bytes = bytes(flat);
        if !self.flattens_in_place() {
            if flat == instance.sequence {
                return Ok(None);
            }
            // SAFETY: the copy was made for us.
            unsafe { host_dispose_handle(flat) };
            return Ok(bytes);
        }
        // The one it worked with is gone.
        instance.sequence = std::ptr::null_mut();
        let flat = Some(flat).filter(|flat| !flat.is_null());
        instance.sequence = self.sequence(instance, &when, input, flat, None)?;
        Ok(bytes)
    }

    /// To save what it keeps the plug-in packs up what it works with: not while
    /// a drag goes on. AE (26.2.1) has every plug-in do so that makes no copies,
    /// also one that does not say its data needs it.
    pub(crate) fn flattens_in_place(&self) -> bool {
        !self.caps().get_flattened_sequence_data
    }

    /// What the plug-in keeps of `instance`, if it is not as `before` any more; or
    /// if the project has nothing of it yet and `edited`: it may tell what it set
    /// by what it keeps (whose data somewhere else is this effect's).
    pub(super) fn changed(
        &self,
        instance: &mut Instance,
        before: &Option<Vec<u8>>,
        edited: bool,
    ) -> Option<KeptData> {
        let first = edited && instance.kept == 0;
        match self.flattened(instance) {
            Ok(now) if first || now != *before => now.map(KeptData),
            Ok(_) => None,
            Err(e) => {
                eprintln!("bae-aex-runner: what the plug-in keeps is not saved: {e}");
                None
            }
        }
    }
}

/// A handle of the runner's with `data`.
fn packed(data: &[u8]) -> ae::PF_Handle {
    let handle = new_handle(data.len());
    // SAFETY: a new handle of that size.
    if let Some(b) = unsafe { block(handle) } {
        b.bytes_mut().copy_from_slice(data);
    }
    handle
}

#[cfg(test)]
mod tests {
    use super::super::dialog::tests::{dialog, set_up};
    use super::super::events::tests::{canvas, event, suite};
    use super::*;
    use bae_aex_host::ipc::{Dialog, DialogAction, DialogResult};
    use bae_aex_host::ui::{DrawCmd, PathEl, UiEventKind};

    /// An effect with a number in its sequence data, which a click, a drag and
    /// the watched parameter set, and which is as wide as the bar it draws. It
    /// works with `b'L'` and the number, which is never saved: `b'F'` and the
    /// number are. `COPIES`: it can make those while it goes on with the others.
    unsafe extern "C" fn number<const COPIES: bool>(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        params: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        const GET_FLAT: u32 = ae::PF_Cmd_GET_FLATTENED_SEQUENCE_DATA as u32;
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            let has = |h: ae::PF_Handle, kind: u8| {
                let b = block(h).unwrap().bytes_mut();
                assert!(b.len() == 2 && b[0] == kind, "{b:?}");
                &mut b[1]
            };
            let new = |kind, number| {
                let h = new_handle(2);
                block(h)
                    .unwrap()
                    .data
                    .cast::<[u8; 2]>()
                    .write([kind, number]);
                h
            };
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags = (ae::PF_OutFlag_CUSTOM_UI
                        | ae::PF_OutFlag_SEQUENCE_DATA_NEEDS_FLATTENING)
                        as _;
                    if COPIES {
                        o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_GET_FLATTENED_SEQUENCE_DATA as _;
                    }
                }
                c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                    let mut value: ae::PF_ParamDef = std::mem::zeroed();
                    value.param_type = ae::PF_Param_FLOAT_SLIDER;
                    value.ui_flags = ae::PF_PUI_CONTROL as _;
                    value.flags = ae::PF_ParamFlag_SUPERVISE as _;
                    (value.ui_width, value.ui_height) = (200, 40);
                    i.inter.add_param.unwrap()(i.effect_ref, -1, &mut value);
                    o.num_params = 2;
                }
                c if c == ae::PF_Cmd_SEQUENCE_SETUP as u32 => o.sequence_data = new(b'L', 1),
                c if c == ae::PF_Cmd_SEQUENCE_RESETUP as u32 => {
                    let flat = block(i.sequence_data).unwrap();
                    if flat.size != 2 {
                        return ae::PF_Err_INTERNAL_STRUCT_DAMAGED as _;
                    }
                    let number = *has(i.sequence_data, b'F');
                    host_dispose_handle(i.sequence_data);
                    o.sequence_data = new(b'L', number);
                }
                c if c == ae::PF_Cmd_SEQUENCE_FLATTEN as u32 => {
                    assert!(!COPIES);
                    let number = *has(i.sequence_data, b'L');
                    host_dispose_handle(i.sequence_data);
                    // (No number: nothing to keep.)
                    o.sequence_data = match number {
                        0 => std::ptr::null_mut(),
                        number => new(b'F', number),
                    };
                }
                GET_FLAT => o.sequence_data = new(b'F', *has(i.sequence_data, b'L')),
                c if c == ae::PF_Cmd_SEQUENCE_SETDOWN as u32 => {
                    has(i.sequence_data, b'L');
                    host_dispose_handle(i.sequence_data);
                }
                c if c == ae::PF_Cmd_USER_CHANGED_PARAM as u32 => {
                    let value = (**params.add(1)).u.fs_d.value;
                    *has(i.sequence_data, b'L') = value as u8;
                }
                c if c == ae::PF_Cmd_EVENT as u32 => {
                    let e = &mut *extra.cast::<ae::PF_EventExtra>();
                    let number = has(i.sequence_data, b'L');
                    match e.e_type as i64 {
                        k if k == ae::PF_Event_DO_CLICK as i64 || k == ae::PF_Event_DRAG as i64 => {
                            *number = e.u.do_click.screen_point.h as u8;
                            e.u.do_click.send_drag = 1;
                        }
                        k if k == ae::PF_Event_DRAW as i64 => {
                            let ui: &ae::PF_EffectCustomUISuite1 =
                                suite(i, ae::kPFEffectCustomUISuite, 1);
                            let bot: &ae::DRAWBOT_DrawbotSuite1 =
                                suite(i, ae::kDRAWBOT_DrawSuite, 1);
                            let surface: &ae::DRAWBOT_SurfaceSuite1 =
                                suite(i, ae::kDRAWBOT_SurfaceSuite, 2);
                            let mut drawing = std::ptr::null_mut();
                            let mut canvas = std::ptr::null_mut();
                            ui.PF_GetDrawingReference.unwrap()(e.contextH, &mut drawing);
                            bot.GetSurface.unwrap()(drawing, &mut canvas);
                            let color = ae::DRAWBOT_ColorRGBA {
                                red: 1.0,
                                green: 1.0,
                                blue: 1.0,
                                alpha: 1.0,
                            };
                            let bar = ae::DRAWBOT_RectF32 {
                                left: 0.0,
                                top: 0.0,
                                width: f32::from(*number),
                                height: 1.0,
                            };
                            surface.PaintRect.unwrap()(canvas, &color, &bar);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        0
    }

    /// An effect that says which commands it got about its sequence data: the
    /// command, whether it is told the project is for rendering only, and the
    /// data's first byte, which is `b'S'` once set up, `b'F'` packed and `b'R'`
    /// unpacked. `COPIES`: it packs up a copy. `MAKES`: its setup makes some.
    unsafe extern "C" fn unpacked<const COPIES: bool, const MAKES: bool>(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            let had = block(i.sequence_data).map_or(b'-', |b| *b.data.cast::<u8>());
            let c = cmd as u32;
            if c == ae::PF_Cmd_GLOBAL_SETUP as u32 {
                o.global_data = packed(b"W");
                if COPIES {
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_GET_FLATTENED_SEQUENCE_DATA as _;
                }
                return 0;
            }
            // Where plug-ins read it as often as in `in_data`.
            assert!(!o.global_data.is_null() && o.global_data == i.global_data);
            let (name, now) = match c {
                c if c == ae::PF_Cmd_SEQUENCE_SETUP as u32 => ("setup", b'S'),
                c if c == ae::PF_Cmd_SEQUENCE_RESETUP as u32 => ("resetup", b'R'),
                c if c == ae::PF_Cmd_SEQUENCE_FLATTEN as u32 => ("flatten", b'F'),
                c if c == ae::PF_Cmd_GET_FLATTENED_SEQUENCE_DATA as u32 => ("copy", b'F'),
                c if c == ae::PF_Cmd_SEQUENCE_SETDOWN as u32 => ("setdown", 0),
                _ => return 0,
            };
            TOLD.with_borrow_mut(|told| {
                told.push(format!("{name} {} {}", i.in_flags, had as char));
            });
            if name != "copy" {
                host_dispose_handle(i.sequence_data);
            }
            // (Nothing stays nothing until it is unpacked.)
            o.sequence_data = match now {
                0 => std::ptr::null_mut(),
                b'S' if !MAKES => std::ptr::null_mut(),
                b'F' if had == b'-' => std::ptr::null_mut(),
                now => packed(&[now]),
            };
        }
        0
    }

    /// An effect that keeps a handle of nothing, and has a parameter with data of
    /// nothing. AE gives such handles no address.
    unsafe extern "C" fn nothing(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        extra: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command, and handles of the runner's.
        unsafe {
            let (i, o) = (&mut *in_data, &mut *out_data);
            let empty = |h: ae::PF_Handle| assert!(!h.is_null() && host_lock_handle(h).is_null());
            match cmd as u32 {
                c if c == ae::PF_Cmd_GLOBAL_SETUP as u32 => {
                    o.out_flags = ae::PF_OutFlag_SEQUENCE_DATA_NEEDS_FLATTENING as _;
                    o.out_flags2 = ae::PF_OutFlag2_SUPPORTS_GET_FLATTENED_SEQUENCE_DATA as _;
                }
                c if c == ae::PF_Cmd_PARAMS_SETUP as u32 => {
                    let mut def: ae::PF_ParamDef = std::mem::zeroed();
                    def.param_type = ae::PF_Param_ARBITRARY_DATA;
                    def.u.arb_d.dephault = new_handle(0).cast();
                    i.inter.add_param.unwrap()(i.effect_ref, -1, &mut def);
                    o.num_params = 2;
                }
                c if c == ae::PF_Cmd_SEQUENCE_SETUP as u32
                    || c == ae::PF_Cmd_GET_FLATTENED_SEQUENCE_DATA as u32 =>
                {
                    o.sequence_data = new_handle(0);
                }
                c if c == ae::PF_Cmd_SEQUENCE_RESETUP as u32 => empty(i.sequence_data),
                c if c == ae::PF_Cmd_SEQUENCE_SETDOWN as u32 => {
                    host_dispose_handle(i.sequence_data);
                }
                c if c == ae::PF_Cmd_ARBITRARY_CALLBACK as u32 => {
                    let e = &mut *extra.cast::<ae::PF_ArbParamsExtra>();
                    match e.which_function as u32 {
                        f if f == ae::PF_Arbitrary_FLAT_SIZE_FUNC as u32 => {
                            let of = &e.u.flat_size_func_params;
                            empty(of.arbH.cast());
                            *of.flat_data_sizePLu = 0;
                        }
                        f if f == ae::PF_Arbitrary_FLATTEN_FUNC as u32 => {
                            assert_eq!(e.u.flatten_func_params.buf_sizeLu, 0);
                        }
                        f if f == ae::PF_Arbitrary_UNFLATTEN_FUNC as u32 => {
                            let from = &e.u.unflatten_func_params;
                            assert_eq!(from.buf_sizeLu, 0);
                            *from.arbPH = new_handle(0).cast();
                        }
                        f if f == ae::PF_Arbitrary_DISPOSE_FUNC as u32 => {
                            host_dispose_handle(e.u.dispose_func_params.arbH.cast());
                        }
                        _ => return ae::PF_Err_BAD_CALLBACK_PARAM as _,
                    }
                }
                _ => {}
            }
        }
        0
    }

    /// Data of nothing is saved, comes back, and is the plug-in's to change.
    #[test]
    fn data_of_nothing_is_kept() {
        let module = set_up("Nothing", nothing);
        let when = crate::host::tests::still_frame();
        let mut instance = module.instance(1, &when, [4, 2], &Kept::default()).unwrap();
        let saved = module.flattened(&mut instance).unwrap();
        assert_eq!(saved.as_deref(), Some(&[][..]));
        module.forget(instance);
        let kept = Kept::new(saved.unwrap());
        let mut again = module.instance(2, &when, [4, 2], &kept).unwrap();
        // SAFETY: the instance's handle.
        let its = unsafe { block(again.sequence) }.unwrap();
        assert!(its.bytes().is_empty() && its.bytes_mut().is_empty());
        // It grows, and shrinks to nothing.
        // SAFETY: as above.
        unsafe {
            assert_eq!(host_resize_handle(3, &mut again.sequence), 0);
            block(again.sequence)
                .unwrap()
                .bytes_mut()
                .copy_from_slice(b"abc");
            assert_eq!(block(again.sequence).unwrap().bytes(), b"abc");
            assert_eq!(host_resize_handle(0, &mut again.sequence), 0);
        }
        assert_eq!(
            module.flattened(&mut again).unwrap().as_deref(),
            Some(&[][..])
        );
        module.forget(again);
        let made = module.unflatten(1, &[]).unwrap();
        assert_eq!(module.flatten(1, made).unwrap(), Vec::<u8>::new());
        module.dispose_arbitrary(vec![(1, made)]);
    }

    thread_local! {
        static TOLD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Measured in AE 26.2.1 with an effect just added: SEQUENCE_SETUP, packed,
    /// then unpacked for the render project; one from a project is unpacked for
    /// it straight away. What the user works with is told otherwise.
    #[test]
    fn what_is_rendered_was_unpacked() {
        let when = crate::host::tests::still_frame();
        let told = |module: &Module, kept: &Kept, renders: bool| {
            let instance = match renders {
                true => module.render_instance(1, &when, [4, 2], kept),
                false => module.instance(1, &when, [4, 2], kept),
            };
            let instance = instance.unwrap();
            // SAFETY: the instance's handle.
            let has = unsafe { *block(instance.sequence).unwrap().data.cast::<u8>() };
            assert_eq!(has, if renders || kept.id != 0 { b'R' } else { b'S' });
            module.forget(instance);
            TOLD.take().join(", ")
        };
        let new = Kept::default();
        let saved = Kept::new(b"F".to_vec());
        let in_place = set_up("InPlace", unpacked::<false, true>);
        assert_eq!(
            told(&in_place, &new, true),
            "setup 0 -, flatten 0 S, resetup 1 F, setdown 0 R"
        );
        let copies = set_up("Copies", unpacked::<true, true>);
        assert_eq!(
            told(&copies, &new, true),
            "setup 0 -, copy 0 S, resetup 1 F, setdown 0 R, setdown 0 S"
        );
        for module in [&in_place, &copies] {
            assert_eq!(told(module, &new, false), "setup 0 -, setdown 0 S");
            assert_eq!(told(module, &saved, false), "resetup 0 F, setdown 0 R");
            assert_eq!(told(module, &saved, true), "resetup 1 F, setdown 0 R");
        }
        let nothing = set_up("Nothing", unpacked::<false, false>);
        assert_eq!(
            told(&nothing, &new, true),
            "setup 0 -, flatten 0 -, resetup 1 -, setdown 0 R"
        );
        let new = nothing.answer(dialog(DialogAction::New, vec![]), Asks::none());
        assert_eq!(bytes(&new.unwrap()), None);
    }

    /// An effect that asks about its comp when it is set up, and for who is its layer's
    /// parent if it is `CURIOUS`.
    unsafe extern "C" fn asks_early<const CURIOUS: bool>(
        cmd: ae::PF_Cmd,
        in_data: *mut ae::PF_InData,
        out_data: *mut ae::PF_OutData,
        _: ae::PF_ParamList,
        _: *mut ae::PF_LayerDef,
        _: *mut c_void,
    ) -> ae::PF_Err {
        // SAFETY: the host's structs of each command, and its suites.
        unsafe {
            let (i, o) = (&*in_data, &mut *out_data);
            if cmd as u32 == ae::PF_Cmd_SEQUENCE_SETDOWN as u32 {
                TOLD.with_borrow_mut(|told| told.push("setdown".into()));
                host_dispose_handle(i.sequence_data);
            }
            if cmd as u32 != ae::PF_Cmd_SEQUENCE_SETUP as u32 {
                return 0;
            }
            o.sequence_data = packed(b"S");
            let own: &ae::AEGP_PFInterfaceSuite1 = suite(i, ae::kAEGPPFInterfaceSuite, 1);
            let layers: &ae::AEGP_LayerSuite9 =
                suite(i, ae::kAEGPLayerSuite, ae::kAEGPLayerSuiteVersion9 as i32);
            let comps: &ae::AEGP_CompSuite12 =
                suite(i, ae::kAEGPCompSuite, ae::kAEGPCompSuiteVersion12 as i32);
            let (mut layer, mut comp) = (std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(
                own.AEGP_GetEffectLayer.unwrap()(i.effect_ref, &mut layer),
                0
            );
            assert_eq!(layers.AEGP_GetLayerParentComp.unwrap()(layer, &mut comp), 0);
            let (mut fps, mut n) = (0.0, 0);
            assert_eq!(comps.AEGP_GetCompFramerate.unwrap()(comp, &mut fps), 0);
            assert_eq!(layers.AEGP_GetCompNumLayers.unwrap()(comp, &mut n), 0);
            let mut parent = std::ptr::null_mut();
            let known = CURIOUS && layers.AEGP_GetLayerParent.unwrap()(layer, &mut parent) == 0;
            TOLD.with_borrow_mut(|told| told.push(format!("{fps} {n} {known}")));
        }
        0
    }

    /// The comp is there in SEQUENCE_SETUP (AE 26.2.1); what the plug-in asked about the
    /// layers that did not come is sent, and it is set up again.
    #[test]
    fn the_comp_is_there_when_it_is_set_up() {
        let when = crate::host::tests::still_frame();
        let mut comp = [layer(when.layer.id), layer(77)];
        let context = FrameContext {
            comp: Some(CompInfo {
                frame_rate: [2997, 100],
                ..CompInfo::default()
            }),
            ..FrameContext::default()
        };
        let set = |module: &Module, comp: &[CompLayer]| {
            let around = Around {
                values: &[],
                comp,
                context: &context,
                depth: Depth::Eight,
            };
            let made = module.instance_in(1, &when, [4, 2], &Kept::default(), Some(around));
            let made = made.map(|instance| module.forget(instance));
            (made, TOLD.take().join(", "))
        };
        let (made, told) = set(&set_up("Early", asks_early::<false>), &comp);
        assert!(made.is_ok());
        assert_eq!(told, "29.97 2 false, setdown");
        let curious = set_up("Curious", asks_early::<true>);
        let (made, told) = set(&curious, &comp);
        assert!(matches!(made, Err(Error::NeedsLayers(_))));
        assert_eq!(told, "29.97 2 false, setdown");
        for l in &mut comp {
            l.facts = Some(Default::default());
        }
        let (made, told) = set(&curious, &comp);
        assert!(made.is_ok());
        assert_eq!(told, "29.97 2 true, setdown");
    }

    /// A layer of the comp, as BAE sends it to a plug-in that asked for none.
    fn layer(id: u32) -> CompLayer {
        CompLayer {
            id,
            start: 0.0,
            in_point: 0.0,
            out_point: 5.0,
            stretch: 1.0,
            adjustment: false,
            three_d: false,
            kind: bae_aex_host::ipc::LayerKind::Av,
            to_world: None,
            effects: Vec::new(),
            streams: Vec::new(),
            facts: None,
            tree: None,
            text_outlines: Vec::new(),
            nested: None,
            definitions: Vec::new(),
            keys: None,
        }
    }

    /// The question of `action`, about an effect whose plug-in kept `kept`.
    fn question(action: DialogAction, value: f64, kept: Option<&[u8]>) -> Dialog {
        let mut question = dialog(action, vec![ParamValue::Float(value)]);
        if let Some(kept) = kept {
            question.context.kept = Kept::new(kept.to_vec());
        }
        question
    }

    fn bytes(result: &DialogResult) -> Option<&[u8]> {
        result.kept.as_ref().map(|KeptData(b)| b.as_slice())
    }

    fn a_number_is_kept<const COPIES: bool>() {
        let module = set_up("Number", number::<COPIES>);
        let mut editors = Editors::default();
        // How wide the bar is, and what is to be saved.
        let mut ask = |kind, x, kept: Option<&[u8]>| {
            let event = event(kind, x, 1);
            let question = question(DialogAction::Event(event), 0.0, kept);
            let result = module
                .event(&mut editors, question, event, Asks::none())
                .unwrap();
            let DrawCmd::Fill { path, .. } = &result.ui.as_ref().unwrap().drawing[0] else {
                panic!("{:?}", result.ui);
            };
            let PathEl::Line([wide, _]) = path[1] else {
                panic!("{path:?}");
            };
            (wide, bytes(&result).map(<[u8]>::to_vec))
        };
        // A new effect, and drawing it is no change.
        assert_eq!(ask(UiEventKind::Draw, 0, None), (1.0, None));
        // One that packs up in place is not asked to until the button is up.
        let during = |number: u8| COPIES.then(|| vec![b'F', number]);
        let mut now = None;
        for (kind, x) in [
            (UiEventKind::Click, 20),
            (UiEventKind::Drag { last: false }, 30),
            (UiEventKind::Drag { last: false }, 30),
        ] {
            let (wide, kept) = ask(kind, x, now.as_deref());
            assert_eq!(wide, x as f32);
            let same = now == during(x as u8);
            assert_eq!(kept, during(x as u8).filter(|_| !same));
            now = kept.or(now);
        }
        let last = UiEventKind::Drag { last: true };
        let (_, kept) = ask(last, 40, now.as_deref());
        assert_eq!(kept.as_deref(), Some(&b"F\x28"[..]));
        assert_eq!(ask(UiEventKind::Draw, 0, kept.as_deref()), (40.0, None));
        // A click that sets it to what it is.
        let again = ask(UiEventKind::Click, 40, kept.as_deref());
        assert_eq!(again, (40.0, None));
        assert_eq!(ask(last, 40, kept.as_deref()), (40.0, None));
        // Undone, and of another version of the plug-in: as a new one.
        assert_eq!(ask(UiEventKind::Draw, 0, Some(b"F\x14")), (20.0, None));
        assert_eq!(ask(UiEventKind::Draw, 0, Some(b"F?!")), (1.0, None));
        assert_eq!(ask(UiEventKind::Draw, 0, None), (1.0, None));
        module.close_all(editors);

        // The user changed a parameter.
        let change = |value, kept: &[u8]| {
            let question = question(DialogAction::Changed(1), value, Some(kept));
            let result = module.answer(question, Asks::none()).unwrap();
            bytes(&result).map(<[u8]>::to_vec)
        };
        assert_eq!(change(50.0, b"F\x14").as_deref(), Some(&b"F\x32"[..]));
        assert_eq!(change(20.0, b"F\x14"), None);
        // What an AE project has of a new one.
        let new = question(DialogAction::New, 0.0, None);
        let new = module.answer(new, Asks::none()).unwrap();
        assert_eq!(bytes(&new), Some(&b"F\x01"[..]));
        // What it let go of is not looked at again.
        let none = change(0.0, b"F\x14");
        assert_eq!(none.as_deref(), COPIES.then_some(&b"F\0"[..]));
    }

    #[test]
    fn what_a_plugin_keeps_comes_back_when_it_changes() {
        let _canvas = canvas();
        a_number_is_kept::<true>();
        a_number_is_kept::<false>();
    }
}
