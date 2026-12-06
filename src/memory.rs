//! Bootstrap physical-frame allocator for QEMU virt (512 MiB).
//!
//! This is deliberately small and monotonic: frames are never returned.
//! It is a bring-up utility, not the final ParagonOS memory manager.

use core::sync::atomic::{AtomicUsize, Ordering};

pub const FRAME_SIZE: usize = 4096;

static NEXT_FRAME: AtomicUsize = AtomicUsize::new(0);
static MEMORY_END: AtomicUsize = AtomicUsize::new(0);

/// Initialize the allocator using the linker-provided kernel end and the
/// exclusive end of QEMU virt's 512 MiB RAM range.
pub fn init(kernel_end: usize, memory_end: usize) {
    let aligned_start = (kernel_end + FRAME_SIZE - 1) & !(FRAME_SIZE - 1);
    MEMORY_END.store(memory_end & !(FRAME_SIZE - 1), Ordering::SeqCst);
    NEXT_FRAME.store(aligned_start, Ordering::SeqCst);
}

/// Allocate one 4 KiB physical frame. Returns its physical address.
pub fn allocate_frame() -> Option<usize> {
    let end = MEMORY_END.load(Ordering::SeqCst);

    loop {
        let current = NEXT_FRAME.load(Ordering::SeqCst);
        let next = current.checked_add(FRAME_SIZE)?;

        if next > end {
            return None;
        }

        if NEXT_FRAME
            .compare_exchange_weak(current, next, Ordering::SeqCst, Ordering::Relaxed)
            .is_ok()
        {
            return Some(current);
        }
    }
}