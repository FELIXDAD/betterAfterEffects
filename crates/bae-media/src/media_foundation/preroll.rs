//! Keep decoded pictures passed on a seek, in their native 4:2:0 format.
use std::collections::VecDeque;

use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::IMFSample;

use crate::memory::{self, SharedBudget};
use crate::{MediaError, YuvLayout};

// All files and playheads share at most a quarter of BAE's GPU limit.
// Bound the number of objects too, even for tiny proxies.
const MAX_PICTURES: usize = 192;
static BUDGET: SharedBudget = SharedBudget::new(0);

#[derive(Default)]
pub(super) struct Pictures {
    frames: VecDeque<(i64, ID3D11Texture2D)>,
    layout: Option<YuvLayout>,
    size: u64,
}

impl Pictures {
    fn clear(&mut self) {
        BUDGET.remove(self.size * self.frames.len() as u64);
        self.frames.clear();
        self.layout = None;
    }

    pub fn get(&mut self, n: i64, layout: YuvLayout) -> Option<ID3D11Texture2D> {
        if self.layout != Some(layout) || memory::under_pressure() {
            self.clear();
            return None;
        }
        let slot = self.frames.iter().position(|(k, _)| *k == n)?;
        let frame = self.frames.remove(slot)?;
        let texture = frame.1.clone();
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
        sample: &IMFSample,
        layout: YuvLayout,
    ) -> Result<(), MediaError> {
        if memory::under_pressure() || self.frames.iter().any(|(index, _)| *index == n) {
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
            let dst = if self.frames.len() < MAX_PICTURES && BUDGET.try_add(self.size) {
                let desc = super::share::picture_desc(layout);
                let mut dst = None;
                if let Err(error) = device.CreateTexture2D(&desc, None, Some(&mut dst)) {
                    BUDGET.remove(self.size);
                    return Err(error.into());
                }
                dst.unwrap()
            } else if let Some((_, dst)) = self.frames.pop_front() {
                dst
            } else {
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
            context.CopySubresourceRegion(&dst, 0, 0, 0, 0, &src, idx, Some(&area));
            self.frames.push_back((n, dst));
        }
        Ok(())
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.clear();
    }
}
