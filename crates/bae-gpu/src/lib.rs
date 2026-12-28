//! BAE GPU layer.
//!
//! One [`GpuContext`] (instance, adapter, device, queue) is created per process and
//! shared — as `Arc<GpuContext>` — by the renderer, the UI and plugins. Frames
//! therefore stay on the GPU end to end: the compositor renders into a texture,
//! the UI samples that same texture ([`viewport::ViewportTextureRegistry`]), and a
//! native plugin can get the underlying Metal / D3D12 objects ([`native`]).
//!
//! * [`GpuContext::new_headless`] / [`GpuContext::new_with_surface`] — creation with
//!   a high-performance adapter preference, software fallback and optional
//!   features ([`caps::optional_features`]); device-lost callbacks and
//!   [`GpuContext::recreate`] for recovery.
//! * [`caps`] — capability flags and the `bae gpu-info` report.
//! * [`surface::WindowSurface`] — swapchain configuration, resize, present mode,
//!   frame latency, lost/outdated handling, HDR/wide-gamut format discovery.
//! * [`timer::GpuTimer`] — GPU timestamps (when supported).
//! * [`transfer`] — texture → CPU readback (row padding handled) and CPU → texture
//!   upload (plugin CPU nodes, thumbnails, Agent screenshots).
//! * [`native`] — raw Metal / D3D12 handles for plugin interop.
//! * [`GpuModule`] — the app module (resources + `bae gpu-info`).
//! * [`testing::shared_context`] — one context per test process for GPU tests.
//!
//! `wgpu` is re-exported so dependants use exactly the pinned version.

mod buffers;
pub mod caps;
pub mod channels;
mod context;
#[cfg(any(windows, test))]
mod display;
pub mod draws;
pub mod external;
mod module;
pub mod native;
mod pace;
mod stopped;
pub mod surface;
pub mod testing;
pub mod timer;
pub mod transfer;
mod uniforms;
pub mod viewport;
pub mod warm_up;
pub mod wgsl_pack;
pub mod wgsl_text;
mod writes;

pub use buffers::BufferInit;
pub use caps::{GpuCapabilities, GpuReport, optional_features};
pub use context::{
    ADAPTER_ENV, AdapterSelection, BACKEND_ENV, DX12_COMPILER_ENV, DeviceLostInfo,
    DeviceLostSubscription, EDGES_ENV, Faults, GpuContext, GpuContextDescriptor, GpuError,
    LimitsPreference, POWER_ENV, VALIDATION_ENV, backend_name, device_type_name, dx12_compiler,
    out_of_memory_errors, parse_backends, primary_backends, simulate_error, simulate_out_of_memory,
};
pub use module::GpuModule;
pub use native::{NativeApi, NativeDevice, NativeTexture};
pub use pace::Pace;
pub use stopped::{DRAWN_AGAIN, drawn_whole, simulate_stopped_submission, stopped_submissions};
pub use surface::{
    PresentModePreference, SurfaceColorInfo, SurfaceColorPreference, SurfaceFrame, SurfaceOptions,
    WindowSurface,
};
pub use uniforms::{RING_SIZE, Uniforms};
pub use viewport::{ViewportTextureId, ViewportTextureRegistry};
pub use warm_up::WarmUp;
pub use wgpu;
#[cfg(windows)]
pub use wgpu_hal::dx12::{bake_fxc_into, set_fxc_cache_directory, small_memory_blocks};
pub use wgsl_pack::{Pack, Wgsl};
pub use writes::{LaterWrites, Writes};
