//! Keep decoded pictures passed on a seek, in their native 4:2:0 format.
use std::collections::VecDeque;

use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_DECODER, D3D11_BOX, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::IMFSample;

use crate::memory::{self, SharedBudget};
use crate::{MediaError, YuvLayout};

// All files and playheads share at most a quarter of BAE's GPU limit.
// Bound the number of objects too, even for tiny proxies.
const MAX_PICTURES: usize = 192;
/// Allocate adjacent slices together, including on the first seek. Small
/// seeks only reserve as many slices as there are pictures left to keep.
const SLICES: u32 = 8;
static BUDGET: SharedBudget = SharedBudget::new(0);

struct Slot {
    index: Option<i64>,
    texture: ID3D11Texture2D,
    slice: u32,
}

#[derive(Default)]
pub(super) struct Pictures {
    // Unused slices first, then occupied slices in least-recently-used order.
    frames: VecDeque<Slot>,
    layout: Option<YuvLayout>,
    size: u64,
}

impl Pictures {
    fn clear(&mut self) {
        BUDGET.remove(self.size * self.frames.len() as u64);
        self.frames.clear();
        self.layout = None;
    }

    pub fn get(&mut self, n: i64, layout: YuvLayout) -> Option<(ID3D11Texture2D, u32)> {
        if self.layout != Some(layout) || memory::under_pressure() {
            self.clear();
            return None;
        }
        let slot = self.frames.iter().position(|s| s.index == Some(n))?;
        let frame = self.frames.remove(slot)?;
        let texture = (frame.texture.clone(), frame.slice);
        self.frames.push_back(frame);
        Some(texture)
    }

    /// Refresh the allowance once per run of passed pictures. Recycle
    /// existing storage when the remaining GPU headroom is exhausted.
    pub fn begin(&mut self, layout: YuvLayout) -> bool {
        if self.layout != Some(layout) || memory::under_pressure() {
            self.clear();
        }
        if memory::under_pressure() {
            return false;
        }
        let Some(mem) = memory::gpu_memory() else {
            return false;
        };
        let headroom = mem.limit().saturating_sub(mem.used);
        BUDGET.set_budget((mem.limit() / 4).min(BUDGET.bytes() + headroom));
        self.layout = Some(layout);
        self.size = (layout.len() as u64).next_multiple_of(64 * 1024);
        true
    }

    pub fn save(
        &mut self,
        n: i64,
        target: i64,
        sample: &IMFSample,
        layout: YuvLayout,
    ) -> Result<(), MediaError> {
        if memory::under_pressure() || self.frames.iter().any(|s| s.index == Some(n)) {
            return Ok(());
        }
        let Some((src, idx)) = super::texture(sample, layout)? else {
            return Ok(());
        };
        // Never hold on to an MF sample: exhausting the decoder's surface
        // pool would block the next ReadSample.
        // SAFETY: both resources belong to the same decoder device and use the
        // same 4:2:0 format. The immediate context orders the copies.
        unsafe {
            let device = src.GetDevice()?;
            let context = device.GetImmediateContext()?;
            let count = SLICES
                .min((target - n + 1) as u32)
                .min((MAX_PICTURES - self.frames.len()) as u32);
            let bytes = self.size * u64::from(count);
            if count > 0
                && self.frames.front().is_none_or(|s| s.index.is_some())
                && BUDGET.try_add(bytes)
            {
                let mut desc = super::share::picture_desc(layout);
                // D3D11 planar arrays with more than two slices need the
                // decoder bind flag. We only copy from them, never bind an SRV.
                desc.BindFlags = D3D11_BIND_DECODER.0 as u32;
                desc.ArraySize = count;
                let mut texture = None;
                if let Err(error) = device.CreateTexture2D(&desc, None, Some(&mut texture)) {
                    BUDGET.remove(bytes);
                    return Err(error.into());
                }
                let texture = texture.unwrap();
                for slice in 0..count {
                    self.frames.push_front(Slot {
                        index: None,
                        texture: texture.clone(),
                        slice,
                    });
                }
            }
            let Some(mut dst) = self.frames.pop_front() else {
                return Ok(());
            };
            let area = D3D11_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: layout.width,
                bottom: layout.height,
                back: 1,
            };
            context.CopySubresourceRegion(&dst.texture, dst.slice, 0, 0, 0, &src, idx, Some(&area));
            dst.index = Some(n);
            self.frames.push_back(dst);
        }
        Ok(())
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.clear();
    }
}
