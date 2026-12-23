//! FFmpeg 8.1, 64-bit ABI. Only fields accessed here are named. Offsets
//! are relative to the public C prefixes (see libav*/{avformat,avcodec,
//! codec_par,packet,frame,pixdesc,channel_layout}.h). The libraries allocate
//! every opaque object, so no trailing private storage is assumed.
use libloading::Library;
use std::{
    ffi::{c_char, c_int, c_void},
    path::Path,
    sync::OnceLock,
};
pub type Ptr = *mut c_void;
pub type Text = *const c_char;
pub const EOF: i32 = -541478725;
pub const NOPTS: i64 = i64::MIN;
pub const CUDA: i32 = 117;
pub const VIDEOTOOLBOX: i32 = 157;
pub const HWDEVICE_VIDEOTOOLBOX: i32 = 6;
pub const EAGAIN: i32 = if cfg!(target_vendor = "apple") {
    -35
} else {
    -11
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rational {
    pub num: i32,
    pub den: i32,
}
impl Rational {
    pub fn seconds(self) -> f64 {
        self.num as f64 / self.den as f64
    }
    pub fn valid(self) -> bool {
        self.num > 0 && self.den > 0
    }
}
#[repr(C)]
pub struct Interrupt {
    pub callback: unsafe extern "C" fn(Ptr) -> i32,
    pub opaque: Ptr,
}
#[repr(C)]
pub struct Format {
    _unused: [u8; 44],
    pub count: u32,
    pub streams: *mut *mut Stream,
    _unused2: [u8; 48],
    pub duration: i64,
    _unused3: [u8; 104],
    pub interrupt: Interrupt,
}
#[repr(C)]
pub struct Stream {
    _unused: [u8; 8],
    pub index: i32,
    _id: i32,
    pub params: *mut Params,
    _private: Ptr,
    pub time_base: Rational,
    pub start: i64,
    pub duration: i64,
    pub frames: i64,
    _unused2: [u8; 24],
    pub rate: Rational,
    _unused3: [u8; 108],
    pub guessed: Rational,
}
#[repr(C)]
pub struct ChannelLayout {
    pub order: i32,
    pub channels: i32,
    _data: u64,
    _private: Ptr,
}
#[repr(C)]
pub struct Params {
    pub kind: i32,
    pub id: i32,
    _unused: [u8; 36],
    pub format: i32,
    _unused2: [u8; 12],
    pub raw_bits: i32,
    _unused3: [u8; 8],
    pub width: i32,
    pub height: i32,
    pub aspect: Rational,
    _unused4: [u8; 12],
    pub range: i32,
    pub primaries: i32,
    pub transfer: i32,
    pub matrix: i32,
    _unused5: [u8; 12],
    pub layout: ChannelLayout,
    pub sample_rate: i32,
}
#[repr(C)]
pub struct Frame {
    pub data: [*mut u8; 8],
    pub stride: [i32; 8],
    pub extended: *mut *const u8,
    pub width: i32,
    pub height: i32,
    pub samples: i32,
    pub format: i32,
    _unused: [u8; 16],
    pub pts: i64,
    _unused2: [u8; 36],
    pub sample_rate: i32,
    _unused3: [u8; 120],
    pub timestamp: i64,
    _unused4: [u8; 16],
    pub hw_frames: *mut Buffer,
    _unused5: [u8; 48],
    pub layout: ChannelLayout,
}
#[repr(C)]
pub struct HardwareFrames {
    _reserved: [u8; 16],
    pub device: *const HardwareDevice,
    _reserved2: [u8; 32],
    pub initial_pool_size: i32,
    _hardware_format: i32,
    pub software_format: i32,
    pub width: i32,
    pub height: i32,
}
#[repr(C)]
pub struct HardwareDevice {
    _reserved: [u8; 16],
    pub cuda: *const CudaDevice,
}
#[repr(C)]
pub struct CudaDevice {
    pub context: Ptr,
    pub stream: Ptr,
}
#[repr(C)]
pub struct Buffer {
    _buffer: Ptr,
    pub data: *mut u8,
    pub size: usize,
}
#[repr(C)]
pub struct Packet {
    _buf: Ptr,
    pub pts: i64,
    _unused: [u8; 20],
    pub stream: i32,
    pub flags: i32,
    _unused2: [u8; 28],
    pub pos: i64,
}
#[repr(C)]
pub struct Codec {
    _unused: [u8; 48],
    pub opaque: Ptr,
    _reserved: [u8; 36],
    pub time_base: Rational,
    _unused2: [u8; 92],
    pub get_format: unsafe extern "C" fn(*mut Codec, *const i32) -> i32,
    _unused3: [u8; 360],
    pub device: Ptr,
    _unused4: [u8; 88],
    pub threads: i32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub index: i32,
    pub step: i32,
    pub offset: i32,
    pub shift: i32,
    pub bits: i32,
}
#[repr(C)]
pub struct Pixel {
    pub name: Text,
    pub count: u8,
    pub horizontal: u8,
    pub vertical: u8,
    _unused: [u8; 5],
    pub flags: u64,
    pub planes: [Plane; 4],
}

const _: () = {
    use std::mem::offset_of;
    assert!(offset_of!(Packet, pos) == 72);
    assert!(offset_of!(Format, interrupt) == 216);
    assert!(offset_of!(Stream, guessed) == 204);
    assert!(offset_of!(Params, layout) == 128);
    assert!(offset_of!(Frame, timestamp) == 304);
    assert!(offset_of!(Frame, hw_frames) == 328);
    assert!(offset_of!(HardwareFrames, software_format) == 64);
    assert!(offset_of!(Frame, layout) == 384);
    assert!(offset_of!(HardwareFrames, initial_pool_size) == 56);
    assert!(offset_of!(Codec, opaque) == 48);
    assert!(offset_of!(Codec, device) == 560);
    assert!(offset_of!(Codec, threads) == 656);
};

unsafe fn library(dir: &Path, name: &str, major: u32) -> Option<Library> {
    #[cfg(windows)]
    {
        use libloading::os::windows::Library as WinLibrary;
        // Resolve dependencies only next to the DLL and in System32.
        let path = dir.join("bin").join(format!("{name}-{major}.dll"));
        // SAFETY: the trusted component path is absolute and excludes ambient search directories.
        unsafe { WinLibrary::load_with_flags(path, 0x100 | 0x800) }
            .ok()
            .map(Into::into)
    }
    #[cfg(not(windows))]
    // SAFETY: the trusted component uses an absolute path and loader-relative install names.
    unsafe { Library::new(dir.join("lib").join(format!("lib{name}.{major}.dylib"))) }.ok()
}

macro_rules! api {
    ($($lib:ident: $name:literal, $major:literal, $version:ident {
        $($function:ident($($arg:ty),*) -> $ret:ty;)*
    })*) => {
        #[cfg_attr(not(windows), allow(dead_code))]
        pub struct Api {
            $($(pub $function: unsafe extern "C" fn($($arg),*) -> $ret,)*)*
            _libraries: Vec<Library>,
        }
        impl Api {
            fn load(dir: &Path) -> Option<Self> {
                if !dir.is_absolute() {
                    return None;
                }
                // SAFETY: only use the stable version query until every major
                // matches. Keep the libraries alive longer than their symbols.
                unsafe {
                    $(
                        let $lib = library(dir, $name, $major)?;
                        let version = $lib.get::<unsafe extern "C" fn()->u32>(
                            concat!(stringify!($version), "\0").as_bytes()
                        ).ok()?;
                        if version() >> 16 != $major {
                            return None;
                        }
                    )*
                    Some(Self {
                        $($($function: *$lib.get(concat!(stringify!($function), "\0").as_bytes()).ok()?,)*)*
                        _libraries: vec![$($lib),*],
                    })
                }
            }
        }
    };
}
api! {
    util: "avutil", 60, avutil_version {
        av_frame_get_plane_buffer(*const Frame, i32) -> *const Buffer;
        av_buffer_ref(*const Buffer) -> *mut Buffer;
        av_buffer_unref(*mut *mut Buffer) -> ();
        av_frame_alloc() -> *mut Frame;
        av_frame_free(*mut *mut Frame) -> ();

        av_pix_fmt_desc_get(i32) -> *const Pixel;
        av_dict_set(*mut Ptr, Text, Text, c_int) -> i32;
        av_dict_free(*mut Ptr) -> ();
        av_hwdevice_ctx_create(*mut Ptr, i32, Text, Ptr, i32) -> i32;
        av_hwframe_transfer_data(*mut Frame, *const Frame, i32) -> i32;
        av_strerror(i32, *mut c_char, usize) -> i32;
    }
    resample: "swresample", 6, swresample_version {
        swr_alloc_set_opts2(*mut Ptr, *const ChannelLayout, i32, i32, *const ChannelLayout, i32, i32, i32, Ptr) -> i32;
        swr_init(Ptr) -> i32;
        swr_convert(Ptr, *mut *mut u8, i32, *mut *const u8, i32) -> i32;
        swr_free(*mut Ptr) -> ();
    }
    codec: "avcodec", 62, avcodec_version {
        avcodec_get_hw_frames_parameters(*mut Codec, Ptr, i32, *mut *mut Buffer) -> i32;
        avcodec_get_name(i32) -> Text;
        avcodec_find_decoder(i32) -> Ptr;
        avcodec_find_decoder_by_name(Text) -> Ptr;
        avcodec_alloc_context3(Ptr) -> *mut Codec;
        avcodec_parameters_to_context(*mut Codec, *const Params) -> i32;
        avcodec_open2(*mut Codec, Ptr, *mut Ptr) -> i32;
        avcodec_free_context(*mut *mut Codec) -> ();
        avcodec_send_packet(*mut Codec, *const Packet) -> i32;
        avcodec_receive_frame(*mut Codec, *mut Frame) -> i32;
        avcodec_flush_buffers(*mut Codec) -> ();
        av_packet_alloc() -> *mut Packet;
        av_packet_unref(*mut Packet) -> ();
        av_packet_free(*mut *mut Packet) -> ();
    }
    format: "avformat", 62, avformat_version {
        avformat_alloc_context() -> *mut Format;
        avformat_open_input(*mut *mut Format, Text, Ptr, *mut Ptr) -> i32;
        avformat_find_stream_info(*mut Format, *mut Ptr) -> i32;
        av_find_best_stream(*mut Format, i32, i32, i32, Ptr, i32) -> i32;
        avformat_close_input(*mut *mut Format) -> ();
        av_read_frame(*mut Format, *mut Packet) -> i32;
        av_seek_frame(*mut Format, i32, i64, i32) -> i32;
    }
}

pub fn api() -> Option<&'static Api> {
    static INSTANCE: OnceLock<Api> = OnceLock::new();
    if let Some(api) = INSTANCE.get() {
        return Some(api);
    }
    let api = Api::load(&super::directory()?)?;
    Some(INSTANCE.get_or_init(|| api))
}
