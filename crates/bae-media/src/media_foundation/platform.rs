//! Optional Media Foundation entry points. Windows N can run the rest of BAE
//! without the Media Feature Pack, including before the first movie is opened.

use std::path::Path;

use windows::Win32::Foundation::{E_NOINTERFACE, HMODULE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_UNSUPPORTED,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
    DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter, IDXGIAdapter1, IDXGIAdapter3, IDXGIDevice,
    IDXGIFactory1,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::core::{GUID, HRESULT, HSTRING, Interface, Owned, PCWSTR, s, w};

use crate::{FrameRate, MediaError};

/// A Media Foundation failure writing `path`: [`MediaError::Write`] with
/// the Win32 file error when the system says why in file terms (a full disk,
/// no permission, the file in use, a path too long, a missing folder), so
/// callers explain it in their own words instead of Media Foundation's text
/// (#302); the framework's error otherwise.
pub(super) fn write_error(path: &std::path::Path, error: windows::core::Error) -> MediaError {
    use bae_platform::disk::{WriteProblem, win32_error};
    match win32_error(error.code().0).filter(|&code| WriteProblem::from_win32(code).is_some()) {
        Some(code) => MediaError::Write {
            path: path.to_owned(),
            source: std::io::Error::from_raw_os_error(code as i32),
        },
        None => error.into(),
    }
}

/// Whether `path` is on a drive (or relative): not on a share, by its own name.
fn is_plain(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    match path.components().next() {
        Some(Component::Prefix(prefix)) => matches!(prefix.kind(), Prefix::Disk(_)),
        _ => true,
    }
}

/// A Media Foundation failure opening `path`: what is wrong with the file, where
/// the system says that. (Not what it cannot decode: another decoder can't
/// read a file either that is not found.)
fn open_error(path: &Path, error: windows::core::Error) -> MediaError {
    use windows::Win32::Foundation::{
        ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, ERROR_OUTOFMEMORY,
    };
    let of_no_file = [
        ERROR_INVALID_PARAMETER,
        ERROR_NOT_SUPPORTED,
        ERROR_OUTOFMEMORY,
    ];
    match bae_platform::disk::win32_error(error.code().0) {
        Some(code) if !of_no_file.iter().any(|e| e.0 == code) => {
            MediaError::io(path, std::io::Error::from_raw_os_error(code as i32))
        }
        _ => error.into(),
    }
}

impl From<windows::core::Error> for MediaError {
    fn from(error: windows::core::Error) -> Self {
        Self::Platform {
            framework: "Media Foundation",
            message: error.to_string(),
        }
    }
}

type Out<T> = *mut Option<T>;
type Create<T> = unsafe extern "system" fn(Out<T>) -> HRESULT;
type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Shutdown = unsafe extern "system" fn() -> HRESULT;
type Attributes = unsafe extern "system" fn(Out<IMFAttributes>, u32) -> HRESULT;
type Manager = unsafe extern "system" fn(*mut u32, Out<IMFDXGIDeviceManager>) -> HRESULT;
type Buffer = unsafe extern "system" fn(u32, Out<IMFMediaBuffer>) -> HRESULT;
type Enumerate = unsafe extern "system" fn(
    GUID,
    MFT_ENUM_FLAG,
    *const MFT_REGISTER_TYPE_INFO,
    *const MFT_REGISTER_TYPE_INFO,
    *mut Out<IMFActivate>,
    *mut u32,
) -> HRESULT;

type CreateFile = unsafe extern "system" fn(
    MF_FILE_ACCESSMODE,
    MF_FILE_OPENMODE,
    MF_FILE_FLAGS,
    PCWSTR,
    *mut Option<IMFByteStream>,
) -> HRESULT;

/// The MF reference must outlive the reader/writer and all of its samples.
pub(super) struct Platform {
    factory: IMFReadWriteClassFactory,
    _dll: Owned<HMODULE>,
    _mta: Owned<CO_MTA_USAGE_COOKIE>,
    shutdown: Shutdown,
    attributes: Attributes,
    media_type: Create<IMFMediaType>,
    manager: Manager,
    pub sample: Create<IMFSample>,
    pub buffer: Buffer,
    pub enumerate: Enumerate,
    file: CreateFile,
}

impl Platform {
    pub fn new() -> Result<Self, MediaError> {
        // SAFETY: load from System32. The signatures match mfapi.h; every
        // interface out parameter is a pointer to a nullable COM reference.
        unsafe {
            let dll = Owned::new(
                LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(
                    |e| {
                        MediaError::Unsupported(format!(
                            "Windows Media Feature Pack (mfplat.dll): {e}"
                        ))
                    },
                )?,
            );
            macro_rules! entry {
                ($name:literal, $ty:ty) => {{
                    let address = GetProcAddress(*dll, s!($name))
                        .ok_or_else(windows::core::Error::from_thread)?;
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(address)
                }};
            }
            let startup = entry!("MFStartup", Startup);
            let shutdown = entry!("MFShutdown", Shutdown);
            let attributes = entry!("MFCreateAttributes", Attributes);
            let media_type = entry!("MFCreateMediaType", Create<IMFMediaType>);
            let manager = entry!("MFCreateDXGIDeviceManager", Manager);
            let sample = entry!("MFCreateSample", Create<IMFSample>);
            let buffer = entry!("MFCreateMemoryBuffer", Buffer);
            let enumerate = entry!("MFTEnumEx", Enumerate);
            let file = entry!("MFCreateFile", CreateFile);
            let mta = Owned::new(CoIncrementMTAUsage()?);
            let factory =
                CoCreateInstance(&CLSID_MFReadWriteClassFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| {
                        MediaError::Unsupported(format!(
                            "Windows Media Foundation Read/Write component: {e}"
                        ))
                    })?;
            startup(MF_VERSION, MFSTARTUP_FULL).ok()?;
            Ok(Self {
                factory,
                _dll: dll,
                _mta: mta,
                shutdown,
                attributes,
                media_type,
                manager,
                sample,
                buffer,
                enumerate,
                file,
            })
        }
    }

    pub fn attributes(&self) -> windows::core::Result<IMFAttributes> {
        let mut attrs = None;
        // SAFETY: valid COM out parameter.
        unsafe { (self.attributes)(&mut attrs, 4).ok()? };
        Ok(attrs.unwrap())
    }

    pub fn video_type(&self, subtype: &GUID) -> windows::core::Result<IMFMediaType> {
        self.stream_type(&MFMediaType_Video, subtype)
    }

    pub fn stream_type(&self, major: &GUID, subtype: &GUID) -> windows::core::Result<IMFMediaType> {
        // SAFETY: valid out parameter and MF attribute keys.
        unsafe {
            let mut ty = None;
            (self.media_type)(&mut ty).ok()?;
            let ty = ty.unwrap();
            ty.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
            ty.SetGUID(&MF_MT_SUBTYPE, subtype)?;
            Ok(ty)
        }
    }

    /// A copy of `ty` with all of its attributes.
    pub fn copy_type(&self, ty: &IMFMediaType) -> windows::core::Result<IMFMediaType> {
        // SAFETY: valid out parameter; both media types are live.
        unsafe {
            let mut copy = None;
            (self.media_type)(&mut copy).ok()?;
            let copy = copy.unwrap();
            ty.CopyAllItems(&copy)?;
            Ok(copy)
        }
    }

    pub fn device_manager(
        &self,
        device: &ID3D11Device,
    ) -> windows::core::Result<IMFDXGIDeviceManager> {
        // SAFETY: hardware device on the default adapter, retained by the DXGI manager.
        unsafe {
            let mut token = 0;
            let mut manager = None;
            (self.manager)(&mut token, &mut manager).ok()?;
            let manager = manager.unwrap();
            manager.ResetDevice(device, token)?;
            Ok(manager)
        }
    }

    /// The registered decoders for `subtype`, best first (the order the
    /// Source Reader tries them in).
    fn decoder_activates(
        &self,
        subtype: GUID,
        hardware: bool,
    ) -> windows::core::Result<Vec<IMFActivate>> {
        let input = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: subtype,
        };
        let mut flags =
            MFT_ENUM_FLAG_SORTANDFILTER | MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT;
        if hardware {
            flags |= MFT_ENUM_FLAG_HARDWARE;
        }
        let mut list = std::ptr::null_mut();
        let mut count = 0;
        // SAFETY: MFTEnumEx gives us an array of owned activation objects;
        // they are moved out and the array is freed.
        unsafe {
            (self.enumerate)(
                MFT_CATEGORY_VIDEO_DECODER,
                flags,
                &input,
                std::ptr::null(),
                &mut list,
                &mut count,
            )
            .ok()?;
            if list.is_null() {
                return Ok(Vec::new());
            }
            let items = std::slice::from_raw_parts_mut(list, count as usize);
            let activates = items.iter_mut().filter_map(Option::take).collect();
            CoTaskMemFree(Some(list.cast()));
            Ok(activates)
        }
    }

    pub fn warm_decoder(&self, subtype: GUID, hardware: bool) -> windows::core::Result<()> {
        // SAFETY: the preferred available decoder is activated on the warm-up
        // MTA thread and shut down again.
        unsafe {
            if let Some(decoder) = self.decoder_activates(subtype, hardware)?.first() {
                let transform: IMFTransform = decoder.ActivateObject()?;
                let _ = transform.GetInputAvailableType(0, 0);
                decoder.ShutdownObject()?;
            }
        }
        Ok(())
    }

    /// Friendly name and class of each decoder registered for `subtype`,
    /// best first. Enumerated once per codec (every new decoder reports its
    /// setup on its first frame, during playback).
    pub fn decoder_names(&self, subtype: GUID, hardware: bool) -> Vec<(String, Option<GUID>)> {
        type Names = Vec<((u128, bool), Vec<(String, Option<GUID>)>)>;
        static NAMES: std::sync::Mutex<Names> = std::sync::Mutex::new(Vec::new());
        let key = (subtype.to_u128(), hardware);
        let mut names = NAMES.lock().unwrap();
        if let Some((_, found)) = names.iter().find(|(k, _)| *k == key) {
            return found.clone();
        }
        let activates = self
            .decoder_activates(subtype, hardware)
            .unwrap_or_default();
        let found: Vec<_> = activates
            .iter()
            .map(|activate| {
                // SAFETY: attribute reads on live activation objects.
                unsafe {
                    let name = super::string(activate, &MFT_FRIENDLY_NAME_Attribute)
                        .unwrap_or_else(|| "unnamed decoder".into());
                    (name, activate.GetGUID(&MFT_TRANSFORM_CLSID_Attribute).ok())
                }
            })
            .collect();
        names.push((key, found.clone()));
        found
    }

    /// A Source Reader of the movie at `path`.
    pub fn open_reader(
        &self,
        path: &Path,
        attrs: &IMFAttributes,
    ) -> Result<IMFSourceReader, MediaError> {
        let reader = match is_plain(path) {
            true => self.open_url(&CLSID_MFSourceReader, path, attrs),
            // Media Foundation takes the path for a URL, and finds nothing at
            // a share's path (`\\server\share\a.mp4`) or a long one (`\\?\C:\a.mp4`).
            false => self.stream(path).and_then(|file| {
                // SAFETY: the process holds an MTA reference and the factory
                // returns the interface asked for by IID.
                unsafe {
                    (self.factory).CreateInstanceFromObject(&CLSID_MFSourceReader, &file, attrs)
                }
            }),
        };
        reader.map_err(|error| open_error(path, error))
    }

    /// The file at `path`, opened like any other file.
    fn stream(&self, path: &Path) -> windows::core::Result<IMFByteStream> {
        let mut stream = None;
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: a null-terminated path and a valid out parameter.
        unsafe {
            (self.file)(
                MF_ACCESSMODE_READ,
                MF_OPENMODE_FAIL_IF_NOT_EXIST,
                MF_FILEFLAGS_NONE,
                PCWSTR(path.as_ptr()),
                &mut stream,
            )
            .ok()?;
        }
        Ok(stream.unwrap())
    }

    pub fn open_url<T: Interface>(
        &self,
        class: &GUID,
        path: &Path,
        attrs: &IMFAttributes,
    ) -> windows::core::Result<T> {
        // SAFETY: the process holds an MTA reference and the factory returns T by IID.
        unsafe {
            self.factory
                .CreateInstanceFromURL(class, &HSTRING::from(path.as_os_str()), attrs)
        }
    }
}

/// PCI vendor and device id of the GPU wgpu renders on (`None` until known).
static ADAPTER: std::sync::Mutex<Option<(u32, u32)>> = std::sync::Mutex::new(None);

/// Decode on the GPU with these PCI ids (wgpu's adapter), so frames are
/// decoded where they are drawn, not on whichever GPU Windows lists first
/// (an integrated one without 10-bit HEVC, say). Readers opened later use it.
pub(crate) fn use_adapter(vendor: u32, device: u32) {
    *ADAPTER.lock().unwrap() = Some((vendor, device));
}

/// The hardware DXGI adapter with these PCI ids.
fn find_adapter(vendor: u32, device: u32) -> Option<IDXGIAdapter> {
    // SAFETY: plain DXGI enumeration; adapters are reference counted.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .find(|adapter: &IDXGIAdapter1| {
                adapter.GetDesc1().is_ok_and(|desc| {
                    desc.VendorId == vendor
                        && desc.DeviceId == device
                        && desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0
                })
            })
            .and_then(|adapter| adapter.cast().ok())
    }
}

type CachedDevice = Option<(ID3D11Device, Option<(u32, u32)>)>;
/// The decoders' D3D11 device and the PCI ids it was made for.
static DEVICE: std::sync::Mutex<CachedDevice> = std::sync::Mutex::new(None);

/// This process's use of the rendering GPU's own memory and the budget
/// Windows gives it (DXGI; covers wgpu's D3D12 and the decoders' D3D11
/// allocations). `None` before the GPU is known.
pub(crate) fn video_memory() -> Option<crate::GpuMemory> {
    let adapter = rendering_adapter()?;
    // SAFETY: plain DXGI queries on live, reference-counted objects.
    unsafe {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        adapter
            .cast::<IDXGIAdapter3>()
            .ok()?
            .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
            .ok()?;
        let total = adapter
            .GetDesc()
            .map_or(info.Budget, |desc| desc.DedicatedVideoMemory as u64);
        (info.Budget > 0).then_some(crate::GpuMemory {
            beside: None,
            used: info.CurrentUsage,
            budget: info.Budget,
            total: total.max(info.Budget),
        })
    }
}

fn rendering_adapter() -> Option<IDXGIAdapter> {
    let device = DEVICE
        .lock()
        .unwrap()
        .as_ref()
        .map(|(device, _)| device.clone());
    // SAFETY: plain DXGI queries on live, reference-counted objects.
    unsafe {
        match device {
            Some(device) => device.cast::<IDXGIDevice>().ok()?.GetAdapter().ok(),
            None => {
                let (vendor, device) = (*ADAPTER.lock().unwrap())?;
                find_adapter(vendor, device)
            }
        }
    }
}

/// The rendering GPU's own memory: how much it is, what all programs together leave of
/// it, and what of this process's Windows has moved out of it, into the computer's
/// memory, though BAE asked for it there. (DXGI's use counts what a process asked for,
/// wherever it is; the counters count what is where.) `None`: a GPU without memory of its
/// own. Takes some milliseconds.
pub(crate) fn on_the_card() -> Option<crate::memory::OnTheCard> {
    let adapter = rendering_adapter()?;
    // SAFETY: plain DXGI queries on live, reference-counted objects.
    let (total, asked_for_there) = unsafe {
        let adapter3 = adapter.cast::<IDXGIAdapter3>().ok()?;
        let mut own = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let mut system = own;
        adapter3
            .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut own)
            .ok()?;
        adapter3
            .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut system)
            .ok()?;
        let total = adapter.GetDesc().ok()?.DedicatedVideoMemory as u64;
        // Part of the computer's memory set aside: most of what it uses is elsewhere.
        if total < own.Budget {
            return None;
        }
        (total, system.CurrentUsage)
    };
    let free = free_on_the_card()?;
    // (Only looked up when the card is filling up: it goes through all processes.)
    let away = (free < total / 3)
        .then(|| bae_platform::process::graphics_memory(std::process::id()))
        .flatten()
        .map_or(0, |[_, shared]| shared.saturating_sub(asked_for_there));
    Some(crate::memory::OnTheCard { total, free, away })
}

/// What all programs together leave of the rendering GPU's own memory. Takes some
/// milliseconds.
pub(crate) fn free_on_the_card() -> Option<u64> {
    // SAFETY: a plain DXGI query on a live, reference-counted object.
    let desc = unsafe { rendering_adapter()?.GetDesc().ok()? };
    let luid = (desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart);
    let used = bae_platform::memory::graphics_memory_used_on(luid)?;
    (desc.DedicatedVideoMemory as u64).checked_sub(used)
}

/// The memory of its own of the graphics card that has most of it.
pub(crate) fn largest_card() -> Option<u64> {
    // SAFETY: plain DXGI queries on live, reference-counted objects.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .filter_map(|adapter| adapter.GetDesc1().ok())
            .map(|desc| desc.DedicatedVideoMemory as u64)
            .max()
            .filter(|bytes| *bytes > 0)
    }
}

/// A reader can use the system decoder when the machine has no D3D11 video device.
pub(super) fn decoder_device(hardware: bool) -> windows::core::Result<Option<ID3D11Device>> {
    if !hardware {
        return Ok(None);
    }
    let device = match video_device() {
        Ok(device) => device,
        Err(error) if error.code() == DXGI_ERROR_UNSUPPORTED => return Ok(None),
        Err(error) => return Err(error),
    };
    let video = match device.cast::<ID3D11VideoDevice>() {
        Ok(video) => video,
        Err(error) if error.code() == E_NOINTERFACE => return Ok(None),
        Err(error) => return Err(error),
    };
    // SAFETY: the device owns this interface throughout the profile query.
    Ok((unsafe { video.GetVideoDecoderProfileCount() } > 0).then_some(device))
}

pub(super) fn video_device() -> windows::core::Result<ID3D11Device> {
    let wanted = *ADAPTER.lock().unwrap();
    let mut cached = DEVICE.lock().unwrap();
    if let Some((device, made_for)) = cached.as_ref() {
        // SAFETY: GetDeviceRemovedReason only queries the current device.
        let removed = unsafe { device.GetDeviceRemovedReason() };
        if removed.is_ok() && *made_for == wanted {
            return Ok(device.clone());
        }
    }
    let adapter = wanted.and_then(|(vendor, device)| find_adapter(vendor, device));
    if adapter.is_none() && wanted.is_some() {
        tracing::warn!(
            ?wanted,
            "rendering GPU not found for decoding; using the default adapter"
        );
    }
    // SAFETY: create on the rendering GPU (else the default hardware adapter)
    // and protect its immediate context before passing it to Media
    // Foundation's worker threads.
    unsafe {
        let mut device = None;
        D3D11CreateDevice(
            adapter.as_ref(),
            if adapter.is_some() {
                D3D_DRIVER_TYPE_UNKNOWN
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            },
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
        let device = device.unwrap();
        let _ = device
            .cast::<ID3D11Multithread>()?
            .SetMultithreadProtected(true);
        *cached = Some((device.clone(), wanted));
        Ok(device)
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        // SAFETY: balances this instance's successful startup before unloading the DLL.
        unsafe {
            let _ = (self.shutdown)();
        }
    }
}

pub(super) fn timestamp(index: i64, rate: FrameRate) -> i64 {
    (i128::from(index) * 10_000_000 * i128::from(rate.den) / i128::from(rate.num)) as i64
}

pub(super) fn frame_index(time: i64, rate: FrameRate) -> i64 {
    let scale = 10_000_000 * i128::from(rate.den);
    ((i128::from(time) * i128::from(rate.num) + scale / 2).div_euclid(scale)) as i64
}
