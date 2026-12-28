//! Whether the display a window is on is in HDR and how bright white is on it, as Windows says.
//! The user changes both while programs run, and no window is told.
//!
//! It is asked for on a thread of its own: the system takes its time while displays come and go.
//! Only displays in use are asked about, through the driver that shows them. No list of the
//! graphics cards is made for it, so one that sleeps (a laptop's second) stays asleep.

#[cfg(windows)]
pub(crate) use windows_says::Watched;

/// What a display is like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Display {
    pub hdr: bool,
    /// How bright the white of all windows is in HDR, where that is said.
    pub white_nits: Option<f32>,
}

/// What is known of a display from answers that may be wrong for a while: when it wakes, its
/// driver starts again or somebody comes to the desktop from afar, there is none or another
/// one. What a window is drawn in changes with it, which is seen where it is for nothing.
#[derive(Debug, Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Known {
    display: Option<Display>,
    /// Whether it is in HDR, said once and not believed yet.
    maybe: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Heard {
    Nothing,
    /// Something new, if the next answer is the same.
    AskAgain,
    Changed,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Known {
    fn hear(&mut self, said: Option<Display>) -> Heard {
        let before = std::mem::take(&mut self.maybe);
        let Some(said) = said else {
            return Heard::Nothing;
        };
        match &mut self.display {
            Some(known) if known.hdr == said.hdr => {
                let white = said.white_nits.filter(|_| said.hdr);
                if white.is_none() || white == known.white_nits {
                    return Heard::Nothing;
                }
                known.white_nits = white;
                Heard::Changed
            }
            _ if before == Some(said.hdr) => {
                self.display = Some(said);
                Heard::Changed
            }
            _ => {
                self.maybe = Some(said.hdr);
                Heard::AskAgain
            }
        }
    }
}

#[cfg(windows)]
mod windows_says {
    use std::mem::size_of;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, LazyLock, Mutex, Weak, mpsc};
    use std::time::{Duration, Instant};

    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_PATH_TARGET_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
        QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFOEXW, MonitorFromWindow,
    };

    use super::{Display, Heard, Known};

    /// How long after the first the second answer is asked for that makes it sure.
    const SURE: Duration = Duration::from_millis(500);

    /// The display one window is on.
    pub(crate) struct Watched {
        window: isize,
        state: Arc<State>,
    }

    #[derive(Default)]
    struct State {
        known: Mutex<Known>,
        /// What changed and nobody has taken yet.
        news: Mutex<Option<Display>>,
        /// It is being asked about.
        asked: AtomicBool,
    }

    type Request = (isize, Weak<State>);

    impl Watched {
        /// Of the window `window` (its `HWND`). Asks at once: its first frame is drawn for it.
        pub fn new(window: isize) -> Self {
            let state = State::default();
            state.known.lock().unwrap().display = ask(window);
            Self {
                window,
                state: Arc::new(state),
            }
        }

        pub fn known(&self) -> Option<Display> {
            self.state.known.lock().unwrap().display
        }

        /// Has it looked at. The app is woken where something changed ([`Self::news`]).
        pub fn look(&self) {
            static ASK: LazyLock<Option<mpsc::Sender<Request>>> = LazyLock::new(|| {
                let (ask, asked) = mpsc::channel();
                let thread = std::thread::Builder::new().name("bae-display".into());
                thread.spawn(move || answer(&asked)).ok().map(|_| ask)
            });
            if !self.state.asked.swap(true, Ordering::AcqRel)
                && let Some(ask) = &*ASK
            {
                let _ = ask.send((self.window, Arc::downgrade(&self.state)));
            }
        }

        pub fn news(&self) -> Option<Display> {
            self.state.news.lock().unwrap().take()
        }
    }

    fn answer(asked: &mpsc::Receiver<Request>) {
        crate::warm_up::lower_priority();
        for (window, state) in asked {
            // (Until its window is closed.)
            while let Some(state) = state.upgrade() {
                let began = Instant::now();
                let said = ask(window);
                tracing::trace!("{said:?} is said of a display after {:?}", began.elapsed());
                let mut known = state.known.lock().unwrap();
                let heard = known.hear(said);
                if heard == Heard::Changed {
                    *state.news.lock().unwrap() = known.display;
                }
                drop(known);
                if heard != Heard::AskAgain {
                    state.asked.store(false, Ordering::Release);
                    if heard == Heard::Changed {
                        crate::warm_up::request_redraw();
                    }
                    break;
                }
                drop(state);
                std::thread::sleep(SURE);
            }
        }
    }

    /// `None`: the system does not say it now, which is not that it is not in HDR.
    fn ask(window: isize) -> Option<Display> {
        #[cfg(debug_assertions)]
        if let Some(pretended) = pretended() {
            return pretended;
        }
        // The window's display by its name (`\\.\DISPLAY1`).
        // SAFETY: any window handle may be asked about, one that is closed has no display.
        let monitor = unsafe { MonitorFromWindow(HWND(window as *mut _), MONITOR_DEFAULTTONULL) };
        if monitor.is_invalid() {
            return None;
        }
        let mut about = MONITORINFOEXW::default();
        about.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `about` is as large as its `cbSize` says, and begins with a `MONITORINFO`.
        if !unsafe { GetMonitorInfoW(monitor, (&raw mut about).cast()) }.as_bool() {
            return None;
        }
        // The one of the displays in use that has it.
        let (mut paths, mut modes) = (0, 0);
        // SAFETY: both are numbers of ours that are written.
        let sizes =
            unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) };
        if sizes != ERROR_SUCCESS {
            return None;
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        // SAFETY: the lists are as long as the numbers say.
        let found = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut paths,
                path.as_mut_ptr(),
                &mut modes,
                mode.as_mut_ptr(),
                None,
            )
        };
        if found != ERROR_SUCCESS {
            return None;
        }
        path.truncate(paths as usize);
        let target = path.iter().find(|path| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            fill(&mut source).is_some() && source.viewGdiDeviceName == about.szDevice
        })?;
        let hdr = in_hdr(&target.targetInfo)?;
        let white_nits = hdr.then(|| white_of(&target.targetInfo)).flatten();
        Some(Display { hdr, white_nits })
    }

    /// What `DisplayConfigGetDeviceInfo` fills: begins with the header, which says what for.
    trait About {}
    impl About for DISPLAYCONFIG_SOURCE_DEVICE_NAME {}
    impl About for DISPLAYCONFIG_SDR_WHITE_LEVEL {}
    impl About for DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {}
    impl About for ColorInfo {}

    fn fill<T: About>(about: &mut T) -> Option<()> {
        let header = std::ptr::from_mut(about).cast::<DISPLAYCONFIG_DEVICE_INFO_HEADER>();
        // SAFETY: every `About` begins with a header and is as large as that is told here.
        let done = unsafe {
            (*header).size = size_of::<T>() as u32;
            DisplayConfigGetDeviceInfo(header)
        };
        (done == ERROR_SUCCESS.0 as i32).then_some(())
    }

    /// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2` (Windows 11 24H2).
    #[repr(C)]
    #[derive(Default)]
    struct ColorInfo {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        value: u32,
        encoding: i32,
        bits: u32,
        /// 0: neither, 1: many colours, 2: HDR.
        mode: i32,
    }
    const GET_COLOR_INFO: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);

    fn in_hdr(target: &DISPLAYCONFIG_PATH_TARGET_INFO) -> Option<bool> {
        let mut now = ColorInfo::default();
        now.header.r#type = GET_COLOR_INFO;
        now.header.adapterId = target.adapterId;
        now.header.id = target.id;
        if fill(&mut now).is_some() {
            return Some(now.mode == 2);
        }
        let mut before = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
        before.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
        before.header.adapterId = target.adapterId;
        before.header.id = target.id;
        fill(&mut before)?;
        // SAFETY: both of the union are the same number.
        let value = unsafe { before.Anonymous.value };
        // Advanced colour is on, and not only so that an ordinary display has more colours.
        let (enabled, more_colours) = (value & 2 != 0, value & 4 != 0);
        Some(enabled && !more_colours)
    }

    fn white_of(target: &DISPLAYCONFIG_PATH_TARGET_INFO) -> Option<f32> {
        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
        white.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL;
        white.header.adapterId = target.adapterId;
        white.header.id = target.id;
        fill(&mut white)?;
        // (In thousandths of 80 nits.)
        (white.SDRWhiteLevel > 0).then(|| white.SDRWhiteLevel as f32 * 80.0 / 1000.0)
    }

    /// Debug builds: the file `BAE_PRETEND_DISPLAY` speaks for the display: "hdr 240" for one
    /// in HDR whose windows' white has 240 nits, "sdr" for one that is not, anything else for
    /// one nothing is known of. A test switches HDR on and off with it where no display has any
    /// (`tools/windows/switch_hdr.py`).
    #[cfg(debug_assertions)]
    fn pretended() -> Option<Option<Display>> {
        let said = std::fs::read_to_string(std::env::var_os("BAE_PRETEND_DISPLAY")?);
        let said = said.unwrap_or_default();
        let said = said.trim();
        let nits = said.strip_prefix("hdr ").and_then(|n| n.parse().ok());
        Some((said == "sdr" || nits.is_some()).then_some(Display {
            hdr: nits.is_some(),
            white_nits: nits,
        }))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// How long the system takes for an answer; that there is one is not sure (a computer
        /// without a display).
        #[test]
        fn a_display_is_asked_about() {
            use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
            // SAFETY: there always is one.
            let window = unsafe { GetDesktopWindow() }.0 as isize;
            let mut took = Vec::new();
            for _ in 0..50 {
                let began = Instant::now();
                let said = ask(window);
                took.push(began.elapsed());
                assert!(said.is_none_or(|said| said.white_nits.is_none_or(|nits| nits > 0.0)));
            }
            took.sort();
            println!("{:?}: {:?}, at most {:?}", ask(window), took[25], took[49]);
            let watched = Watched::new(window);
            let began = Instant::now();
            watched.look();
            println!("asking for it takes the window {:?}", began.elapsed());
            while watched.state.asked.load(Ordering::Acquire) {
                assert!(began.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(watched.news(), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SDR: Option<Display> = Some(Display {
        hdr: false,
        white_nits: None,
    });
    const fn hdr(nits: f32) -> Option<Display> {
        Some(Display {
            hdr: true,
            white_nits: Some(nits),
        })
    }

    /// No answer changes nothing, nor does another one that is not there the next time: a
    /// display that wakes, a driver that starts again. Said twice it is so.
    #[test]
    fn a_display_is_what_is_said_of_it_twice() {
        use Heard::{AskAgain, Changed, Nothing};
        for (first, other) in [(hdr(240.0), SDR), (SDR, hdr(240.0))] {
            let mut known = Known {
                display: first,
                maybe: None,
            };
            for said in [None, first, None, None] {
                assert_eq!(known.hear(said), Nothing);
            }
            assert_eq!(known.hear(other), AskAgain);
            assert_eq!(known.hear(first), Nothing);
            assert_eq!(known.hear(other), AskAgain);
            assert_eq!(known.hear(None), Nothing);
            assert_eq!(known.hear(other), AskAgain);
            assert_eq!(known.display, first);
            assert_eq!(known.hear(other), Changed);
            assert_eq!(known.display, other);
        }
    }

    /// The slider for the white of windows is followed as it is moved.
    #[test]
    fn white_is_followed_at_once() {
        let mut known = Known {
            display: hdr(200.0),
            maybe: None,
        };
        assert_eq!(known.hear(hdr(240.0)), Heard::Changed);
        assert_eq!(known.hear(hdr(240.0)), Heard::Nothing);
        let unsaid = Some(Display {
            hdr: true,
            white_nits: None,
        });
        assert_eq!(known.hear(unsaid), Heard::Nothing);
        assert_eq!(known.display, hdr(240.0));
    }

    /// Nothing was said when the window opened.
    #[test]
    fn an_unknown_display_becomes_known() {
        let mut known = Known::default();
        assert_eq!(known.hear(None), Heard::Nothing);
        assert_eq!(known.hear(SDR), Heard::AskAgain);
        assert_eq!(known.hear(SDR), Heard::Changed);
        assert_eq!(known.display, SDR);
    }
}
