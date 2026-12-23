//! The GPU plug-ins render on through AE's PF GPU Device Suite: a device of
//! the runner's own on the platform's framework (Metal on macOS, CUDA on
//! Windows), with frames uploaded from and read back to the frame memory.
//! Only when `BAE_AEX_GPU=1` (until it is measured faster than the CPU).

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use after_effects_sys as ae;

use crate::trace::trace;

pub(crate) use bae_aex_host::gpu_enabled as enabled;

/// The runner's GPU device, opened on first use; `None` without one (the
/// reason is logged once).
pub(crate) fn device() -> Option<&'static Device> {
    static DEVICE: OnceLock<Option<Device>> = OnceLock::new();
    DEVICE
        .get_or_init(|| match Device::open() {
            Ok(d) => Some(d),
            Err(e) => {
                eprintln!("bae-aex-runner: no GPU for plug-ins: {e}");
                None
            }
        })
        .as_ref()
}

/// `framework`'s name, for logs.
pub(crate) fn framework_name(framework: ae::PF_GPU_Framework) -> &'static str {
    match framework as i64 {
        f if f == ae::PF_GPU_Framework_METAL as i64 => "Metal",
        f if f == ae::PF_GPU_Framework_CUDA as i64 => "CUDA",
        f if f == ae::PF_GPU_Framework_DIRECTX as i64 => "DirectX",
        f if f == ae::PF_GPU_Framework_OPENCL as i64 => "OpenCL",
        _ => "none",
    }
}

/// A GPU device and its framework's handles.
pub(crate) struct Device {
    backend: Backend,
    /// Host (pinned) blocks handed out: address and length.
    host: Mutex<Vec<(usize, usize)>>,
}

enum Backend {
    #[cfg(target_os = "macos")]
    Metal(metal::Metal),
    #[cfg(windows)]
    Cuda(cuda::Cuda),
}

impl Device {
    fn open() -> Result<Device, String> {
        #[cfg(target_os = "macos")]
        let backend = Backend::Metal(metal::Metal::open()?);
        #[cfg(windows)]
        let backend = Backend::Cuda(cuda::Cuda::open()?);
        #[cfg(not(any(target_os = "macos", windows)))]
        return Err("no GPU framework on this platform".into());
        #[cfg(any(target_os = "macos", windows))]
        Ok(Device {
            backend,
            host: Mutex::new(Vec::new()),
        })
    }

    /// The framework, as AE names it.
    pub(crate) fn framework(&self) -> ae::PF_GPU_Framework {
        match self.backend {
            #[cfg(target_os = "macos")]
            Backend::Metal(_) => ae::PF_GPU_Framework_METAL as _,
            #[cfg(windows)]
            Backend::Cuda(_) => ae::PF_GPU_Framework_CUDA as _,
        }
    }

    /// What GetDeviceInfo says.
    fn info(&self) -> ae::PF_GPUDeviceInfo {
        // SAFETY: all-zero is a valid PF_GPUDeviceInfo.
        let mut info: ae::PF_GPUDeviceInfo = unsafe { std::mem::zeroed() };
        info.device_framework = self.framework();
        info.compatibleB = 1;
        match &self.backend {
            #[cfg(target_os = "macos")]
            Backend::Metal(m) => {
                info.devicePV = m.device_ptr();
                info.command_queuePV = m.queue_ptr();
            }
            #[cfg(windows)]
            Backend::Cuda(c) => {
                info.devicePV = c.device as usize as *mut c_void;
                info.contextPV = c.context;
                info.command_queuePV = c.stream;
            }
        }
        info
    }

    /// Device memory of `bytes`, as the framework's handle (an MTLBuffer, a
    /// CUDA device pointer).
    pub(crate) fn alloc(&self, bytes: usize) -> Result<*mut c_void, String> {
        match &self.backend {
            #[cfg(target_os = "macos")]
            Backend::Metal(m) => m.alloc(bytes),
            #[cfg(windows)]
            Backend::Cuda(c) => c.alloc(bytes),
        }
    }

    pub(crate) fn free(&self, memory: *mut c_void) {
        match &self.backend {
            #[cfg(target_os = "macos")]
            Backend::Metal(m) => m.free(memory),
            #[cfg(windows)]
            Backend::Cuda(c) => c.free(memory),
        }
    }

    /// Copies `bytes` into device memory `memory`.
    pub(crate) fn write(&self, memory: *mut c_void, bytes: &[u8]) -> Result<(), String> {
        match &self.backend {
            #[cfg(target_os = "macos")]
            Backend::Metal(m) => m.write(memory, bytes),
            #[cfg(windows)]
            Backend::Cuda(c) => c.write(memory, bytes),
        }
    }

    /// Copies device memory `memory` into `bytes`, after the work queued
    /// before.
    pub(crate) fn read(&self, memory: *mut c_void, bytes: &mut [u8]) -> Result<(), String> {
        match &self.backend {
            #[cfg(target_os = "macos")]
            Backend::Metal(m) => m.read(memory, bytes),
            #[cfg(windows)]
            Backend::Cuda(c) => c.read(memory, bytes),
        }
    }

    /// Host memory for transfers.
    fn alloc_host(&self, bytes: usize) -> *mut c_void {
        let block = vec![0u8; bytes.max(1)].into_boxed_slice();
        let len = block.len();
        let p = Box::into_raw(block).cast::<u8>();
        self.host
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((p as usize, len));
        p.cast()
    }

    fn free_host(&self, memory: *mut c_void) -> bool {
        let mut host = self.host.lock().unwrap_or_else(|e| e.into_inner());
        let Some(i) = host.iter().position(|(p, _)| *p == memory as usize) else {
            return false;
        };
        let (p, len) = host.swap_remove(i);
        // SAFETY: a block `alloc_host` made, freed once.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(p as *mut u8, len)) });
        true
    }
}

/// Bytes per pixel of a GPU world (PF_PixelFormat_GPU_BGRA128).
pub(crate) const GPU_PIXEL_BYTES: usize = 16;

/// A GPU world of `width × height` (BGRA float) on `device`, its pixels
/// cleared when `clear`.
pub(crate) fn new_world(
    device: &Device,
    width: i32,
    height: i32,
    clear: bool,
) -> Result<ae::PF_EffectWorld, String> {
    let rowbytes = width.max(0) as usize * GPU_PIXEL_BYTES;
    let memory = device.alloc(rowbytes * height.max(0) as usize)?;
    if clear {
        device.write(memory, &vec![0; rowbytes * height.max(0) as usize])?;
    }
    // SAFETY: all-zero is a valid PF_EffectWorld.
    let mut w: ae::PF_EffectWorld = unsafe { std::mem::zeroed() };
    w.width = width;
    w.height = height;
    w.rowbytes = rowbytes as _;
    w.data = memory.cast();
    w.reserved_long1 = ae::PF_PixelFormat_GPU_BGRA128 as _;
    Ok(w)
}

/// Whether `world` is a GPU world.
pub(crate) fn is_gpu(world: &ae::PF_EffectWorld) -> bool {
    world.reserved_long1 as i64 == ae::PF_PixelFormat_GPU_BGRA128 as i64
}

// ---------------------------------------------------------------- the suite

/// GetDeviceCount: one once the device is open.
unsafe extern "C" fn device_count(_: ae::PF_ProgPtr, count: *mut ae::A_u_long) -> ae::PF_Err {
    trace!("gpu device_count");
    // SAFETY: `count` is the plug-in's out value.
    match unsafe { count.as_mut() } {
        Some(out) => {
            *out = u32::from(device().is_some()) as ae::A_u_long;
            ae::PF_Err_NONE as ae::PF_Err
        }
        None => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// GetDeviceInfo.
unsafe extern "C" fn device_info(
    _: ae::PF_ProgPtr,
    index: ae::A_u_long,
    info: *mut ae::PF_GPUDeviceInfo,
) -> ae::PF_Err {
    trace!("gpu device_info index={index}");
    // SAFETY: `info` is the plug-in's out value.
    match (device(), unsafe { info.as_mut() }) {
        (Some(d), Some(out)) if index == 0 => {
            *out = d.info();
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// Acquire / ReleaseExclusiveDeviceAccess: the runner runs one command at a
/// time.
unsafe extern "C" fn exclusive(_: ae::PF_ProgPtr, index: ae::A_u_long) -> ae::PF_Err {
    trace!("gpu exclusive index={index}");
    if index == 0 && device().is_some() {
        ae::PF_Err_NONE as ae::PF_Err
    } else {
        crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err)
    }
}

/// AllocateDeviceMemory.
unsafe extern "C" fn alloc_device(
    _: ae::PF_ProgPtr,
    index: ae::A_u_long,
    bytes: usize,
    memory: *mut *mut c_void,
) -> ae::PF_Err {
    trace!("gpu alloc_device index={index} bytes={bytes}");
    // SAFETY: `memory` is the plug-in's out value.
    match (device(), unsafe { memory.as_mut() }) {
        (Some(d), Some(out)) if index == 0 => match d.alloc(bytes) {
            Ok(p) => {
                *out = p;
                ae::PF_Err_NONE as ae::PF_Err
            }
            Err(e) => {
                eprintln!("bae-aex-runner: GPU memory: {e}");
                ae::PF_Err_OUT_OF_MEMORY as ae::PF_Err
            }
        },
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// FreeDeviceMemory.
unsafe extern "C" fn free_device(
    _: ae::PF_ProgPtr,
    index: ae::A_u_long,
    memory: *mut c_void,
) -> ae::PF_Err {
    trace!("gpu free_device index={index}");
    match device() {
        Some(d) if index == 0 => {
            d.free(memory);
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// PurgeDeviceMemory / PurgeHostMemory: nothing is held back to purge.
unsafe extern "C" fn purge(
    _: ae::PF_ProgPtr,
    _: ae::A_u_long,
    _: usize,
    purged: *mut usize,
) -> ae::PF_Err {
    trace!("gpu purge");
    // SAFETY: the plug-in's optional out value.
    if let Some(out) = unsafe { purged.as_mut() } {
        *out = 0;
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// AllocateHostMemory.
unsafe extern "C" fn alloc_host(
    _: ae::PF_ProgPtr,
    index: ae::A_u_long,
    bytes: usize,
    memory: *mut *mut c_void,
) -> ae::PF_Err {
    trace!("gpu alloc_host index={index} bytes={bytes}");
    // SAFETY: `memory` is the plug-in's out value.
    match (device(), unsafe { memory.as_mut() }) {
        (Some(d), Some(out)) if index == 0 => {
            *out = d.alloc_host(bytes);
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// FreeHostMemory.
unsafe extern "C" fn free_host(
    _: ae::PF_ProgPtr,
    _: ae::A_u_long,
    memory: *mut c_void,
) -> ae::PF_Err {
    trace!("gpu free_host");
    match device() {
        Some(d) if d.free_host(memory) => ae::PF_Err_NONE as ae::PF_Err,
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// CreateGPUWorld: BGRA float only (PF_PixelFormat_GPU_BGRA128).
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn create_world(
    _: ae::PF_ProgPtr,
    index: ae::A_u_long,
    width: ae::A_long,
    height: ae::A_long,
    _: ae::PF_RationalScale,
    _: ae::PF_Field,
    format: ae::PF_PixelFormat,
    clear: ae::PF_Boolean,
    world: *mut *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    trace!("gpu create_world index={index} {width}x{height} format={format} clear={clear}");
    // SAFETY: `world` is the plug-in's out value.
    let (Some(d), Some(out)) = (device(), unsafe { world.as_mut() }) else {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    };
    if index != 0 || format as i64 != ae::PF_PixelFormat_GPU_BGRA128 as i64 {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
    match new_world(d, width, height, clear != 0) {
        Ok(w) => {
            *out = Box::into_raw(Box::new(w));
            ae::PF_Err_NONE as ae::PF_Err
        }
        Err(e) => {
            eprintln!("bae-aex-runner: GPU world: {e}");
            ae::PF_Err_OUT_OF_MEMORY as ae::PF_Err
        }
    }
}

/// DisposeGPUWorld: one CreateGPUWorld made.
unsafe extern "C" fn dispose_world(
    _: ae::PF_ProgPtr,
    world: *mut ae::PF_EffectWorld,
) -> ae::PF_Err {
    trace!("gpu dispose_world {}", crate::trace::world(world));
    if world.is_null() {
        return crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err);
    }
    // SAFETY: a box `create_world` made, disposed once.
    let w = unsafe { Box::from_raw(world) };
    if let Some(d) = device() {
        d.free(w.data.cast());
    }
    ae::PF_Err_NONE as ae::PF_Err
}

/// GetGPUWorldData: its device memory.
unsafe extern "C" fn world_data(
    _: ae::PF_ProgPtr,
    world: *mut ae::PF_EffectWorld,
    data: *mut *mut c_void,
) -> ae::PF_Err {
    trace!("gpu world_data {}", crate::trace::world(world));
    // SAFETY: the plug-in's world and out value.
    match unsafe { (world.as_ref(), data.as_mut()) } {
        (Some(w), Some(out)) if is_gpu(w) => {
            *out = w.data.cast();
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// GetGPUWorldSize.
unsafe extern "C" fn world_size(
    _: ae::PF_ProgPtr,
    world: *mut ae::PF_EffectWorld,
    size: *mut usize,
) -> ae::PF_Err {
    trace!("gpu world_size {}", crate::trace::world(world));
    // SAFETY: the plug-in's world and out value.
    match unsafe { (world.as_ref(), size.as_mut()) } {
        (Some(w), Some(out)) if is_gpu(w) => {
            *out = w.rowbytes as usize * w.height.max(0) as usize;
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

/// GetGPUWorldDeviceIndex: there is one device.
unsafe extern "C" fn world_device(
    _: ae::PF_ProgPtr,
    world: *mut ae::PF_EffectWorld,
    index: *mut ae::A_u_long,
) -> ae::PF_Err {
    trace!("gpu world_device {}", crate::trace::world(world));
    // SAFETY: the plug-in's world and out value.
    match unsafe { (world.as_ref(), index.as_mut()) } {
        (Some(w), Some(out)) if is_gpu(w) => {
            *out = 0;
            ae::PF_Err_NONE as ae::PF_Err
        }
        _ => crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err),
    }
}

pub(crate) static GPU_DEVICE_SUITE: ae::PF_GPUDeviceSuite1 = ae::PF_GPUDeviceSuite1 {
    GetDeviceCount: Some(device_count),
    GetDeviceInfo: Some(device_info),
    AcquireExclusiveDeviceAccess: Some(exclusive),
    ReleaseExclusiveDeviceAccess: Some(exclusive),
    AllocateDeviceMemory: Some(alloc_device),
    FreeDeviceMemory: Some(free_device),
    PurgeDeviceMemory: Some(purge),
    AllocateHostMemory: Some(alloc_host),
    FreeHostMemory: Some(free_host),
    PurgeHostMemory: Some(purge),
    CreateGPUWorld: Some(create_world),
    DisposeGPUWorld: Some(dispose_world),
    GetGPUWorldData: Some(world_data),
    GetGPUWorldSize: Some(world_size),
    GetGPUWorldDeviceIndex: Some(world_device),
};

// ---------------------------------------------------------------- Metal

#[cfg(target_os = "macos")]
mod metal {
    use std::ffi::c_void;
    use std::sync::Mutex;

    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_metal::{
        MTLBuffer, MTLCommandBuffer, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice,
        MTLResourceOptions,
    };

    type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;

    /// The system's default Metal device, a queue plug-ins submit to, and
    /// the buffers handed out (shared storage: the CPU reads and writes
    /// them directly).
    pub(super) struct Metal {
        device: Retained<ProtocolObject<dyn MTLDevice>>,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        buffers: Mutex<Vec<Buffer>>,
    }

    // SAFETY: Metal devices, queues and buffers may be used from any thread.
    unsafe impl Send for Metal {}
    // SAFETY: as above.
    unsafe impl Sync for Metal {}

    impl Metal {
        pub(super) fn open() -> Result<Metal, String> {
            let device = MTLCreateSystemDefaultDevice().ok_or("no Metal device")?;
            let queue = device.newCommandQueue().ok_or("no Metal command queue")?;
            Ok(Metal {
                device,
                queue,
                buffers: Mutex::new(Vec::new()),
            })
        }

        pub(super) fn device_ptr(&self) -> *mut c_void {
            Retained::as_ptr(&self.device).cast_mut().cast()
        }

        pub(super) fn queue_ptr(&self) -> *mut c_void {
            Retained::as_ptr(&self.queue).cast_mut().cast()
        }

        pub(super) fn alloc(&self, bytes: usize) -> Result<*mut c_void, String> {
            let buffer = self
                .device
                .newBufferWithLength_options(bytes.max(1), MTLResourceOptions::StorageModeShared)
                .ok_or_else(|| format!("no Metal buffer of {bytes} bytes"))?;
            let p = Retained::as_ptr(&buffer).cast_mut().cast();
            self.buffers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(buffer);
            Ok(p)
        }

        pub(super) fn free(&self, memory: *mut c_void) {
            self.buffers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|b| Retained::as_ptr(b).cast::<c_void>() != memory.cast_const());
        }

        /// The CPU address of buffer `memory` and its length.
        fn contents(&self, memory: *mut c_void) -> Result<(*mut u8, usize), String> {
            let buffers = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
            let b = buffers
                .iter()
                .find(|b| Retained::as_ptr(b).cast::<c_void>() == memory.cast_const())
                .ok_or("not a Metal buffer of this device")?;
            Ok((b.contents().as_ptr().cast(), b.length()))
        }

        /// Waits for the work queued so far.
        fn finish(&self) -> Result<(), String> {
            let done = self
                .queue
                .commandBuffer()
                .ok_or("no Metal command buffer")?;
            done.commit();
            done.waitUntilCompleted();
            Ok(())
        }

        pub(super) fn write(&self, memory: *mut c_void, bytes: &[u8]) -> Result<(), String> {
            self.finish()?;
            let (p, len) = self.contents(memory)?;
            if bytes.len() > len {
                return Err("more bytes than the buffer holds".into());
            }
            // SAFETY: the buffer's contents hold `len` bytes.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()) };
            Ok(())
        }

        pub(super) fn read(&self, memory: *mut c_void, bytes: &mut [u8]) -> Result<(), String> {
            self.finish()?;
            let (p, len) = self.contents(memory)?;
            if bytes.len() > len {
                return Err("more bytes than the buffer holds".into());
            }
            // SAFETY: as in `write`.
            unsafe { std::ptr::copy_nonoverlapping(p, bytes.as_mut_ptr(), bytes.len()) };
            Ok(())
        }
    }
}

// ---------------------------------------------------------------- CUDA

#[cfg(windows)]
mod cuda {
    use std::ffi::{c_int, c_uint, c_void};

    type Result_ = c_int;
    type Device = c_int;
    type Context = *mut c_void;
    type Stream = *mut c_void;
    type DevicePtr = u64;

    /// The NVIDIA driver's CUDA, loaded at run time (no CUDA SDK): device 0,
    /// its primary context and a stream plug-ins queue work on.
    pub(super) struct Cuda {
        _library: libloading::Library,
        pub(super) device: Device,
        pub(super) context: Context,
        pub(super) stream: Stream,
        push: unsafe extern "system" fn(Context) -> Result_,
        pop: unsafe extern "system" fn(*mut Context) -> Result_,
        mem_alloc: unsafe extern "system" fn(*mut DevicePtr, usize) -> Result_,
        mem_free: unsafe extern "system" fn(DevicePtr) -> Result_,
        to_device: unsafe extern "system" fn(DevicePtr, *const c_void, usize) -> Result_,
        to_host: unsafe extern "system" fn(*mut c_void, DevicePtr, usize) -> Result_,
        sync: unsafe extern "system" fn(Stream) -> Result_,
    }

    // SAFETY: CUDA contexts and streams may be used from any thread with the
    // context pushed, which every call here does.
    unsafe impl Send for Cuda {}
    // SAFETY: as above.
    unsafe impl Sync for Cuda {}

    fn check(what: &str, r: Result_) -> Result<(), String> {
        if r == 0 {
            Ok(())
        } else {
            Err(format!("{what} failed ({r})"))
        }
    }

    impl Cuda {
        pub(super) fn open() -> Result<Cuda, String> {
            // SAFETY: the NVIDIA driver's library; its exports have these
            // C signatures (CUDA driver API).
            unsafe {
                let library = libloading::Library::new("nvcuda.dll")
                    .map_err(|e| format!("no NVIDIA CUDA driver: {e}"))?;
                macro_rules! get {
                    ($name:literal) => {
                        *library
                            .get(concat!($name, "\0").as_bytes())
                            .map_err(|e| format!("{}: {e}", $name))?
                    };
                }
                let init: unsafe extern "system" fn(c_uint) -> Result_ = get!("cuInit");
                let device_get: unsafe extern "system" fn(*mut Device, c_int) -> Result_ =
                    get!("cuDeviceGet");
                let retain: unsafe extern "system" fn(*mut Context, Device) -> Result_ =
                    get!("cuDevicePrimaryCtxRetain");
                let stream_create: unsafe extern "system" fn(*mut Stream, c_uint) -> Result_ =
                    get!("cuStreamCreate");
                let push: unsafe extern "system" fn(Context) -> Result_ =
                    get!("cuCtxPushCurrent_v2");
                let pop: unsafe extern "system" fn(*mut Context) -> Result_ =
                    get!("cuCtxPopCurrent_v2");
                check("cuInit", init(0))?;
                let mut device = 0;
                check("cuDeviceGet", device_get(&mut device, 0))?;
                let mut context = std::ptr::null_mut();
                check("cuDevicePrimaryCtxRetain", retain(&mut context, device))?;
                check("cuCtxPushCurrent", push(context))?;
                let mut stream = std::ptr::null_mut();
                let made = check("cuStreamCreate", stream_create(&mut stream, 0));
                let mut popped = std::ptr::null_mut();
                pop(&mut popped);
                made?;
                Ok(Cuda {
                    device,
                    context,
                    stream,
                    push,
                    pop,
                    mem_alloc: get!("cuMemAlloc_v2"),
                    mem_free: get!("cuMemFree_v2"),
                    to_device: get!("cuMemcpyHtoD_v2"),
                    to_host: get!("cuMemcpyDtoH_v2"),
                    sync: get!("cuStreamSynchronize"),
                    _library: library,
                })
            }
        }

        /// Runs `f` with the context current.
        fn with<T>(&self, f: impl FnOnce() -> T) -> T {
            // SAFETY: the device's own context.
            unsafe { (self.push)(self.context) };
            let r = f();
            let mut popped = std::ptr::null_mut();
            // SAFETY: pops the context pushed above.
            unsafe { (self.pop)(&mut popped) };
            r
        }

        pub(super) fn alloc(&self, bytes: usize) -> Result<*mut c_void, String> {
            let mut p: DevicePtr = 0;
            self.with(|| {
                // SAFETY: an out pointer and a size.
                let r = unsafe { (self.mem_alloc)(&mut p, bytes.max(1)) };
                check("cuMemAlloc", r)
            })?;
            Ok(p as usize as *mut c_void)
        }

        pub(super) fn free(&self, memory: *mut c_void) {
            // SAFETY: memory `alloc` made.
            self.with(|| unsafe { (self.mem_free)(memory as usize as DevicePtr) });
        }

        pub(super) fn write(&self, memory: *mut c_void, bytes: &[u8]) -> Result<(), String> {
            self.with(|| {
                // SAFETY: the plug-ins' work first; then `bytes` into device
                // memory at least that long.
                unsafe {
                    check("cuStreamSynchronize", (self.sync)(self.stream))?;
                    check(
                        "cuMemcpyHtoD",
                        (self.to_device)(
                            memory as usize as DevicePtr,
                            bytes.as_ptr().cast(),
                            bytes.len(),
                        ),
                    )
                }
            })
        }

        pub(super) fn read(&self, memory: *mut c_void, bytes: &mut [u8]) -> Result<(), String> {
            self.with(|| {
                // SAFETY: as in `write`, the other way.
                unsafe {
                    check("cuStreamSynchronize", (self.sync)(self.stream))?;
                    check(
                        "cuMemcpyDtoH",
                        (self.to_host)(
                            bytes.as_mut_ptr().cast(),
                            memory as usize as DevicePtr,
                            bytes.len(),
                        ),
                    )
                }
            })
        }
    }
}
