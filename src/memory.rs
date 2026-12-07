//! ParagonOS physical frame allocator and early QEMU virt memory map.
//!
//! Supported bootstrap target:
//! - QEMU `virt`, 512 MiB RAM at 0x40000000..0x60000000
//! - PL011 UART at 0x09000000
//! - AArch64 EL1, 4 KiB granule, 39-bit TTBR0 virtual addresses
//!
//! The bitmap allocator manages 4 KiB physical frames. Frames occupied by the
//! kernel image, stack, page tables, and static data are permanently reserved.
//! This is a physical allocator, not yet a heap or general virtual-memory manager.

use core::hint::spin_loop;
use core::ptr::{addr_of_mut, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub const FRAME_SIZE: usize = 4096;

pub const RAM_BASE: usize = 0x4000_0000;
pub const RAM_END: usize = 0x6000_0000; // Exclusive: 512 MiB total.

const BLOCK_SIZE: usize = 2 * 1024 * 1024;
const ENTRIES: usize = 512;
const FRAME_COUNT: usize = (RAM_END - RAM_BASE) / FRAME_SIZE;
const BITMAP_WORDS: usize = FRAME_COUNT / 64;

#[repr(C, align(4096))]
struct PageTable([u64; ENTRIES]);

// T0SZ=25 selects a 39-bit VA range. For a 4 KiB granule, the walk starts
// at level 1, so TTBR0_EL1 points directly to L1_TABLE.
static mut L1_TABLE: PageTable = PageTable([0; ENTRIES]);
static mut L2_LOW_TABLE: PageTable = PageTable([0; ENTRIES]);
static mut L2_RAM_TABLE: PageTable = PageTable([0; ENTRIES]);

// One bit per physical frame: 1 = reserved/allocated, 0 = available.
static mut FRAME_BITMAP: [u64; BITMAP_WORDS] = [u64::MAX; BITMAP_WORDS];
static BITMAP_LOCK: AtomicBool = AtomicBool::new(false);
static ALLOCATOR_READY: AtomicBool = AtomicBool::new(false);
static RESERVED_FRAME_COUNT: AtomicUsize = AtomicUsize::new(FRAME_COUNT);
static FREE_FRAME_COUNT: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    NotInitialized,
    Unaligned,
    OutOfRange,
    Reserved,
    AlreadyFree,
}

fn lock_bitmap() {
    while BITMAP_LOCK
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        spin_loop();
    }
}

fn unlock_bitmap() {
    BITMAP_LOCK.store(false, Ordering::Release);
}

#[inline]
fn align_up(value: usize, alignment: usize) -> Option<usize> {
    value.checked_add(alignment - 1).map(|v| v & !(alignment - 1))
}

/// Initialize the bitmap allocator. `kernel_end` is the linker-provided
/// address immediately after all kernel-owned sections and static objects.
///
/// Returns false if the kernel end is outside the configured QEMU RAM range.
pub fn init(kernel_end: usize) -> bool {
    if kernel_end < RAM_BASE || kernel_end > RAM_END {
        return false;
    }

    let first_free_address = match align_up(kernel_end, FRAME_SIZE) {
        Some(address) => address,
        None => return false,
    };

    let first_free_index = (first_free_address - RAM_BASE) / FRAME_SIZE;
    if first_free_index > FRAME_COUNT {
        return false;
    }

    lock_bitmap();

    unsafe {
        let bitmap = addr_of_mut!(FRAME_BITMAP) as *mut u64;

        // Initially reserve every frame, including memory below the kernel.
        for word_index in 0..BITMAP_WORDS {
            write_volatile(bitmap.add(word_index), u64::MAX);
        }

        // Release only frames wholly beyond the kernel image.
        let first_free_word = first_free_index / 64;
        let first_free_bit = first_free_index % 64;

        if first_free_word < BITMAP_WORDS {
            if first_free_bit == 0 {
                write_volatile(bitmap.add(first_free_word), 0);
            } else {
                let reserved_mask = (1u64 << first_free_bit) - 1;
                write_volatile(bitmap.add(first_free_word), reserved_mask);
            }

            for word_index in (first_free_word + 1)..BITMAP_WORDS {
                write_volatile(bitmap.add(word_index), 0);
            }
        }
    }

    RESERVED_FRAME_COUNT.store(first_free_index, Ordering::Release);
    FREE_FRAME_COUNT.store(FRAME_COUNT - first_free_index, Ordering::Release);
    ALLOCATOR_READY.store(true, Ordering::Release);

    unlock_bitmap();
    true
}

/// Allocate one 4 KiB physical frame. Returns None when unavailable.
pub fn allocate_frame() -> Option<usize> {
    if !ALLOCATOR_READY.load(Ordering::Acquire) {
        return None;
    }

    lock_bitmap();

    let mut result = None;

    unsafe {
        let bitmap = addr_of_mut!(FRAME_BITMAP) as *mut u64;

        for word_index in 0..BITMAP_WORDS {
            let word = core::ptr::read_volatile(bitmap.add(word_index));
            let available = !word;

            if available != 0 {
                let bit_index = available.trailing_zeros() as usize;
                let mask = 1u64 << bit_index;
                write_volatile(bitmap.add(word_index), word | mask);

                let frame_index = word_index * 64 + bit_index;
                result = Some(RAM_BASE + frame_index * FRAME_SIZE);
                FREE_FRAME_COUNT.fetch_sub(1, Ordering::Relaxed);
                break;
            }
        }
    }

    unlock_bitmap();
    result
}

/// Return a previously allocated frame to the allocator.
pub fn free_frame(address: usize) -> Result<(), FrameError> {
    if !ALLOCATOR_READY.load(Ordering::Acquire) {
        return Err(FrameError::NotInitialized);
    }

    if address % FRAME_SIZE != 0 {
        return Err(FrameError::Unaligned);
    }

    if address < RAM_BASE || address >= RAM_END {
        return Err(FrameError::OutOfRange);
    }

    let frame_index = (address - RAM_BASE) / FRAME_SIZE;
    if frame_index < RESERVED_FRAME_COUNT.load(Ordering::Acquire) {
        return Err(FrameError::Reserved);
    }

    let word_index = frame_index / 64;
    let bit_index = frame_index % 64;
    let mask = 1u64 << bit_index;

    lock_bitmap();

    let was_allocated;
    unsafe {
        let bitmap = addr_of_mut!(FRAME_BITMAP) as *mut u64;
        let word = core::ptr::read_volatile(bitmap.add(word_index));

        if (word & mask) == 0 {
            was_allocated = false;
        } else {
            write_volatile(bitmap.add(word_index), word & !mask);
            was_allocated = true;
        }
    }

    if was_allocated {
        FREE_FRAME_COUNT.fetch_add(1, Ordering::Relaxed);
    }

    unlock_bitmap();

    if was_allocated {
        Ok(())
    } else {
        Err(FrameError::AlreadyFree)
    }
}

/// Number of currently available 4 KiB frames.
pub fn free_frame_count() -> usize {
    if !ALLOCATOR_READY.load(Ordering::Acquire) {
        return 0;
    }
    FREE_FRAME_COUNT.load(Ordering::Acquire)
}

/// Number of frames permanently reserved for the kernel at initialization.
pub fn reserved_frame_count() -> usize {
    RESERVED_FRAME_COUNT.load(Ordering::Acquire)
}

#[inline]
fn table_descriptor(address: usize) -> u64 {
    (address as u64 & 0x0000_FFFF_FFFF_F000) | 0b11
}

#[inline]
fn normal_block_descriptor(address: usize) -> u64 {
    (address as u64 & 0x0000_FFFF_FFE0_0000)
        | 0b01
        | (0b11 << 8)
        | (1 << 10)
        // UXN is clear for this EL0 execution experiment. This is not
        // memory isolation: the current identity map exposes RAM to EL0.
        // AttrIdx 0: Normal write-back memory (MAIR_EL1[7:0] = 0xFF).
}

#[inline]
fn device_block_descriptor(address: usize) -> u64 {
    (address as u64 & 0x0000_FFFF_FFE0_0000)
        | 0b01
        | (1 << 2)
        | (0b10 << 8)
        | (1 << 10)
        | (1 << 54)
        // AttrIdx 1: Device-nGnRnE memory.
}

/// Build the fixed identity map used during early QEMU boot.
pub unsafe fn init_identity_map() {
    let l1 = addr_of_mut!(L1_TABLE.0) as *mut u64;
    let l2_low = addr_of_mut!(L2_LOW_TABLE.0) as *mut u64;
    let l2_ram = addr_of_mut!(L2_RAM_TABLE.0) as *mut u64;

    // L1[0] covers 0x00000000..0x3FFFFFFF.
    // L1[1] covers 0x40000000..0x7FFFFFFF.
    write_volatile(l1, table_descriptor(l2_low as usize));
    write_volatile(l1.add(1), table_descriptor(l2_ram as usize));

    // QEMU virt GICv2 distributor/CPU interface occupy the 2 MiB block
    // beginning at 0x08000000. Map it as Device memory before touching GIC MMIO.
    let gic_l2_index = 0x0800_0000usize / BLOCK_SIZE;
    write_volatile(
        l2_low.add(gic_l2_index),
        device_block_descriptor(gic_l2_index * BLOCK_SIZE),
    );

    // PL011 UART 0x09000000 is L1[0], L2 index 72.
    let uart_l2_index = 0x0900_0000usize / BLOCK_SIZE;
    write_volatile(
        l2_low.add(uart_l2_index),
        device_block_descriptor(uart_l2_index * BLOCK_SIZE),
    );

    // Map all 512 MiB RAM as 256 level-2 blocks.
    for index in 0..256 {
        let address = RAM_BASE + index * BLOCK_SIZE;
        write_volatile(l2_ram.add(index), normal_block_descriptor(address));
    }
}

/// Enable EL1 stage-1 translation using the identity map above.
pub unsafe fn enable_mmu_el1() {
    let root = addr_of_mut!(L1_TABLE.0) as u64;

    // AttrIdx 0 = Normal WB; AttrIdx 1 = Device-nGnRnE.
    let mair: u64 = 0x00FF;

    // T0SZ=25 (39-bit VA), inner-shareable WBWA table walks,
    // 4 KiB granule, 40-bit physical address size.
    let tcr: u64 = 25
        | (0b01 << 8)
        | (0b01 << 10)
        | (0b11 << 12)
        | (0b010 << 32);

    core::arch::asm!(
        "dsb sy",
        "msr MAIR_EL1, {mair}",
        "msr TCR_EL1, {tcr}",
        "msr TTBR0_EL1, {root}",
        "dsb ish",
        "tlbi vmalle1",
        "dsb ish",
        "isb",
        mair = in(reg) mair,
        tcr = in(reg) tcr,
        root = in(reg) root,
        options(nostack, preserves_flags)
    );

    let mut sctlr: u64;
    core::arch::asm!(
        "mrs {value}, SCTLR_EL1",
        value = out(reg) sctlr,
        options(nomem, nostack, preserves_flags)
    );

    // Enable MMU (M), data cache (C), and instruction cache (I).
    sctlr |= (1 << 0) | (1 << 2) | (1 << 12);

    core::arch::asm!(
        "msr SCTLR_EL1, {value}",
        "isb",
        value = in(reg) sctlr,
        options(nostack, preserves_flags)
    );
}
