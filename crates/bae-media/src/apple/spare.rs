//! The textures of frames that are gone, for the frames after them. The system
//! clears and maps the memory of a new texture when the first commands that
//! draw on it are submitted, one submission after the other: 1.8 ms for a 4K
//! frame on an M4, twice as long as converting the frame takes.

use std::time::{Duration, Instant};

use bae_gpu::{GpuContext, wgpu};
use bae_platform::memory::Pressure;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLResource, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureType, MTLTextureUsage,
};
use parking_lot::Mutex;

use crate::memory;

type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// One that was not used again for so long goes: playback stopped, or shows
/// fewer movies.
const KEPT: Duration = Duration::from_secs(1);

struct Spare {
    texture: Texture,
    since: Instant,
}

// SAFETY: Metal textures may be used and released from any thread.
unsafe impl Send for Spare {}
// SAFETY: as above.
unsafe impl Sync for Spare {}

/// Textures wgpu is done with, those longest here first.
static SPARES: Mutex<Vec<Spare>> = Mutex::new(Vec::new());

/// Holds a frame's texture until wgpu is done with it.
struct InUse(Option<Texture>);

// SAFETY: as for `Spare`.
unsafe impl Send for InUse {}
// SAFETY: as for `Spare`.
unsafe impl Sync for InUse {}

impl Drop for InUse {
    fn drop(&mut self) {
        let Some(texture) = self.0.take() else { return };
        let since = Instant::now();
        let gone = {
            let mut spares = SPARES.lock();
            spares.push(Spare { texture, since });
            surplus(&mut spares, since)
        };
        // (The system takes half a millisecond for a large one.)
        drop(gone);
    }
}

/// Bytes the spare ones may take together: a sixteenth of what is installed,
/// eight 4K layers' frames with 16 GB.
fn most() -> usize {
    let installed = bae_platform::memory::total_bytes().unwrap_or(8 << 30);
    (installed / 16) as usize
}

/// Takes out what is not needed any more, or too much.
fn surplus(spares: &mut Vec<Spare>, now: Instant) -> Vec<Spare> {
    let mut left = match memory::under_pressure() {
        true => 0,
        false => most(),
    };
    let fits = spares.iter().rev().take_while(|spare| {
        let bytes = spare.texture.allocatedSize();
        let stays = now - spare.since <= KEPT && bytes <= left;
        left -= if stays { bytes } else { 0 };
        stays
    });
    let gone = spares.len() - fits.count();
    spares.drain(..gone).collect()
}

/// Lets go of those nobody used lately, and of all when memory is short.
pub(crate) fn tidy() {
    if SPARES.lock().is_empty() {
        return;
    }
    let short = memory::system_pressure() != Pressure::Normal;
    let gone = {
        let mut spares = SPARES.lock();
        match short {
            true => std::mem::take(&mut *spares),
            false => surplus(&mut spares, Instant::now()),
        }
    };
    drop(gone);
}

fn spare_or_new(
    device: &ProtocolObject<dyn MTLDevice>,
    size: wgpu::Extent3d,
    usage: MTLTextureUsage,
) -> Option<Texture> {
    let size = (size.width as usize, size.height as usize);
    let mut spares = SPARES.lock();
    // The one here last: those too many get old.
    let at = spares.iter().rposition(|Spare { texture: t, .. }| {
        (t.width(), t.height()) == size && t.usage() == usage && *t.device() == *device
    });
    if let Some(at) = at {
        return Some(spares.remove(at).texture);
    }
    drop(spares);
    let new = MTLTextureDescriptor::new();
    new.setTextureType(MTLTextureType::Type2D);
    new.setPixelFormat(MTLPixelFormat::RGBA16Float);
    // SAFETY: the caller has checked the size against the limits.
    unsafe {
        new.setWidth(size.0);
        new.setHeight(size.1);
    }
    new.setUsage(usage);
    new.setStorageMode(MTLStorageMode::Private);
    device.newTextureWithDescriptor(&new)
}

/// A texture for a frame as `desc` says, of half floats, to draw on or to store
/// into: that of a frame that is gone, or a new one. `None`: not on Metal.
pub(crate) fn texture(
    ctx: &GpuContext,
    desc: &wgpu::TextureDescriptor<'_>,
) -> Option<wgpu::Texture> {
    debug_assert_eq!(desc.format, wgpu::TextureFormat::Rgba16Float);
    // SAFETY: only the device handle is cloned out of the closure.
    let device =
        unsafe { ctx.with_hal_device::<wgpu::hal::api::Metal, _>(|d| d.raw_device().clone()) }?;
    let size = desc.size;
    let target = match desc.usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT) {
        true => MTLTextureUsage::RenderTarget,
        false => MTLTextureUsage::ShaderWrite,
    };
    let usage = MTLTextureUsage::ShaderRead | target;
    let texture = autoreleasepool(|_| spare_or_new(&device, size, usage))?;
    let in_use = InUse(Some(texture.clone()));
    // SAFETY: a 2D texture of this device as `desc` says. It is used again only
    // after wgpu dropped it, on the same queue: Metal keeps the order. Whoever
    // gets a frame's texture draws all of it first.
    Some(unsafe {
        let hal = wgpu::hal::metal::Device::texture_from_raw(
            texture,
            desc.format,
            MTLTextureType::Type2D,
            1,
            1,
            wgpu::hal::CopyExtent {
                width: size.width,
                height: size.height,
                depth: 1,
            },
            Some(Box::new(move || drop(in_use))),
        );
        ctx.device()
            .create_texture_from_hal::<wgpu::hal::api::Metal>(
                hal,
                desc,
                wgpu::TextureUses::UNINITIALIZED,
            )
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{AlphaMode, ColorInfo, CpuFrame, FrameRequest, GpuFrame, MediaGpu, PixelFormat};

    /// Frames of this test only: the textures are those of the whole process.
    const SIZE: [u32; 2] = [333, 77];

    fn raw(frame: &GpuFrame) -> *const ProtocolObject<dyn MTLTexture> {
        // SAFETY: only looked at.
        let hal = unsafe { frame.texture.as_hal::<wgpu::hal::api::Metal>() };
        std::ptr::from_ref(hal.unwrap().raw_handle())
    }

    fn spares() -> usize {
        let ours = |s: &&Spare| s.texture.width() == SIZE[0] as usize;
        SPARES.lock().iter().filter(ours).count()
    }

    #[test]
    fn textures_are_used_again_once_their_frames_are_gone() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = Arc::new(MediaGpu::new(ctx.clone()));
        let [width, height] = SIZE;
        let show = |level: u8| {
            let frame = CpuFrame {
                width,
                height,
                format: PixelFormat::Rgba8,
                data: [level, 0, 255 - level, 255].repeat((width * height) as usize),
                pixel_aspect: crate::PixelAspect::SQUARE,
                alpha: AlphaMode::Opaque,
                color: ColorInfo::srgb(),
            };
            gpu.upload(&frame, &FrameRequest::new(0)).unwrap()
        };
        let check = |frame: &GpuFrame, level: u8| {
            let read = gpu.read_back(frame).unwrap();
            for (x, y) in [
                (0, 0),
                (width - 1, 0),
                (0, height - 1),
                (width - 1, height - 1),
            ] {
                let [r, _, b, _] = read.pixel_f32(x, y).map(|v| (v * 255.).round() as u8);
                assert_eq!([r, b], [level, 255 - level], "{x} {y}");
            }
        };
        // Four are shown at a time: each keeps its picture while others come and go.
        let mut shown = std::collections::VecDeque::new();
        let mut textures = std::collections::BTreeSet::new();
        for level in 0..60 {
            let frame = show(level);
            textures.insert(raw(&frame));
            shown.push_back((frame, level));
            if shown.len() > 4 {
                shown.pop_front();
            }
            for (frame, level) in &shown {
                check(frame, *level);
            }
            let distinct: std::collections::BTreeSet<_> =
                shown.iter().map(|(frame, _)| raw(frame)).collect();
            assert_eq!(distinct.len(), shown.len());
        }
        assert!(textures.len() < 12, "{} textures", textures.len());
        shown.clear();
        ctx.wait_idle().unwrap();
        assert!(spares() > 0);
        std::thread::sleep(KEPT + Duration::from_millis(10));
        tidy();
        assert_eq!(spares(), 0);
    }
}
