//! Worlds, masks and sounds a plug-in has of its host outside the picture: blurred, on a
//! platform world, combined; the same numbers whatever the project is.

use std::ffi::c_void;
use std::mem::zeroed;

use after_effects_sys as ae;

use crate::{Ask, call};

/// # Safety
/// Called in a command or the idle hook of an AE host.
pub unsafe fn ask(a: &Ask) {
    if a.is("GLOBAL_SETUP") || a.is("SMART_RENDER 1 ") {
        // SAFETY: as the caller says.
        unsafe {
            worlds(a);
            mattes(a);
            sounds(a);
        }
    }
}

unsafe fn worlds(a: &Ask) {
    const S: &str = "AEGP World Suite";
    // SAFETY: the host's suite and its worlds; pixels are written inside them.
    unsafe {
        let suite: Option<&ae::AEGP_WorldSuite3> =
            a.suite(ae::kAEGPWorldSuite, ae::kAEGPWorldSuiteVersion3 as u32);
        let Some(s) = suite else { return };
        let (w, h) = (17, 9);
        for (kind, size) in [
            (ae::AEGP_WorldType_8, 4usize),
            (ae::AEGP_WorldType_16, 8),
            (ae::AEGP_WorldType_32, 16),
        ] {
            for radius in [0.0, 0.5, 1.0, 2.0, 5.0] {
                for (quality, straight) in [(1, 0), (1, 1), (0, 0)] {
                    let mut world = std::ptr::null_mut();
                    call!(s, AEGP_New(a.id(), kind as _, w, h, &mut world));
                    let mut pf: ae::PF_EffectWorld = zeroed();
                    call!(s, AEGP_FillOutPFEffectWorld(world, &mut pf));
                    let row = pf.rowbytes as usize;
                    let base = pf.data.cast::<u8>();
                    std::ptr::write_bytes(base, 0, row * h as usize);
                    // One opaque pixel in the middle: red all of it, green half.
                    let at = base.add(4 * row + 8 * size);
                    match size {
                        4 => at.cast::<[u8; 4]>().write_unaligned([255, 255, 128, 0]),
                        8 => at
                            .cast::<[u16; 4]>()
                            .write_unaligned([32768, 32768, 16384, 0]),
                        _ => at.cast::<[f32; 4]>().write_unaligned([1.0, 1.0, 0.5, 0.0]),
                    }
                    let e = call!(s, AEGP_FastBlur(radius, straight as _, quality as _, world));
                    let channel = |x: usize, y: usize, c: usize| {
                        let p = base.add(y * row + x * size);
                        match size {
                            4 => f64::from(*p.add(c)),
                            8 => f64::from(p.cast::<u16>().add(c).read_unaligned()),
                            _ => f64::from(p.cast::<f32>().add(c).read_unaligned()),
                        }
                    };
                    let short = |v: f64| {
                        if size == 16 {
                            format!("{v:.5}")
                        } else {
                            v.to_string()
                        }
                    };
                    let line: Vec<String> = (8..17).map(|x| short(channel(x, 4, 0))).collect();
                    let up: Vec<String> = (4..9).map(|y| short(channel(8, y, 0))).collect();
                    a.note(
                        S,
                        &format!(
                            "AEGP_FastBlur {} bytes {radius} quality {quality} straight {straight}",
                            size
                        ),
                        e,
                        format!(
                            "alpha across {} down {} red {} green {}",
                            line.join(" "),
                            up.join(" "),
                            short(channel(9, 4, 1)),
                            short(channel(9, 4, 2)),
                        ),
                    );
                    call!(s, AEGP_Dispose(world));
                }
            }
            let mut platform = std::ptr::null_mut();
            let e = call!(
                s,
                AEGP_NewPlatformWorld(a.id(), kind as _, 5, 3, &mut platform)
            );
            a.note(
                S,
                &format!("AEGP_NewPlatformWorld {size} bytes"),
                e,
                !platform.is_null(),
            );
            if e != 0 || platform.is_null() {
                continue;
            }
            let (mut first, mut second) = (std::ptr::null_mut(), std::ptr::null_mut());
            for (world, which) in [(&mut first, "first"), (&mut second, "second")] {
                let e = call!(
                    s,
                    AEGP_NewReferenceFromPlatformWorld(a.id(), platform, world)
                );
                a.note(
                    S,
                    &format!("AEGP_NewReferenceFromPlatformWorld {size} bytes {which}"),
                    e,
                    !world.is_null(),
                );
            }
            if first.is_null() || second.is_null() {
                continue;
            }
            let (mut ty, mut wide, mut high, mut row) = (-7, -7, -7, 7);
            call!(s, AEGP_GetType(first, &mut ty));
            call!(s, AEGP_GetSize(first, &mut wide, &mut high));
            call!(s, AEGP_GetRowBytes(first, &mut row));
            // Both are one picture.
            let base = |world| {
                let mut at = std::ptr::null_mut::<c_void>();
                let to = &raw mut at;
                match size {
                    4 => call!(s, AEGP_GetBaseAddr8(world, to.cast())),
                    8 => call!(s, AEGP_GetBaseAddr16(world, to.cast())),
                    _ => call!(s, AEGP_GetBaseAddr32(world, to.cast())),
                };
                at.cast::<u8>()
            };
            let (one, two) = (base(first), base(second));
            let shared = !one.is_null() && !two.is_null() && {
                one.write(42);
                two.read() == 42
            };
            let wide_enough = row as usize >= wide as usize * size;
            a.note(
                S,
                &format!("a reference of a platform world, {size} bytes"),
                0,
                format!(
                    "type {ty} {wide}x{high} rows long enough {wide_enough}, one picture {shared}"
                ),
            );
            call!(s, AEGP_Dispose(first));
            let e = call!(s, AEGP_DisposePlatformWorld(platform));
            a.note(
                S,
                &format!("AEGP_DisposePlatformWorld {size} bytes, a reference left"),
                e,
                "",
            );
            call!(s, AEGP_Dispose(second));
        }
    }
}

unsafe fn mattes(a: &Ask) {
    const S: &str = "AEGP Composite Suite";
    // SAFETY: the host's suite; both rows have as many pixels as is said.
    unsafe {
        let suite: Option<&ae::AEGP_CompositeSuite2> = a.suite(
            ae::kAEGPCompositeSuite,
            ae::kAEGPCompositeSuiteVersion2 as u32,
        );
        let Some(s) = suite else { return };
        let mask = [
            (255, 255, 255, 255),
            (0, 0, 0, 0),
            (128, 128, 128, 128),
            (255, 10, 200, 30),
            (200, 100, 50, 25),
            (255, 0, 0, 0),
            (60, 60, 0, 0),
        ];
        let pixel = |(alpha, red, green, blue)| ae::PF_Pixel {
            alpha,
            red,
            green,
            blue,
        };
        let source: Vec<ae::PF_Pixel> = mask.into_iter().map(pixel).collect();
        for flags in 0..=3 {
            let mut to = vec![pixel((200, 100, 50, 20)); mask.len()];
            let e = call!(
                s,
                AEGP_PrepTrackMatte(
                    mask.len() as _,
                    0,
                    source.as_ptr(),
                    flags as _,
                    to.as_mut_ptr()
                )
            );
            let said: Vec<String> = to
                .iter()
                .map(|p| format!("{},{},{},{}", p.alpha, p.red, p.green, p.blue))
                .collect();
            a.note(
                S,
                &format!("AEGP_PrepTrackMatte {flags}"),
                e,
                said.join(" "),
            );
        }
        let deep: Vec<[u16; 4]> = mask
            .iter()
            .map(|m| [m.0, m.1, m.2, m.3].map(|v| (u32::from(v) * 32768 / 255) as u16))
            .collect();
        for flags in 0..=3 {
            let mut to = vec![[25700u16, 12850, 6425, 2570]; mask.len()];
            let e = call!(
                s,
                AEGP_PrepTrackMatte(
                    mask.len() as _,
                    1,
                    deep.as_ptr().cast(),
                    flags as _,
                    to.as_mut_ptr().cast()
                )
            );
            a.note(
                S,
                &format!("AEGP_PrepTrackMatte deep {flags}"),
                e,
                format!("{to:?}"),
            );
        }
    }
}

unsafe fn sounds(a: &Ask) {
    const S: &str = "AEGP Sound Data Suite";
    // SAFETY: the host's suite and sounds; out values are locals.
    unsafe {
        let Some(s) = a.suite::<ae::AEGP_SoundDataSuite1>(ae::kAEGPSoundDataSuite, 1) else {
            return;
        };
        let encodings = [
            ae::AEGP_SoundEncoding_UNSIGNED_PCM as i64,
            ae::AEGP_SoundEncoding_SIGNED_PCM as i64,
            ae::AEGP_SoundEncoding_FLOAT as i64,
            9,
        ];
        for encoding in encodings {
            for (bytes, channels) in [(1, 1), (2, 2), (4, 2), (3, 2), (2, 0)] {
                let format = ae::AEGP_SoundDataFormat {
                    sample_rateF: 44100.0,
                    encoding: encoding as _,
                    bytes_per_sampleL: bytes,
                    num_channelsL: channels,
                };
                let about = format!("{encoding} {bytes} bytes {channels} channels");
                let mut sound = std::ptr::null_mut();
                let e = call!(s, AEGP_NewSoundData(&format, &mut sound));
                a.note(
                    S,
                    &format!("AEGP_NewSoundData {about}"),
                    e,
                    !sound.is_null(),
                );
                if e != 0 || sound.is_null() {
                    continue;
                }
                let mut said: ae::AEGP_SoundDataFormat = zeroed();
                let e = call!(s, AEGP_GetSoundDataFormat(sound, &mut said));
                a.note(
                    S,
                    &format!("AEGP_GetSoundDataFormat {about}"),
                    e,
                    format!(
                        "{} {} {} {}",
                        said.sample_rateF,
                        said.encoding,
                        said.bytes_per_sampleL,
                        said.num_channelsL
                    ),
                );
                let mut n = -7;
                let e = call!(s, AEGP_GetNumSamples(sound, &mut n));
                a.note(S, &format!("AEGP_GetNumSamples {about}"), e, n);
                let mut at = std::ptr::dangling_mut::<c_void>();
                let e = call!(s, AEGP_LockSoundDataSamples(sound, &mut at));
                a.note(
                    S,
                    &format!("AEGP_LockSoundDataSamples {about}"),
                    e,
                    !at.is_null(),
                );
                a.note(
                    S,
                    &format!("AEGP_UnlockSoundDataSamples {about}"),
                    call!(s, AEGP_UnlockSoundDataSamples(sound)),
                    "",
                );
                a.note(
                    S,
                    &format!("AEGP_DisposeSoundData {about}"),
                    call!(s, AEGP_DisposeSoundData(sound)),
                    "",
                );
            }
        }
    }
}
