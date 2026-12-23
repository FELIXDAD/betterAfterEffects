//! What a plug-in keeps of an effect besides its parameters: AE's sequence data. A
//! plug-in works with it as it likes and packs it up ("flattens" it) for the
//! project, where it is the effect's [`bae_model::effect::STATE_ATTR`].

use super::*;
use bae_aex_host::ipc::{Kept, KeptData};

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
        let flat = kept.data.as_ref().map(|KeptData(data)| {
            let handle = new_handle(data.len());
            // SAFETY: a new handle of that size.
            if let Some(b) = unsafe { block(handle) } {
                // SAFETY: as above.
                unsafe { std::slice::from_raw_parts_mut(b.data.cast(), data.len()) }
                    .copy_from_slice(data);
            }
            handle
        });
        Ok(Instance {
            id,
            sequence: self.sequence(when, input, flat)?,
            made_on: (*when, input),
            kept: kept.id,
            pre_renders: Vec::new(),
            asked_values: Vec::new(),
        })
    }

    /// The sequence data of an instance, from the `flat` one AE has in a
    /// project, or new.
    fn sequence(
        &self,
        when: &When,
        input: [i32; 2],
        flat: Option<ae::PF_Handle>,
    ) -> Result<ae::PF_Handle, Error> {
        let run = |cmd, name, sequence| {
            let mut call = Call {
                setup_layer: Some(*when),
                sequence,
                ..Call::default()
            };
            let mut in_data = self.in_data(&mut call);
            layer_in_data(&mut in_data, when, self.smart(), input);
            in_data.current_time = 0;
            in_data.sequence_data = sequence;
            let null = std::ptr::null_mut();
            let out = self.run(cmd, name, &mut in_data, null, null.cast(), null.cast())?;
            Ok(out.sequence_data)
        };
        if let Some(flat) = flat {
            let again = run(ae::PF_Cmd_SEQUENCE_RESETUP as u32, "SEQUENCE_RESETUP", flat);
            match again {
                // (The same one: it has nothing to unpack.)
                Ok(live) => return Ok(live),
                // Of another version, say.
                Err(e) => eprintln!("bae-aex-runner: what the plug-in kept is left out: {e}"),
            }
        }
        run(
            ae::PF_Cmd_SEQUENCE_SETUP as u32,
            "SEQUENCE_SETUP",
            std::ptr::null_mut(),
        )
    }

    /// What the plug-in keeps of `instance` besides its parameters, as AE saves
    /// it with a project. `None`: nothing.
    pub(crate) fn flattened(&self, instance: &mut Instance) -> Result<Option<Vec<u8>>, Error> {
        if instance.sequence.is_null() {
            return Ok(None);
        }
        let mut call = Call {
            sequence: instance.sequence,
            ..Call::default()
        };
        let mut in_data = self.in_data(&mut call);
        in_data.sequence_data = instance.sequence;
        let mut run = |cmd: u32, name| {
            let null = std::ptr::null_mut();
            self.run(cmd, name, &mut in_data, null, null.cast(), null.cast())
        };
        let bytes = |flat| {
            // SAFETY: a handle of the runner's.
            unsafe { block(flat) }.map(|b| {
                // SAFETY: the block's own bytes.
                unsafe { std::slice::from_raw_parts(b.data.cast::<u8>(), b.size) }.to_vec()
            })
        };
        if self.caps().get_flattened_sequence_data {
            let cmd = ae::PF_Cmd_GET_FLATTENED_SEQUENCE_DATA as u32;
            let copy = run(cmd, "GET_FLATTENED_SEQUENCE_DATA")?.sequence_data;
            if copy == instance.sequence {
                return Ok(None);
            }
            let bytes = bytes(copy);
            // SAFETY: the copy was made for us.
            unsafe { host_dispose_handle(copy) };
            return Ok(bytes);
        }
        if !self.flattens_in_place() {
            return Ok(bytes(instance.sequence));
        }
        let flat = run(ae::PF_Cmd_SEQUENCE_FLATTEN as u32, "SEQUENCE_FLATTEN")?.sequence_data;
        let bytes = bytes(flat);
        // The one it worked with is gone.
        instance.sequence = std::ptr::null_mut();
        let (when, input) = instance.made_on;
        let flat = Some(flat).filter(|flat| !flat.is_null());
        instance.sequence = self.sequence(&when, input, flat)?;
        Ok(bytes)
    }

    /// To save what it keeps the plug-in packs up what it works with: not while
    /// a drag goes on.
    pub(crate) fn flattens_in_place(&self) -> bool {
        self.out_flags & ae::PF_OutFlag_SEQUENCE_DATA_NEEDS_FLATTENING as u32 != 0
            && !self.caps().get_flattened_sequence_data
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
                let b = block(h).unwrap();
                let b = std::slice::from_raw_parts_mut(b.data.cast::<u8>(), b.size);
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
