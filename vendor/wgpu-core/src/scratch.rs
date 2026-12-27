use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::mem::ManuallyDrop;

use wgt::BufferUses;

use crate::device::{Device, DeviceError};
use crate::{hal_label, resource_log};

/// autbot: a scratch buffer that no submission uses any more, kept for the next build.
#[derive(Debug)]
struct Spare<B> {
    size: u64,
    raw: B,
    /// How many scratch buffers have been asked for since it was put here.
    idle: u32,
}

/// autbot: scratch buffers waiting for their next use.
///
/// wgpu made one for every call that builds and destroyed it after the submission. A game that builds each frame did
/// that each frame, and whenever the allocator's blocks happened to be full, each one took a new block of 256 MB from the
/// driver and gave it back a frame or two later: milliseconds a frame, coming and going with how much else is loaded.
#[derive(Debug)]
pub(crate) struct ScratchPool<B = Box<dyn hal::DynBuffer>> {
    spare: Vec<Spare<B>>,
}

impl<B> ScratchPool<B> {
    /// A spare buffer that was passed over this many times in a row is given up.
    const IDLE: u32 = 600;
    /// Larger buffers (a whole world's structures built at once) are not kept.
    const LARGEST: u64 = 128 << 20;
    /// Sizes are rounded up to this, so that a frame that needs slightly more than the last still finds one.
    const STEP: u64 = 1 << 20;

    pub(crate) const fn new() -> Self {
        Self { spare: Vec::new() }
    }

    /// The size to make a buffer in that must hold `size` bytes.
    fn roomy(size: u64) -> u64 {
        if size > Self::LARGEST {
            return size;
        }
        (size + size / 4).next_multiple_of(Self::STEP).min(Self::LARGEST)
    }

    /// The smallest spare buffer that holds `size` bytes, if any, and the buffers that nobody has wanted for long.
    fn take(&mut self, size: u64) -> (Option<(u64, B)>, Vec<B>) {
        let best = (0..self.spare.len())
            .filter(|&i| self.spare[i].size >= size)
            .min_by_key(|&i| self.spare[i].size);
        let found = best.map(|i| {
            let s = self.spare.swap_remove(i);
            (s.size, s.raw)
        });
        let mut old = Vec::new();
        let mut i = 0;
        while i < self.spare.len() {
            self.spare[i].idle += 1;
            if self.spare[i].idle > Self::IDLE {
                old.push(self.spare.swap_remove(i).raw);
            } else {
                i += 1;
            }
        }
        (found, old)
    }

    /// Keeps a buffer that is no longer in use, or hands it back to be destroyed.
    fn put(&mut self, size: u64, raw: B) -> Option<B> {
        if size > Self::LARGEST {
            return Some(raw);
        }
        self.spare.push(Spare { size, raw, idle: 0 });
        None
    }

    /// All of them, when the device goes.
    pub(crate) fn drain(&mut self) -> impl Iterator<Item = B> + '_ {
        self.spare.drain(..).map(|s| s.raw)
    }
}

#[derive(Debug)]
pub struct ScratchBuffer {
    raw: ManuallyDrop<Box<dyn hal::DynBuffer>>,
    size: u64,
    device: Arc<Device>,
}

impl ScratchBuffer {
    pub(crate) fn new(device: &Arc<Device>, size: wgt::BufferSize) -> Result<Self, DeviceError> {
        let (found, old) = device.scratch_pool.lock().take(size.get());
        for raw in old {
            // SAFETY: buffers come to the pool only once the GPU is done with them.
            unsafe { device.raw().destroy_buffer(raw) };
        }
        if let Some((size, raw)) = found {
            return Ok(Self {
                raw: ManuallyDrop::new(raw),
                size,
                device: device.clone(),
            });
        }
        let size = ScratchPool::<Box<dyn hal::DynBuffer>>::roomy(size.get());
        let raw = unsafe {
            device
                .raw()
                .create_buffer(&hal::BufferDescriptor {
                    label: hal_label(Some("(wgpu) scratch buffer"), device.instance_flags),
                    size,
                    usage: BufferUses::ACCELERATION_STRUCTURE_SCRATCH,
                    memory_flags: hal::MemoryFlags::empty(),
                })
                .map_err(DeviceError::from_hal)?
        };
        Ok(Self {
            raw: ManuallyDrop::new(raw),
            size,
            device: device.clone(),
        })
    }
    pub(crate) fn raw(&self) -> &dyn hal::DynBuffer {
        self.raw.as_ref()
    }
}

impl Drop for ScratchBuffer {
    fn drop(&mut self) {
        // SAFETY: We are in the Drop impl and we don't use self.raw anymore after this point.
        let raw = unsafe { ManuallyDrop::take(&mut self.raw) };
        // (a scratch buffer is dropped when its submission is done, or was never submitted: it is free for the next)
        let unwanted = self.device.scratch_pool.lock().put(self.size, raw);
        if let Some(raw) = unwanted {
            resource_log!("Destroy raw ScratchBuffer");
            unsafe { self.device.raw().destroy_buffer(raw) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn builds_of_each_frame_share_their_scratch_buffers() {
        let mut pool = ScratchPool::<u32>::new();
        let mut made = 0;
        // two builds a frame, given back two frames later, sizes that wander
        let mut flying: Vec<Vec<(u64, u32)>> = Vec::new();
        for frame in 0..2000u64 {
            let mut now = Vec::new();
            for size in [3 * MB + frame % 7 * 40_000, 20 * MB + frame % 11 * 200_000] {
                let (found, old) = pool.take(size);
                assert!(old.is_empty() || frame > 600);
                let got = found.unwrap_or_else(|| {
                    made += 1;
                    (ScratchPool::<u32>::roomy(size), made)
                });
                assert!(got.0 >= size);
                now.push(got);
            }
            flying.push(now);
            if flying.len() > 2 {
                for (size, raw) in flying.remove(0) {
                    assert_eq!(pool.put(size, raw), None);
                }
            }
        }
        assert!(made <= 8, "{made} buffers for 2000 frames");
    }

    #[test]
    fn what_nobody_wants_is_given_up() {
        let mut pool = ScratchPool::<u32>::new();
        assert_eq!(pool.put(300 * MB, 1), Some(1), "too large to keep");
        assert_eq!(pool.put(2 * MB, 2), None);
        assert_eq!(pool.put(64 * MB, 3), None);
        let mut gone = Vec::new();
        for _ in 0..700 {
            let (found, old) = pool.take(MB);
            let (size, raw) = found.unwrap();
            assert_eq!(raw, 2, "the smallest that fits");
            pool.put(size, raw);
            gone.extend(old);
        }
        assert_eq!(gone, [3]);
        assert_eq!(pool.drain().collect::<Vec<_>>(), [2]);
        assert_eq!(ScratchPool::<u32>::roomy(300 * MB + 1), 300 * MB + 1);
        assert_eq!(ScratchPool::<u32>::roomy(127 * MB), 128 * MB);
    }
}
