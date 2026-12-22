//! Direct NVDEC -> D3D12 texture handoff. CUDA imports two dedicated
//! D3D12 allocations per slot. The decoder and renderer never share a CPU
//! pixel buffer. The last submission protects each slot against overwrite.
use super::ffi::{Api, Buffer, Frame, Ptr};
use crate::{FrameRequest, GpuFrame, MediaError, MediaGpu, Orientation, VideoInfo, YuvTextures};
use bae_gpu::wgpu;
use std::{ptr::null_mut, sync::OnceLock, time::Duration};
use windows::{
    Win32::{
        Foundation::CloseHandle,
        Graphics::{Direct3D12::*, Dxgi::Common::*},
    },
    core::PCWSTR,
};

#[repr(C)]
struct HandleDesc {
    kind: u32,
    handle: Ptr,
    name: Ptr,
    size: u64,
    flags: u32,
    reserved: [u32; 16],
}
#[repr(C)]
struct ArrayDesc {
    width: usize,
    height: usize,
    depth: usize,
    format: u32,
    channels: u32,
    flags: u32,
}
#[repr(C)]
struct Mapping {
    offset: u64,
    desc: ArrayDesc,
    levels: u32,
    reserved: [u32; 16],
}
#[derive(Default)]
#[repr(C)]
struct Copy2d {
    sx: usize,
    sy: usize,
    src_type: u32,
    src_host: Ptr,
    src_device: usize,
    src_array: Ptr,
    src_pitch: usize,
    dx: usize,
    dy: usize,
    dst_type: u32,
    dst_host: Ptr,
    dst_device: usize,
    dst_array: Ptr,
    dst_pitch: usize,
    width: usize,
    height: usize,
}
type Status = i32;
struct Driver {
    current_device: unsafe extern "system" fn(*mut i32) -> Status,
    device_luid: unsafe extern "system" fn(*mut u8, *mut u32, i32) -> Status,
    push: unsafe extern "system" fn(Ptr) -> Status,
    pop: unsafe extern "system" fn(*mut Ptr) -> Status,
    import: unsafe extern "system" fn(*mut Ptr, *const HandleDesc) -> Status,
    destroy: unsafe extern "system" fn(Ptr) -> Status,
    map: unsafe extern "system" fn(*mut Ptr, Ptr, *const Mapping) -> Status,
    unmap: unsafe extern "system" fn(Ptr) -> Status,
    level: unsafe extern "system" fn(*mut Ptr, Ptr, u32) -> Status,
    copy: unsafe extern "system" fn(*const Copy2d, Ptr) -> Status,
    sync: unsafe extern "system" fn(Ptr) -> Status,
    _lib: libloading::Library,
}
impl Driver {
    fn load() -> Option<Self> {
        // SAFETY: load only the display driver's system DLL. The CUDA
        // driver ABI on Win64 uses the system calling convention.
        unsafe {
            let lib: libloading::Library =
                libloading::os::windows::Library::load_with_flags("nvcuda.dll", 0x800)
                    .ok()?
                    .into();
            Some(Self {
                current_device: *lib.get(b"cuCtxGetDevice").ok()?,
                device_luid: *lib.get(b"cuDeviceGetLuid").ok()?,
                push: *lib.get(b"cuCtxPushCurrent_v2").ok()?,
                pop: *lib.get(b"cuCtxPopCurrent_v2").ok()?,
                import: *lib.get(b"cuImportExternalMemory").ok()?,
                destroy: *lib.get(b"cuDestroyExternalMemory").ok()?,
                map: *lib.get(b"cuExternalMemoryGetMappedMipmappedArray").ok()?,
                unmap: *lib.get(b"cuMipmappedArrayDestroy").ok()?,
                level: *lib.get(b"cuMipmappedArrayGetLevel").ok()?,
                copy: *lib.get(b"cuMemcpy2DAsync_v2").ok()?,
                sync: *lib.get(b"cuStreamSynchronize").ok()?,
                _lib: lib,
            })
        }
    }
    fn enter(&'static self, context: Ptr) -> Result<Guard, MediaError> {
        // SAFETY: the decoder's AVHWFramesContext retains this context.
        check(unsafe { (self.push)(context) }, "push")?;
        Ok(Guard(self))
    }
}
fn check(code: Status, stage: &str) -> Result<(), MediaError> {
    if code != 0 {
        return Err(MediaError::Platform {
            framework: "CUDA",
            message: format!("{stage} failed ({code})"),
        });
    }
    Ok(())
}
struct Guard(&'static Driver);
impl Drop for Guard {
    fn drop(&mut self) {
        let mut old = null_mut();
        // SAFETY: matched with the successful push on this thread.
        unsafe {
            (self.0.pop)(&mut old);
        }
    }
}
struct Plane {
    driver: &'static Driver,
    memory: Ptr,
    mip: Ptr,
    array: Ptr,
    view: wgpu::TextureView,
    bytes: usize,
    rows: usize,
}
impl Drop for Plane {
    fn drop(&mut self) {
        // SAFETY: planes are destroyed inside a context guard. The mapped
        // level is owned by the mipmapped array, not released separately.
        unsafe {
            if !self.mip.is_null() {
                (self.driver.unmap)(self.mip);
            }
            if !self.memory.is_null() {
                (self.driver.destroy)(self.memory);
            }
        }
    }
}
impl Plane {
    fn new(
        gpu: &MediaGpu,
        d3d: &ID3D12Device,
        driver: &'static Driver,
        width: u32,
        height: u32,
        channels: u32,
        deep: bool,
    ) -> Result<Self, MediaError> {
        let (dx, format) = match (deep, channels) {
            (true, 1) => (DXGI_FORMAT_R16_UINT, wgpu::TextureFormat::R16Uint),
            (true, _) => (DXGI_FORMAT_R16G16_UINT, wgpu::TextureFormat::Rg16Uint),
            (false, 1) => (DXGI_FORMAT_R8_UINT, wgpu::TextureFormat::R8Uint),
            _ => (DXGI_FORMAT_R8G8_UINT, wgpu::TextureFormat::Rg8Uint),
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(width),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: dx,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            CreationNodeMask: 1,
            VisibleNodeMask: 1,
            ..Default::default()
        };
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        // SAFETY: a committed, shareable, single-mip texture of exactly the
        // declared type. The wgpu view keeps its D3D12 allocation alive. Reads
        // from COMMON promote to a shader resource and decay after submission.
        unsafe {
            let mut resource: Option<ID3D12Resource> = None;
            d3d.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_SHARED,
                &desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut resource,
            )?;
            let resource = resource.ok_or_else(unsupported)?;
            let allocation = d3d.GetResourceAllocationInfo(0, &[desc]);
            let raw = wgpu::hal::dx12::Device::texture_from_raw(
                resource.clone(),
                format,
                wgpu::TextureDimension::D2,
                size,
                1,
                1,
            );
            let texture = gpu
                .context()
                .device()
                .create_texture_from_hal::<wgpu::hal::api::Dx12>(
                    raw,
                    &wgpu::TextureDescriptor {
                        label: Some("bae.media.cuda"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    wgpu::TextureUses::RESOURCE,
                );
            let mut plane = Self {
                driver,
                memory: null_mut(),
                mip: null_mut(),
                array: null_mut(),
                view: texture.create_view(&Default::default()),
                bytes: width as usize * channels as usize * if deep { 2 } else { 1 },
                rows: height as usize,
            };
            let handle = d3d.CreateSharedHandle(&resource, None, 0x10000000, PCWSTR::null())?;
            // CUDA_EXTERNAL_MEMORY_HANDLE_TYPE_D3D12_RESOURCE requires
            // CUDA_EXTERNAL_MEMORY_DEDICATED and leaves NT handle ownership here.
            let shared = HandleDesc {
                kind: 5,
                handle: handle.0,
                name: null_mut(),
                size: allocation.SizeInBytes,
                flags: 1,
                reserved: [0; 16],
            };
            let rc = (driver.import)(&mut plane.memory, &shared);
            let _ = CloseHandle(handle);
            check(rc, "import")?;
            let mapping = Mapping {
                offset: 0,
                desc: ArrayDesc {
                    width: width as usize,
                    height: height as usize,
                    depth: 0,
                    format: if deep { 2 } else { 1 },
                    channels,
                    flags: 0,
                },
                levels: 1,
                reserved: [0; 16],
            };
            check((driver.map)(&mut plane.mip, plane.memory, &mapping), "map")?;
            check((driver.level)(&mut plane.array, plane.mip, 0), "level")?;
            Ok(plane)
        }
    }
}
fn unsupported() -> MediaError {
    MediaError::Unsupported("CUDA to D3D12 sharing".into())
}
struct Slot {
    planes: [Plane; 2],
    last: Option<wgpu::SubmissionIndex>,
}
pub(super) struct Bridge {
    slots: Vec<Slot>,
    next: usize,
    d3d: ID3D12Device,
    driver: &'static Driver,
    api: &'static Api,
    context: Ptr,
    stream: Ptr,
    owner: *mut Buffer,
    software: i32,
}
// SAFETY: unique ownership, no concurrent access, driver calls enter the
// retained CUDA context for the duration of each operation.
unsafe impl Send for Bridge {}
impl Drop for Bridge {
    fn drop(&mut self) {
        if let Ok(_guard) = self.driver.enter(self.context) {
            self.slots.clear()
        }
        // SAFETY: the last mapped plane is released before its parent device.
        unsafe {
            (self.api.av_buffer_unref)(&mut self.owner);
        }
    }
}
impl Bridge {
    pub fn new(gpu: &MediaGpu, api: &'static Api, f: &Frame) -> Result<Self, MediaError> {
        static DRIVER: OnceLock<Option<Driver>> = OnceLock::new();
        let driver = DRIVER
            .get_or_init(Driver::load)
            .as_ref()
            .ok_or_else(unsupported)?;
        // SAFETY: retain D3D by COM reference. A CUDA AVFrame owns a reference
        // to AVHWFramesContext, which in turn owns AVCUDADeviceContext.
        unsafe {
            let d3d = gpu
                .context()
                .with_hal_device::<wgpu::hal::api::Dx12, _>(|d| d.raw_device().clone())
                .ok_or_else(unsupported)?;
            let buffer = f.hw_frames.as_ref().ok_or_else(unsupported)?;
            let frames = buffer
                .data
                .cast::<super::ffi::HardwareFrames>()
                .as_ref()
                .ok_or_else(unsupported)?;
            let device = frames
                .device
                .as_ref()
                .ok_or_else(unsupported)?
                .cuda
                .as_ref()
                .ok_or_else(unsupported)?;
            // Shared D3D resources cannot cross adapters. Check before
            // handing any texture to the CUDA driver on hybrid laptops.
            let _guard = driver.enter(device.context)?;
            let mut ordinal = 0;
            let mut node_mask = 0;
            let mut luid = [0u8; 8];
            check((driver.current_device)(&mut ordinal), "current device")?;
            check(
                (driver.device_luid)(luid.as_mut_ptr(), &mut node_mask, ordinal),
                "device LUID",
            )?;
            let adapter = d3d.GetAdapterLuid();
            if luid[..4] != adapter.LowPart.to_ne_bytes()
                || luid[4..] != adapter.HighPart.to_ne_bytes()
                || node_mask & 1 == 0
            {
                return Err(unsupported());
            }
            let owner = (api.av_buffer_ref)(f.hw_frames);
            if owner.is_null() {
                return Err(unsupported());
            }
            Ok(Self {
                slots: Vec::with_capacity(super::BRIDGE_SLOTS),
                next: 0,
                d3d,
                driver,
                api,
                context: device.context,
                stream: device.stream,
                owner,
                software: frames.software_format,
            })
        }
    }
    pub fn convert(
        &mut self,
        gpu: &MediaGpu,
        request: &FrameRequest,
        frame: &Frame,
        v: &VideoInfo,
        orientation: Orientation,
    ) -> Result<GpuFrame, MediaError> {
        // A stream may renegotiate the format without reopening the file.
        // Never read a plane using the preceding frame pool's layout.
        // SAFETY: both buffers are held by live AVBufferRef owners.
        let same_pool = unsafe {
            frame
                .hw_frames
                .as_ref()
                .is_some_and(|b| b.data == (*self.owner).data)
        };
        if !same_pool {
            return Err(unsupported());
        }
        let desc = super::pixels::descriptor(self.api, self.software)?;
        let [y, u, cr, _] = desc.planes;
        if y.index != 0
            || u.index != 1
            || cr.index != 1
            || u.offset != 0
            || y.shift != u.shift
            || frame.width != v.width as i32
            || frame.height != v.height as i32
        {
            return Err(unsupported());
        }
        let deep = y.bits > 8;
        let sub = [1 << desc.horizontal, 1 << desc.vertical];
        let _guard = self.driver.enter(self.context)?;
        if self.slots.len() == self.next {
            let luma = Plane::new(gpu, &self.d3d, self.driver, v.width, v.height, 1, deep)?;
            let uv = Plane::new(
                gpu,
                &self.d3d,
                self.driver,
                v.width.div_ceil(sub[0]),
                v.height.div_ceil(sub[1]),
                2,
                deep,
            )?;
            self.slots.push(Slot {
                planes: [luma, uv],
                last: None,
            });
        }
        let target = &mut self.slots[self.next];
        self.next = (self.next + 1) % super::BRIDGE_SLOTS;
        if let Some(index) = target.last.take() {
            gpu.context()
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: Some(index),
                    timeout: Some(Duration::from_secs(2)),
                })
                .map_err(|_| unsupported())?;
        }
        // Only the two device copies must finish before the D3D12 dispatch.
        // Work submitted for previous slots stays in flight.
        {
            let _timer = crate::timing::Timed::new(crate::timing::Stage::Upload);
            let mut status = 0;
            for (i, plane) in target.planes.iter().enumerate() {
                let pitch = frame.stride[i];
                if pitch < plane.bytes as i32 || frame.data[i].is_null() {
                    status = 1;
                    break;
                }
                let params = Copy2d {
                    src_type: 2,
                    src_device: frame.data[i].addr(),
                    src_pitch: pitch as usize,
                    dst_type: 3,
                    dst_array: plane.array,
                    width: plane.bytes,
                    height: plane.rows,
                    ..Default::default()
                };
                // SAFETY: both CUDA planes are valid for the borrowed frame,
                // and the mapped destination exactly matches the active area.
                status = unsafe { (self.driver.copy)(&params, self.stream) };
                if status != 0 {
                    break;
                }
            }
            // SAFETY: finish all copies (including a partially queued pair) while
            // the source, destination and context guard are still live.
            check(unsafe { (self.driver.sync)(self.stream) }, "synchronize")?;
            check(status, "copy")?;
        }
        let source = YuvTextures {
            orientation,
            luma: &target.planes[0].view,
            chroma: &target.planes[1].view,
            format: if deep {
                wgpu::TextureFormat::R16Uint
            } else {
                wgpu::TextureFormat::R8Uint
            },
            bits: y.bits as u8,
            width: v.width,
            height: v.height,
            color: v.color.clone(),
            pixel_aspect: v.pixel_aspect,
        };
        let (picture, index) = gpu.convert_planes(
            &source,
            request,
            None,
            sub,
            Some(1.0 / (1u32 << y.shift) as f32),
        )?;
        target.last = Some(index);
        Ok(picture)
    }
}
