//! Zero-copy hand-over of hardware-decoded frames to wgpu's D3D12 device.
//!
//! DXVA decodes NV12 / P010 into slices of a D3D11 texture array that D3D12
//! cannot open. Each frame is copied on the GPU into one of a few textures
//! shared with D3D12 (an NT handle opened by wgpu's device), and BAE's YUV
//! pass reads it from there: no readback, no upload. Needs the decoder's
//! D3D11 device on wgpu's adapter ([`super::use_adapter`]).

use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_gpu::wgpu;
use parking_lot::Mutex;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_NV12, DXGI_FORMAT_P010, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE, IDXGIResource1,
};
use windows::core::{BOOL, Interface, PCWSTR};

use crate::MediaError;
use crate::gpu::MediaGpu;
use crate::yuv::YuvLayout;

/// Shared textures per decoder. A frame's texture is written again
/// `SLOTS` frames later, long after its conversion ran; a conversion still
/// in flight is waited for (at most [`WAIT`]).
const SLOTS: usize = 3;
/// Longest wait for the GPU (a conversion still reading a texture, the copy
/// into it) before the frame fails instead of hanging the decoder. A card whose memory
/// other programs have is that slow for a while; one that hangs is reset by Windows
/// sooner than this, and the wait ends with the device.
const WAIT: Duration = Duration::from_secs(15);

#[derive(Default)]
struct Fence {
    generation: u64,
    latest: Option<wgpu::SubmissionIndex>,
}

struct Slot {
    d3d11: ID3D11Texture2D,
    texture: wgpu::Texture,
    /// Last conversion that may still be reading the shared picture.
    fence: Arc<Mutex<Fence>>,
}

/// A decoder's textures shared with wgpu.
pub(super) struct SharedFrames {
    context: ID3D11DeviceContext,
    query: ID3D11Query,
    layout: YuvLayout,
    d3d12: ID3D12Device,
    slots: Vec<Slot>,
    next: usize,
}

/// A decoded frame in a shared texture, ready for `MediaGpu::convert_yuv_submitted`.
pub(super) struct SharedFrame {
    pub luma: wgpu::TextureView,
    pub chroma: wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    fence: Arc<Mutex<Fence>>,
}

impl SharedFrame {
    /// Its conversion was submitted as `index`: the texture is free again
    /// once that is done.
    pub fn converted(&self, gpu: &MediaGpu, index: wgpu::SubmissionIndex) {
        let generation = {
            let mut fence = self.fence.lock();
            fence.generation += 1;
            fence.latest = Some(index);
            fence.generation
        };
        let fence = self.fence.clone();
        gpu.context().queue().on_submitted_work_done(move || {
            let mut fence = fence.lock();
            if fence.generation == generation {
                fence.latest = None;
            }
        });
    }
}

impl SharedFrames {
    /// Whether `gpu` can take `bits`-bit shared frames: wgpu on D3D12 with
    /// the planar formats.
    pub fn supported(gpu: &MediaGpu, bits: u8) -> bool {
        let ctx = gpu.context();
        let needed = if bits > 8 {
            wgpu::Features::TEXTURE_FORMAT_P010 | wgpu::Features::TEXTURE_FORMAT_16BIT_NORM
        } else {
            wgpu::Features::TEXTURE_FORMAT_NV12
        };
        ctx.adapter_info().backend == wgpu::Backend::Dx12
            && ctx.device().features().contains(needed)
    }

    /// Shared textures for `layout` frames decoded on `device`.
    pub fn new(
        gpu: &MediaGpu,
        device: &ID3D11Device,
        layout: YuvLayout,
    ) -> Result<Self, MediaError> {
        // SAFETY: the D3D12 device is cloned (reference counted) out of the
        // closure; wgpu keeps its own reference.
        let d3d12 = unsafe {
            gpu.context()
                .with_hal_device::<wgpu::hal::api::Dx12, _>(|d| d.raw_device().clone())
        }
        .ok_or_else(|| MediaError::Unsupported("wgpu is not on D3D12".into()))?;
        // SAFETY: plain object creation on a live device.
        let (context, query) = unsafe {
            let context = device.GetImmediateContext()?;
            let mut query = None;
            device.CreateQuery(
                &D3D11_QUERY_DESC {
                    Query: D3D11_QUERY_EVENT,
                    MiscFlags: 0,
                },
                Some(&mut query),
            )?;
            (context, query.unwrap())
        };
        Ok(Self {
            context,
            query,
            layout,
            d3d12,
            slots: Vec::with_capacity(SLOTS),
            next: 0,
        })
    }

    /// The frames' layout.
    pub fn layout(&self) -> YuvLayout {
        self.layout
    }

    /// Copies slice `index` of the decoder's `texture` into the next shared
    /// texture and waits until the GPU finished the copy.
    pub fn copy(
        &mut self,
        gpu: &MediaGpu,
        texture: &ID3D11Texture2D,
        index: u32,
    ) -> Result<SharedFrame, MediaError> {
        // A new playhead only needs one shared texture to deliver its first
        // picture. Grow the ring as pictures arrive, then reuse its slots.
        if self.next == self.slots.len() {
            // SAFETY: the source texture belongs to this reader's device.
            let device = unsafe { texture.GetDevice()? };
            self.slots
                .push(slot(gpu, &device, &self.d3d12, self.layout)?);
        }
        let slot = &self.slots[self.next];
        self.next = (self.next + 1) % SLOTS;
        // Its last conversion usually finished long ago (the flag clears
        // when the device is polled); wait for the GPU only when it has not,
        // and only for that conversion.
        let device = gpu.context().device();
        if slot.fence.lock().latest.is_some() {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        let latest = slot.fence.lock().latest.clone();
        if let Some(index) = latest {
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: Some(index),
                    timeout: Some(WAIT),
                })
                .map_err(|e| {
                    MediaError::Unsupported(format!(
                        "the GPU did not finish converting a decoded frame: {e}"
                    ))
                })?;
        }
        let area = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: self.layout.width,
            bottom: self.layout.height,
            back: 1,
        };
        // SAFETY: both textures are live on the same device with the same
        // format; the box lies inside both. The event query tells when the
        // copy is done (its data is a BOOL, written once it is).
        unsafe {
            self.context.CopySubresourceRegion(
                &slot.d3d11,
                0,
                0,
                0,
                0,
                texture,
                index,
                Some(&area),
            );
            self.context.End(&self.query);
            self.context.Flush();
            let started = Instant::now();
            loop {
                let mut done = BOOL(0);
                self.context.GetData(
                    &self.query,
                    Some(std::ptr::from_mut(&mut done).cast::<c_void>()),
                    size_of::<BOOL>() as u32,
                    0,
                )?;
                if done.as_bool() {
                    break;
                }
                if started.elapsed() > WAIT {
                    return Err(MediaError::Unsupported(
                        "the GPU did not finish copying a decoded frame".into(),
                    ));
                }
                std::thread::yield_now();
            }
        }
        let deep = self.layout.bits > 8;
        let (luma, chroma) = if deep {
            (
                wgpu::TextureFormat::R16Unorm,
                wgpu::TextureFormat::Rg16Unorm,
            )
        } else {
            (wgpu::TextureFormat::R8Unorm, wgpu::TextureFormat::Rg8Unorm)
        };
        let view = |format, aspect| {
            slot.texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("bae.media.shared.plane"),
                format: Some(format),
                aspect,
                ..Default::default()
            })
        };
        Ok(SharedFrame {
            luma: view(luma, wgpu::TextureAspect::Plane0),
            chroma: view(chroma, wgpu::TextureAspect::Plane1),
            format: luma,
            fence: slot.fence.clone(),
        })
    }
}

/// A private copy of a decoded picture. Do not inherit CPU access flags
/// from a staging surface returned by Media Foundation.
pub(super) fn picture_desc(layout: YuvLayout) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: layout.width,
        Height: layout.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: if layout.bits > 8 {
            DXGI_FORMAT_P010
        } else {
            DXGI_FORMAT_NV12
        },
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        ..Default::default()
    }
}

/// A texture on the decoder's D3D11 device, opened on wgpu's D3D12 device.
fn slot(
    gpu: &MediaGpu,
    device: &ID3D11Device,
    d3d12: &ID3D12Device,
    layout: YuvLayout,
) -> Result<Slot, MediaError> {
    let desc = D3D11_TEXTURE2D_DESC {
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        MiscFlags: (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0) as u32,
        ..picture_desc(layout)
    };
    // SAFETY: a shareable texture on a live device; the NT handle is closed
    // once D3D12 opened it (the resource keeps the memory alive).
    let (d3d11, resource) = unsafe {
        let mut d3d11 = None;
        device.CreateTexture2D(&desc, None, Some(&mut d3d11))?;
        let d3d11: ID3D11Texture2D = d3d11.unwrap();
        let handle: HANDLE = d3d11.cast::<IDXGIResource1>()?.CreateSharedHandle(
            None,
            DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0,
            PCWSTR::null(),
        )?;
        let mut resource: Option<ID3D12Resource> = None;
        let opened = d3d12.OpenSharedHandle(handle, &mut resource);
        let _ = CloseHandle(handle);
        opened?;
        (d3d11, resource.unwrap())
    };
    Ok(Slot {
        texture: wrap(gpu, resource, layout),
        d3d11,
        fence: Arc::default(),
    })
}

/// `resource` (an NV12 / P010 texture) as a wgpu texture.
fn wrap(gpu: &MediaGpu, resource: ID3D12Resource, layout: YuvLayout) -> wgpu::Texture {
    let format = if layout.bits > 8 {
        wgpu::TextureFormat::P010
    } else {
        wgpu::TextureFormat::NV12
    };
    let size = wgpu::Extent3d {
        width: layout.width,
        height: layout.height,
        depth_or_array_layers: 1,
    };
    // SAFETY: `resource` is a 2D, single-mip, single-sample texture of
    // `format` and `size` on wgpu's device. It starts in the COMMON state,
    // which D3D12 promotes to a shader-resource state on the first read (all
    // wgpu does with it), and decays back to after each submission.
    unsafe {
        let hal = wgpu::hal::dx12::Device::texture_from_raw(
            resource,
            format,
            wgpu::TextureDimension::D2,
            size,
            1,
            1,
        );
        gpu.context()
            .device()
            .create_texture_from_hal::<wgpu::hal::api::Dx12>(
                hal,
                &wgpu::TextureDescriptor {
                    label: Some("bae.media.shared"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::TextureUses::RESOURCE,
            )
    }
}
