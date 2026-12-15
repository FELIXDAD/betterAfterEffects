//! Memory another process maps too, as wgpu buffers without a copy (the AE
//! plug-in runner's frame memory, workstream 20): the GPU reads and writes
//! the memory itself, so a frame converted on the GPU is already where the
//! plug-in reads it.
//!
//! | API | How |
//! |---|---|
//! | Metal | `newBufferWithBytesNoCopy` over the pages (shared storage) |
//! | Direct3D 12 | a heap opened from the memory's file mapping, a buffer placed in it |

use std::ffi::c_void;

use crate::context::{GpuContext, GpuError};

/// Memory to wrap. It must be page-aligned, a whole number of pages long,
/// and stay mapped while any buffer over it lives.
#[derive(Debug, Clone, Copy)]
pub struct ExternalMemory {
    /// Its first byte.
    pub ptr: *mut c_void,
    /// Bytes.
    pub len: u64,
    /// Windows: the file mapping the memory is a view of (D3D12 opens heaps
    /// from file mappings).
    #[cfg(windows)]
    pub mapping: *mut c_void,
}

impl GpuContext {
    /// `memory` as a buffer of `usage` on this device.
    ///
    /// # Safety
    /// `memory` is as [`ExternalMemory`] says, and nothing writes it while
    /// GPU work on the buffer is pending.
    pub unsafe fn buffer_over_memory(
        &self,
        memory: ExternalMemory,
        usage: wgpu::BufferUsages,
    ) -> Result<wgpu::Buffer, GpuError> {
        let desc = wgpu::BufferDescriptor {
            label: Some("bae.external-memory"),
            size: memory.len,
            usage,
            mapped_at_creation: false,
        };
        #[cfg(target_vendor = "apple")]
        {
            use objc2_metal::{MTLDevice, MTLResourceOptions};
            let pointer = std::ptr::NonNull::new(memory.ptr)
                .ok_or_else(|| GpuError::Unsupported("no memory to wrap".into()))?;
            let raw = {
                // SAFETY: the device is alive; the guard is dropped before
                // wgpu takes the buffer.
                let hal = unsafe { self.device().as_hal::<wgpu::hal::api::Metal>() }
                    .ok_or_else(|| GpuError::Unsupported("not a Metal device".into()))?;
                // SAFETY: page-aligned memory of whole pages that outlives the
                // buffer (as the caller accepts); no deallocator: it is not
                // the buffer's to free.
                unsafe {
                    hal.raw_device()
                        .newBufferWithBytesNoCopy_length_options_deallocator(
                            pointer,
                            memory.len as usize,
                            MTLResourceOptions::StorageModeShared,
                            None,
                        )
                }
                .ok_or_else(|| {
                    GpuError::Unsupported("Metal cannot use this memory for a buffer".into())
                })?
            };
            // SAFETY: a buffer of this device, `len` bytes, initialized.
            let hal_buffer = unsafe { wgpu::hal::metal::Device::buffer_from_raw(raw, memory.len) };
            // SAFETY: as above; `desc` describes it.
            Ok(unsafe {
                self.device()
                    .create_buffer_from_hal::<wgpu::hal::api::Metal>(hal_buffer, &desc)
            })
        }
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::Graphics::Direct3D12::*;
            use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
            use windows::core::Interface;
            let resource = {
                // SAFETY: the device is alive; the guard is dropped before
                // wgpu takes the buffer.
                let hal = unsafe { self.device().as_hal::<wgpu::hal::api::Dx12>() }
                    .ok_or_else(|| GpuError::Unsupported("not a Direct3D 12 device".into()))?;
                let device: ID3D12Device3 = hal
                    .raw_device()
                    .cast()
                    .map_err(|e| GpuError::Unsupported(format!("ID3D12Device3: {e}")))?;
                // SAFETY: the file mapping of the memory (as the caller
                // accepts).
                let heap: ID3D12Heap =
                    unsafe { device.OpenExistingHeapFromFileMapping(HANDLE(memory.mapping)) }
                        .map_err(|e| {
                            GpuError::Unsupported(format!("opening the frame memory: {e}"))
                        })?;
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Alignment: 0,
                    Width: memory.len,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: DXGI_FORMAT_UNKNOWN,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
                        | D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER,
                };
                let mut resource: Option<ID3D12Resource> = None;
                // SAFETY: a buffer over the whole heap.
                unsafe {
                    device.CreatePlacedResource(
                        &heap,
                        0,
                        &desc,
                        D3D12_RESOURCE_STATE_COMMON,
                        None,
                        &mut resource,
                    )
                }
                .map_err(|e| {
                    GpuError::Unsupported(format!("a buffer over the frame memory: {e}"))
                })?;
                resource.ok_or_else(|| GpuError::Unsupported("no buffer".into()))?
            };
            // SAFETY: a buffer of this device, `len` bytes, initialized.
            let hal_buffer =
                unsafe { wgpu::hal::dx12::Device::buffer_from_raw(resource, memory.len) };
            // SAFETY: as above; `desc` describes it.
            Ok(unsafe {
                self.device()
                    .create_buffer_from_hal::<wgpu::hal::api::Dx12>(hal_buffer, &desc)
            })
        }
        #[cfg(not(any(target_vendor = "apple", windows)))]
        {
            let _ = (memory, desc);
            Err(GpuError::Unsupported(
                "external memory is only wrapped on Metal and Direct3D 12".into(),
            ))
        }
    }
}
