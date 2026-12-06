//! Early AArch64 memory support for QEMU virt.
//!
//! This bootstrap translation map is for:
//! - QEMU `virt`, 512 MiB RAM at 0x40000000
//! - PL011 UART at 0x09000000
//! - AArch64 EL1, 4 KiB granule, 39-bit TTBR0 virtual addresses
//!
//! It is deliberately small and is not yet a general virtual-memory manager.

use core::ptr::{addr_of_mut, write_volatile};
use core::sync::atomic::{AtomicUsize, Ordering};

pub const FRAME_SIZE: usize = 4096;
const BLOCK_SIZE: usize = 2 * 1024 * 1024;
const ENTRIES: usize = 512;

#[repr(C, align(4096))]
struct PageTable([u64; ENTRIES]);

// T0SZ=25 selects a 39-bit VA range. With a 4 KiB granule, translation
// starts at level 1 (not level 0), so TTBR0_EL1 must point directly to L1.
static mut L1_TABLE: PageTable = PageTable([0; ENTRIES]);
static mut L2_LOW_TABLE: PageTable = PageTable([0; ENTRIES]);
static mut L2_RAM_TABLE: PageTable = PageTable([0; ENTRIES]);

static NEXT_FRAME: AtomicUsize = AtomicUsize::new(0);
static MEMORY_END: AtomicUsize = AtomicUsize::new(0);

pub fn init(kernel_end: usize, memory_end: usize) {
    let start = (kernel_end + FRAME_SIZE - 1) & !(FRAME_SIZE - 1);
    MEMORY_END.store(memory_end & !(FRAME_SIZE - 1), Ordering::SeqCst);
    NEXT_FRAME.store(start, Ordering::SeqCst);
}

/// Allocate one 4 KiB physical frame. This bootstrap allocator does not free.
pub fn allocate_frame() -> Option<usize> {
    let end = MEMORY_END.load(Ordering::SeqCst);

    loop {
        let current = NEXT_FRAME.load(Ordering::SeqCst);
        let next = current.checked_add(FRAME_SIZE)?;

        if next > end {
            return None;
        }

        if NEXT_FRAME.compare_exchange_weak(
            current,
            next,
            Ordering::SeqCst,
            Ordering::Relaxed,
        ).is_ok() {
            return Some(current);
        }
    }
}

#[inline]
fn table_descriptor(address: usize) -> u64 {
    (address as u64 & 0x0000_FFFF_FFFF_F000) | 0b11
}

#[inline]
fn normal_block_descriptor(address: usize) -> u64 {
    (address as u64 & 0x0000_FFFF_FFE0_0000)
        | 0b01          // Valid level-2 block descriptor.
        | (0b11 << 8)   // Inner-shareable.
        | (1 << 10)     // Access flag.
        | (1 << 54)     // UXN.
        // AttrIdx 0: Normal write-back memory (MAIR_EL1[7:0] = 0xFF).
}

#[inline]
fn device_block_descriptor(address: usize) -> u64 {
    (address as u64 & 0x0000_FFFF_FFE0_0000)
        | 0b01          // Valid level-2 block descriptor.
        | (1 << 2)      // AttrIdx 1: Device-nGnRnE.
        | (0b10 << 8)   // Outer-shareable.
        | (1 << 10)     // Access flag.
        | (1 << 54)     // UXN.
}

/// Build the fixed identity map used during early QEMU boot.
pub unsafe fn init_identity_map() {
    let l1 = addr_of_mut!(L1_TABLE.0) as *mut u64;
    let l2_low = addr_of_mut!(L2_LOW_TABLE.0) as *mut u64;
    let l2_ram = addr_of_mut!(L2_RAM_TABLE.0) as *mut u64;

    // 39-bit VA + 4 KiB granule starts at L1:
    // L1[0] covers 0x00000000..0x3FFFFFFF.
    // L1[1] covers 0x40000000..0x7FFFFFFF.
    write_volatile(l1, table_descriptor(l2_low as usize));
    write_volatile(l1.add(1), table_descriptor(l2_ram as usize));

    // UART 0x09000000 is L1[0], L2 index 72 (2 MiB blocks).
    let uart_l2_index = 0x0900_0000usize / BLOCK_SIZE;
    write_volatile(
        l2_low.add(uart_l2_index),
        device_block_descriptor(uart_l2_index * BLOCK_SIZE),
    );

    // Map 512 MiB RAM from 0x40000000 as 256 level-2 blocks.
    for index in 0..256 {
        let address = 0x4000_0000usize + index * BLOCK_SIZE;
        write_volatile(l2_ram.add(index), normal_block_descriptor(address));
    }
}

/// Enable EL1 stage-1 translation using the identity map above.
pub unsafe fn enable_mmu_el1() {
    // TTBR0 points to L1 because T0SZ=25 (39-bit VA), 4 KiB granule.
    let root = addr_of_mut!(L1_TABLE.0) as u64;

    // AttrIdx 0 = Normal WB; AttrIdx 1 = Device-nGnRnE.
    // MAIR stores AttrIdx 0 in bits 7:0 and AttrIdx 1 in bits 15:8.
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
