//! Early AArch64 memory support for QEMU virt.
//! Fixed identity map: UART 0x09000000..0x091FFFFF as Device-nGnRnE;
//! RAM 0x40000000..0x5FFFFFFF as Normal cacheable memory.
//! This is not yet a general-purpose virtual memory subsystem.

use core::ptr::{addr_of_mut, write_volatile};
use core::sync::atomic::{AtomicUsize, Ordering};

pub const FRAME_SIZE: usize = 4096;
const BLOCK_SIZE: usize = 2 * 1024 * 1024;
const ENTRIES: usize = 512;

#[repr(C, align(4096))]
struct PageTable([u64; ENTRIES]);

static mut L0_TABLE: PageTable = PageTable([0; ENTRIES]);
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
            current, next, Ordering::SeqCst, Ordering::Relaxed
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
        | 0b01                 // valid block
        | (0b11 << 8)          // inner-shareable
        | (1 << 10)            // access flag
        | (1 << 54)            // UXN
}

#[inline]
fn device_block_descriptor(address: usize) -> u64 {
    (address as u64 & 0x0000_FFFF_FFE0_0000)
        | 0b01                 // valid block
        | (1 << 2)             // AttrIdx 1: Device-nGnRnE
        | (0b10 << 8)          // outer-shareable
        | (1 << 10)            // access flag
        | (1 << 54)            // UXN
}

/// Create a fixed identity map for the QEMU virt memory layout.
pub unsafe fn init_identity_map() {
    let l0 = addr_of_mut!(L0_TABLE.0) as *mut u64;
    let l1 = addr_of_mut!(L1_TABLE.0) as *mut u64;
    let l2_low = addr_of_mut!(L2_LOW_TABLE.0) as *mut u64;
    let l2_ram = addr_of_mut!(L2_RAM_TABLE.0) as *mut u64;

    write_volatile(l0, table_descriptor(l1 as usize));
    write_volatile(l1, table_descriptor(l2_low as usize));
    write_volatile(l1.add(1), table_descriptor(l2_ram as usize));

    // UART's 2 MiB block: 0x09000000 / 0x200000 = index 72.
    let uart_index = 0x0900_0000usize / BLOCK_SIZE;
    write_volatile(
        l2_low.add(uart_index),
        device_block_descriptor(uart_index * BLOCK_SIZE),
    );

    // 512 MiB RAM = 256 x 2 MiB blocks at 0x40000000.
    for index in 0..256 {
        let address = 0x4000_0000usize + index * BLOCK_SIZE;
        write_volatile(l2_ram.add(index), normal_block_descriptor(address));
    }
}

/// Enable EL1 stage-1 translation. Requires EL1, MMU initially off,
/// 4 KiB granule support, and a CPU with 40-bit physical address support.
pub unsafe fn enable_mmu_el1() {
    let root = addr_of_mut!(L0_TABLE.0) as u64;
    // AttrIdx 0 = Normal WB (0xFF); AttrIdx 1 = Device-nGnRnE (0x00).
    let mair: u64 = 0xFF00;
    // T0SZ=25 (39-bit VA), WBWA walks, inner-shareable, TG0=4 KiB, IPS=40-bit.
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
    sctlr |= (1 << 0) | (1 << 2) | (1 << 12); // M, C, I

    core::arch::asm!(
        "msr SCTLR_EL1, {value}",
        "isb",
        value = in(reg) sctlr,
        options(nostack, preserves_flags)
    );
}
