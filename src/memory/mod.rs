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

pub mod heap;

use core::hint::spin_loop;
use core::ptr::{addr_of_mut, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub const FRAME_SIZE: usize = 4096;

pub const RAM_BASE: usize = 0x4000_0000;
pub const RAM_END: usize = 0x6000_0000; // Exclusive: 512 MiB total.
/// QEMU CI loads the generated board FDT into the final 1 MiB of RAM.
/// Keep this window permanently outside the physical frame allocator.
pub const BOOT_FDT_BASE: usize = 0x5ff0_0000;
const ALLOCATABLE_FRAME_COUNT: usize = (BOOT_FDT_BASE - RAM_BASE) / FRAME_SIZE;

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

// 0.0.9 protection experiment: replace the final 2 MiB RAM block with a
// level-3 table. Only two 4 KiB pages are mapped in this otherwise-unused
// virtual window, allowing us to validate page-level AP/XN descriptors
// without disturbing the kernel's active code, stacks, or data.
static mut PROTECTION_L3_TABLE: PageTable = PageTable([0; ENTRIES]);

/// Independent TTBR0 table sets for the first two process address spaces.
/// L1 and L2 tables are private; leaf physical mappings are cloned initially.
#[repr(C, align(4096))]
struct AddressSpaceTables {
    l1: PageTable,
    l2_low: PageTable,
    l2_ram: PageTable,
    // Private 2 MiB user window at PROCESS_USER_VA for this address space.
    user_l3: PageTable,
}
static mut PROCESS_A_TABLES: AddressSpaceTables = AddressSpaceTables {
    l1: PageTable([0; ENTRIES]),
    l2_low: PageTable([0; ENTRIES]),
    l2_ram: PageTable([0; ENTRIES]),
    user_l3: PageTable([0; ENTRIES]),
};
static mut PROCESS_B_TABLES: AddressSpaceTables = AddressSpaceTables {
    l1: PageTable([0; ENTRIES]),
    l2_low: PageTable([0; ENTRIES]),
    l2_ram: PageTable([0; ENTRIES]),
    user_l3: PageTable([0; ENTRIES]),
};
static mut PROCESS_C_TABLES: AddressSpaceTables = AddressSpaceTables {
    l1: PageTable([0; ENTRIES]),
    l2_low: PageTable([0; ENTRIES]),
    l2_ram: PageTable([0; ENTRIES]),
    user_l3: PageTable([0; ENTRIES]),
};
static mut PROCESS_C_INITIALIZED: bool = false;

static mut PROCESS_D_TABLES: AddressSpaceTables = AddressSpaceTables {
    l1: PageTable([0; ENTRIES]), l2_low: PageTable([0; ENTRIES]),
    l2_ram: PageTable([0; ENTRIES]), user_l3: PageTable([0; ENTRIES]),
};
static mut PROCESS_E_TABLES: AddressSpaceTables = AddressSpaceTables {
    l1: PageTable([0; ENTRIES]), l2_low: PageTable([0; ENTRIES]),
    l2_ram: PageTable([0; ENTRIES]), user_l3: PageTable([0; ENTRIES]),
};
static mut PROCESS_F_TABLES: AddressSpaceTables = AddressSpaceTables {
    l1: PageTable([0; ENTRIES]), l2_low: PageTable([0; ENTRIES]),
    l2_ram: PageTable([0; ENTRIES]), user_l3: PageTable([0; ENTRIES]),
};
static mut PROCESS_G_TABLES: AddressSpaceTables = AddressSpaceTables {
    l1: PageTable([0; ENTRIES]), l2_low: PageTable([0; ENTRIES]),
    l2_ram: PageTable([0; ENTRIES]), user_l3: PageTable([0; ENTRIES]),
};
static mut PROCESS_H_TABLES: AddressSpaceTables = AddressSpaceTables {
    l1: PageTable([0; ENTRIES]), l2_low: PageTable([0; ENTRIES]),
    l2_ram: PageTable([0; ENTRIES]), user_l3: PageTable([0; ENTRIES]),
};
static mut PROCESS_DYNAMIC_INITIALIZED: [bool; 5] = [false; 5];


pub const PROTECTION_USER_VA: usize = 0x5FE0_0000;
pub const PROTECTION_KERNEL_VA: usize = 0x5FE0_1000;
/// Private user mapping window shared by virtual address, not physical backing.
/// Each process address space has its own L3 table for this 2 MiB region.
pub const PROCESS_USER_VA: usize = 0x1000_0000;
pub const PROCESS_USER_WINDOW_SIZE: usize = 2 * 1024 * 1024;
const PROCESS_USER_L2_INDEX: usize = PROCESS_USER_VA / BLOCK_SIZE;
const PROTECTION_BLOCK_INDEX: usize = 255;

// One bit per physical frame: 1 = reserved/allocated, 0 = available.
static mut FRAME_BITMAP: [u64; BITMAP_WORDS] = [u64::MAX; BITMAP_WORDS];
static BITMAP_LOCK: AtomicBool = AtomicBool::new(false);
static ALLOCATOR_READY: AtomicBool = AtomicBool::new(false);
static RESERVED_FRAME_COUNT: AtomicUsize = AtomicUsize::new(FRAME_COUNT);
static FIRST_FREE_FRAME_INDEX: AtomicUsize = AtomicUsize::new(FRAME_COUNT);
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
    if kernel_end < RAM_BASE || kernel_end > BOOT_FDT_BASE {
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

        // Release only frames beyond the kernel image and below the reserved
        // boot-FDT window. The bitmap starts fully reserved, so the final 1 MiB
        // remains unavailable even though it is part of installed RAM.
        for frame_index in first_free_index..ALLOCATABLE_FRAME_COUNT {
            let word_index = frame_index / 64;
            let bit_index = frame_index % 64;
            let word = core::ptr::read_volatile(bitmap.add(word_index));
            write_volatile(bitmap.add(word_index), word & !(1u64 << bit_index));
        }
    }

    let free_count = ALLOCATABLE_FRAME_COUNT.saturating_sub(first_free_index);
    FIRST_FREE_FRAME_INDEX.store(first_free_index, Ordering::Release);
    RESERVED_FRAME_COUNT.store(FRAME_COUNT - free_count, Ordering::Release);
    FREE_FRAME_COUNT.store(free_count, Ordering::Release);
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

    if address < RAM_BASE || address >= BOOT_FDT_BASE {
        return Err(FrameError::OutOfRange);
    }

    let frame_index = (address - RAM_BASE) / FRAME_SIZE;
    if frame_index < FIRST_FREE_FRAME_INDEX.load(Ordering::Acquire) {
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

/// Build an AArch64 level-3 page descriptor for normal cacheable RAM.
///
/// AP[1:0] = 01: EL1 and EL0 read/write.
/// AP[1:0] = 00: EL1 read/write, EL0 no access.
/// PXN and UXN are both set because these are data pages.
#[inline]
fn normal_page_descriptor(address: usize, user_accessible: bool) -> u64 {
    let ap = if user_accessible { 0b01u64 } else { 0b00u64 };
    (address as u64 & 0x0000_FFFF_FFFF_F000)
        | 0b11                         // Valid, page descriptor.
        | (ap << 6)                    // AP[1:0].
        | (0b11 << 8)                  // Inner-shareable.
        | (1 << 10)                    // Access flag.
        | (1 << 11)                    // Non-global.
        | (1 << 53)                    // PXN: privileged execute-never.
        | (1 << 54)                    // UXN: unprivileged execute-never.
}

/// EL0-readable/writable, non-executable page used for private process data.
#[inline]
fn process_user_data_page_descriptor(address: usize) -> u64 {
    normal_page_descriptor(address, true)
}

unsafe fn process_tables_for_root(root: usize) -> Option<*mut AddressSpaceTables> {
    let a = addr_of_mut!(PROCESS_A_TABLES);
    let b = addr_of_mut!(PROCESS_B_TABLES);
    let c = addr_of_mut!(PROCESS_C_TABLES);
    if addr_of_mut!((*a).l1.0) as usize == root {
        Some(a)
    } else if addr_of_mut!((*b).l1.0) as usize == root {
        Some(b)
    } else if PROCESS_C_INITIALIZED && addr_of_mut!((*c).l1.0) as usize == root {
        Some(c)
    } else {
        let candidates = [
            addr_of_mut!(PROCESS_D_TABLES), addr_of_mut!(PROCESS_E_TABLES),
            addr_of_mut!(PROCESS_F_TABLES), addr_of_mut!(PROCESS_G_TABLES),
            addr_of_mut!(PROCESS_H_TABLES),
        ];
        for index in 0..candidates.len() {
            let candidate = candidates[index];
            if PROCESS_DYNAMIC_INITIALIZED[index]
                && addr_of_mut!((*candidate).l1.0) as usize == root {
                return Some(candidate);
            }
        }
        None
    }
}

/// Map one private EL0 data page into a fixed process address space.
/// This milestone deliberately supports a bounded 2 MiB user window; a general
/// virtual-memory area manager and dynamic page-table allocation come later.
pub unsafe fn map_process_user_page(root: usize, virtual_address: usize, frame: usize) -> bool {
    if virtual_address < PROCESS_USER_VA
        || virtual_address >= PROCESS_USER_VA + PROCESS_USER_WINDOW_SIZE
        || virtual_address % FRAME_SIZE != 0
        || frame % FRAME_SIZE != 0
        || frame < RAM_BASE
        || frame >= RAM_END
    {
        return false;
    }

    let tables = match process_tables_for_root(root) {
        Some(tables) => tables,
        None => return false,
    };
    let l3 = addr_of_mut!((*tables).user_l3.0) as *mut u64;
    let page_index = (virtual_address - PROCESS_USER_VA) / FRAME_SIZE;
    write_volatile(l3.add(page_index), process_user_data_page_descriptor(frame));
    core::arch::asm!(
        "dsb ishst",
        "tlbi vmalle1",
        "dsb ish",
        "isb",
        options(nostack, preserves_flags)
    );
    true
}

/// Install an ELF PT_LOAD page with temporary EL1/EL0 read-write access.
/// The loader must populate the frame before applying final ELF permissions:
/// an EL0 read-only descriptor is also read-only to EL1, so writing into a
/// PF_W-clear executable segment would otherwise raise a permission fault.
pub unsafe fn map_process_elf_page(
    root: usize, virtual_address: usize, frame: usize, _writable: bool, _executable: bool,
) -> bool {
    if virtual_address < PROCESS_USER_VA
        || virtual_address >= PROCESS_USER_VA + PROCESS_USER_WINDOW_SIZE
        || virtual_address % FRAME_SIZE != 0
        || frame % FRAME_SIZE != 0 || frame < RAM_BASE || frame >= RAM_END { return false; }
    let tables = match process_tables_for_root(root) { Some(t) => t, None => return false };
    let l3 = addr_of_mut!((*tables).user_l3.0) as *mut u64;
    let index = (virtual_address - PROCESS_USER_VA) / FRAME_SIZE;
    // AP=01: EL1 and EL0 can write while the loader initializes the page.
    let descriptor = (frame as u64 & 0x0000_FFFF_FFFF_F000)
        | 0b11 | (0b01u64 << 6) | (0b11 << 8) | (1 << 10) | (1 << 11) | (1 << 53) | (1 << 54);
    write_volatile(l3.add(index), descriptor);
    core::arch::asm!("dsb ishst", "tlbi vmalle1", "dsb ish", "isb", options(nostack, preserves_flags));
    true
}

/// Apply final ELF segment permissions after the loader has copied file data
/// and zeroed BSS. AP=01 grants EL0 read/write; AP=11 makes the page read-only.
pub unsafe fn finalize_process_elf_page(
    root: usize, virtual_address: usize, writable: bool, executable: bool,
) -> bool {
    if virtual_address < PROCESS_USER_VA
        || virtual_address >= PROCESS_USER_VA + PROCESS_USER_WINDOW_SIZE
        || virtual_address % FRAME_SIZE != 0 { return false; }
    let tables = match process_tables_for_root(root) { Some(t) => t, None => return false };
    let l3 = addr_of_mut!((*tables).user_l3.0) as *mut u64;
    let index = (virtual_address - PROCESS_USER_VA) / FRAME_SIZE;
    let slot = l3.add(index);
    let mut descriptor = core::ptr::read_volatile(slot);
    if descriptor & 0b11 != 0b11 { return false; }
    descriptor &= !(0b11u64 << 6);
    descriptor |= (if writable { 0b01u64 } else { 0b11u64 }) << 6;
    descriptor |= 1 << 53; // PXN: kernel never executes user pages.
    if executable { descriptor &= !(1u64 << 54); } else { descriptor |= 1u64 << 54; }
    write_volatile(slot, descriptor);
    core::arch::asm!("dsb ishst", "tlbi vmalle1", "dsb ish", "isb", options(nostack, preserves_flags));
    true
}

/// Verify the access permissions installed for an ELF page.
pub unsafe fn process_elf_page_permissions_valid(
    root: usize, virtual_address: usize, writable: bool, executable: bool,
) -> bool {
    if virtual_address < PROCESS_USER_VA || virtual_address >= PROCESS_USER_VA + PROCESS_USER_WINDOW_SIZE
        || virtual_address % FRAME_SIZE != 0 { return false; }
    let tables = match process_tables_for_root(root) { Some(t) => t, None => return false };
    let l3 = addr_of_mut!((*tables).user_l3.0) as *const u64;
    let d = core::ptr::read_volatile(l3.add((virtual_address-PROCESS_USER_VA)/FRAME_SIZE));
    let ap = (d >> 6) & 0b11;
    let pxn = (d >> 53) & 1;
    let uxn = (d >> 54) & 1;
    (d & 0b11) == 0b11 && ap == if writable { 0b01 } else { 0b11 }
        && pxn == 1 && uxn == if executable { 0 } else { 1 }
}

/// Validate a byte range in a process's private user window before the kernel
/// dereferences it during a system call. Every covered 4 KiB page must be
/// present and accessible from EL0. If `write_to_user` is true, pages must
/// additionally be EL0-writable. The caller must still bound the requested
/// length to a small syscall-specific maximum.
pub unsafe fn process_user_range_valid(
    root: usize, virtual_address: usize, length: usize, write_to_user: bool,
) -> bool {
    if length == 0 { return true; }
    let end = match virtual_address.checked_add(length) { Some(v) => v, None => return false };
    let window_end = PROCESS_USER_VA + PROCESS_USER_WINDOW_SIZE;
    if virtual_address < PROCESS_USER_VA || end > window_end || end <= virtual_address {
        return false;
    }
    let tables = match process_tables_for_root(root) { Some(t) => t, None => return false };
    let l3 = addr_of_mut!((*tables).user_l3.0) as *const u64;
    let first = (virtual_address - PROCESS_USER_VA) / FRAME_SIZE;
    let last = (end - 1 - PROCESS_USER_VA) / FRAME_SIZE;
    for index in first..=last {
        let descriptor = core::ptr::read_volatile(l3.add(index));
        if descriptor & 0b11 != 0b11 { return false; }
        let ap = (descriptor >> 6) & 0b11;
        // AP=00 denies EL0; AP=01 permits EL0 read/write; AP=11 permits read-only.
        if ap == 0 || (write_to_user && ap != 0b01) { return false; }
    }
    true
}

/// Verify the private user mapping's physical frame and EL0 data permissions.
pub unsafe fn process_user_mapping_valid(
    root: usize,
    virtual_address: usize,
    expected_frame: usize,
) -> bool {
    if virtual_address < PROCESS_USER_VA
        || virtual_address >= PROCESS_USER_VA + PROCESS_USER_WINDOW_SIZE
        || virtual_address % FRAME_SIZE != 0
    {
        return false;
    }
    let tables = match process_tables_for_root(root) {
        Some(tables) => tables,
        None => return false,
    };
    let l3 = addr_of_mut!((*tables).user_l3.0) as *const u64;
    let page_index = (virtual_address - PROCESS_USER_VA) / FRAME_SIZE;
    let descriptor = core::ptr::read_volatile(l3.add(page_index));
    let address_mask = 0x0000_FFFF_FFFF_F000u64;
    let ap_mask = 0b11u64 << 6;
    let xn_mask = (1u64 << 53) | (1u64 << 54);
    (descriptor & 0b11) == 0b11
        && (descriptor & address_mask) == expected_frame as u64
        && (descriptor & ap_mask) == (0b01u64 << 6)
        && (descriptor & xn_mask) == xn_mask
}

/// The identity-mapped kernel RAM block must remain inaccessible to EL0.
pub unsafe fn process_kernel_mapping_el0_denied(root: usize) -> bool {
    let tables = match process_tables_for_root(root) {
        Some(tables) => tables,
        None => return false,
    };
    let l2_ram = addr_of_mut!((*tables).l2_ram.0) as *const u64;
    let descriptor = core::ptr::read_volatile(l2_ram);
    let ap_mask = 0b11u64 << 6;
    (descriptor & 0b11) == 0b01 && (descriptor & ap_mask) == 0
}

/// Replace the final 2 MiB identity-mapped RAM block with a page table and
/// install one EL0-accessible data page plus one kernel-only data page.
///
/// This is a mapping/permission foundation test, not yet a separate process
/// address space. The rest of the kernel still uses its original identity map.
pub unsafe fn install_protection_test_mappings(
    user_frame: usize,
    kernel_frame: usize,
) -> bool {
    if user_frame % FRAME_SIZE != 0 || kernel_frame % FRAME_SIZE != 0 {
        return false;
    }
    if user_frame < RAM_BASE || user_frame >= RAM_END
        || kernel_frame < RAM_BASE || kernel_frame >= RAM_END
        || user_frame == kernel_frame
    {
        return false;
    }

    let l3 = addr_of_mut!(PROTECTION_L3_TABLE.0) as *mut u64;
    for index in 0..ENTRIES {
        write_volatile(l3.add(index), 0);
    }

    // VA 0x5FE00000: EL0/EL1 RW, never executable.
    write_volatile(l3, normal_page_descriptor(user_frame, true));
    // VA 0x5FE01000: EL1-only RW, EL0 inaccessible, never executable.
    write_volatile(l3.add(1), normal_page_descriptor(kernel_frame, false));

    let l2_ram = addr_of_mut!(L2_RAM_TABLE.0) as *mut u64;
    write_volatile(
        l2_ram.add(PROTECTION_BLOCK_INDEX),
        table_descriptor(addr_of_mut!(PROTECTION_L3_TABLE.0) as usize),
    );

    core::arch::asm!(
        "dsb ishst",
        "tlbi vmalle1",
        "dsb ish",
        "isb",
        options(nostack, preserves_flags)
    );
    true
}

/// Verify the two test mappings and their architectural permission fields.
pub unsafe fn protection_test_mappings_valid(
    user_frame: usize,
    kernel_frame: usize,
) -> bool {
    let l3 = addr_of_mut!(PROTECTION_L3_TABLE.0) as *mut u64;
    let user = core::ptr::read_volatile(l3);
    let kernel = core::ptr::read_volatile(l3.add(1));

    let address_mask = 0x0000_FFFF_FFFF_F000u64;
    let ap_mask = 0b11u64 << 6;
    let xn_mask = (1u64 << 53) | (1u64 << 54);

    (user & address_mask) == user_frame as u64
        && (kernel & address_mask) == kernel_frame as u64
        && (user & 0b11) == 0b11
        && (kernel & 0b11) == 0b11
        && (user & ap_mask) == (0b01u64 << 6)
        && (kernel & ap_mask) == 0
        && (user & xn_mask) == xn_mask
        && (kernel & xn_mask) == xn_mask
}

/// Clone bootstrap mappings into a private L1/L2 table set.
unsafe fn clone_bootstrap_tables(target: *mut AddressSpaceTables) -> usize {
    let target_ref = &mut *target;
    let source_l1 = addr_of_mut!(L1_TABLE.0) as *const u64;
    let source_low = addr_of_mut!(L2_LOW_TABLE.0) as *const u64;
    let source_ram = addr_of_mut!(L2_RAM_TABLE.0) as *const u64;

    for i in 0..ENTRIES {
        target_ref.l2_low.0[i] = core::ptr::read_volatile(source_low.add(i));
        target_ref.l2_ram.0[i] = core::ptr::read_volatile(source_ram.add(i));
        target_ref.user_l3.0[i] = 0;
    }
    // Replace an unused low-memory 2 MiB slot with this process's private L3.
    target_ref.l2_low.0[PROCESS_USER_L2_INDEX] =
        table_descriptor(addr_of_mut!(target_ref.user_l3.0) as usize);
    target_ref.l1.0[0] = table_descriptor(addr_of_mut!(target_ref.l2_low.0) as usize);
    target_ref.l1.0[1] = table_descriptor(addr_of_mut!(target_ref.l2_ram.0) as usize);

    for i in 2..ENTRIES {
        target_ref.l1.0[i] = core::ptr::read_volatile(source_l1.add(i));
    }
    addr_of_mut!(target_ref.l1.0) as usize
}

/// Create two distinct roots with shared supervisor mappings and private user L3s.
pub unsafe fn init_process_address_spaces() -> Option<(usize, usize)> {
    let a = clone_bootstrap_tables(addr_of_mut!(PROCESS_A_TABLES));
    let b = clone_bootstrap_tables(addr_of_mut!(PROCESS_B_TABLES));
    if a == 0 || b == 0 || a == b || a % FRAME_SIZE != 0 || b % FRAME_SIZE != 0 {
        None
    } else {
        Some((a, b))
    }
}

/// Create one additional fixed process address space for the first scheduler-
/// managed EL0 workload. Its user L3 is private, while supervisor mappings are
/// cloned from the bootstrap root just like process A and process B.
pub unsafe fn create_additional_process_address_space() -> Option<usize> {
    if PROCESS_C_INITIALIZED { return None; }
    let root = clone_bootstrap_tables(addr_of_mut!(PROCESS_C_TABLES));
    let a = addr_of_mut!(PROCESS_A_TABLES.l1.0) as usize;
    let b = addr_of_mut!(PROCESS_B_TABLES.l1.0) as usize;
    if root == 0 || root == a || root == b || root % FRAME_SIZE != 0 {
        return None;
    }
    PROCESS_C_INITIALIZED = true;
    Some(root)
}

/// Allocate one of five additional bounded process address spaces (D-H).
/// Each slot has private L1/L2 tables and a private 2 MiB EL0 mapping window.
/// This is a fixed-capacity pool, not an unbounded virtual-memory manager.
pub unsafe fn create_process_address_space() -> Option<usize> {
    let candidates = [
        addr_of_mut!(PROCESS_D_TABLES), addr_of_mut!(PROCESS_E_TABLES),
        addr_of_mut!(PROCESS_F_TABLES), addr_of_mut!(PROCESS_G_TABLES),
        addr_of_mut!(PROCESS_H_TABLES),
    ];
    for index in 0..candidates.len() {
        if !PROCESS_DYNAMIC_INITIALIZED[index] {
            let root = clone_bootstrap_tables(candidates[index]);
            if root == 0 || root % FRAME_SIZE != 0 { return None; }
            PROCESS_DYNAMIC_INITIALIZED[index] = true;
            return Some(root);
        }
    }
    None
}


/// Release a dynamically allocated process address space (D-H).
///
/// Every valid user L3 mapping owns one physical frame. The frames are returned
/// to the allocator, the leaf table is cleared, and the fixed table slot becomes
/// available for a future process. Bootstrap roots A-C are intentionally not
/// releasable through this API.
pub unsafe fn release_process_address_space(root: usize) -> bool {
    if root == 0 || root % FRAME_SIZE != 0 || current_address_space_root() == root {
        return false;
    }
    let candidates = [
        addr_of_mut!(PROCESS_D_TABLES), addr_of_mut!(PROCESS_E_TABLES),
        addr_of_mut!(PROCESS_F_TABLES), addr_of_mut!(PROCESS_G_TABLES),
        addr_of_mut!(PROCESS_H_TABLES),
    ];
    for index in 0..candidates.len() {
        let tables = candidates[index];
        if PROCESS_DYNAMIC_INITIALIZED[index]
            && addr_of_mut!((*tables).l1.0) as usize == root
        {
            let l3 = addr_of_mut!((*tables).user_l3.0) as *mut u64;
            let mut all_freed = true;
            for page in 0..ENTRIES {
                let descriptor = core::ptr::read_volatile(l3.add(page));
                if descriptor & 0b11 == 0b11 {
                    let frame = (descriptor & 0x0000_FFFF_FFFF_F000) as usize;
                    if free_frame(frame).is_err() {
                        all_freed = false;
                    } else {
                        write_volatile(l3.add(page), 0);
                    }
                }
            }
            if !all_freed {
                return false;
            }
            PROCESS_DYNAMIC_INITIALIZED[index] = false;
            core::arch::asm!("dsb ishst", "tlbi vmalle1", "dsb ish", "isb", options(nostack, preserves_flags));
            return true;
        }
    }
    false
}

/// Exercise dynamic address-space allocation, owned-page reclamation and reuse.
pub unsafe fn dynamic_address_space_reclaim_self_test() -> bool {
    let before = free_frame_count();
    let root = match create_process_address_space() { Some(root) => root, None => return false };
    let frame = match allocate_frame() { Some(frame) => frame, None => {
        let _ = release_process_address_space(root);
        return false;
    }};
    if !map_process_user_page(root, PROCESS_USER_VA, frame) {
        let _ = free_frame(frame);
        let _ = release_process_address_space(root);
        return false;
    }
    if !release_process_address_space(root) || free_frame_count() != before {
        return false;
    }
    let reused = create_process_address_space();
    match reused {
        Some(next) => {
            let ok = next == root;
            let released = release_process_address_space(next);
            ok && released
        }
        None => false,
    }
}

/// Switch TTBR0_EL1 to a valid aligned root and invalidate cached translations.
pub unsafe fn switch_address_space(root: usize) -> bool {
    if root == 0 || root % FRAME_SIZE != 0 {
        return false;
    }
    core::arch::asm!(
        "dsb ishst",
        "msr TTBR0_EL1, {root}",
        "isb",
        "tlbi vmalle1",
        "dsb ish",
        "isb",
        root = in(reg) root as u64,
        options(nostack, preserves_flags)
    );
    true
}

/// Return the bootstrap kernel page-table root.
pub unsafe fn bootstrap_address_space_root() -> usize {
    addr_of_mut!(L1_TABLE.0) as usize
}

/// Read the currently installed TTBR0_EL1 root.
pub fn current_address_space_root() -> usize {
    let root: u64;
    unsafe {
        core::arch::asm!("mrs {0}, TTBR0_EL1", out(reg) root, options(nomem, nostack, preserves_flags));
    }
    (root as usize) & 0x0000_FFFF_FFFF_F000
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

    // QEMU virt exposes VirtIO-MMIO transports in the 0x0A000000 region.
    // The block driver is first exercised under the bootstrap address space,
    // then again from EL0 filesystem syscalls while a process TTBR0 is active.
    // Process roots clone this low-memory map, so this Device mapping must be
    // present here or a syscall that notifies the VirtIO queue faults at
    // 0x0A00xxxx with a level-2 translation fault.
    let virtio_l2_index = 0x0A00_0000usize / BLOCK_SIZE;
    write_volatile(
        l2_low.add(virtio_l2_index),
        device_block_descriptor(virtio_l2_index * BLOCK_SIZE),
    );

    // Map RAM as 2 MiB blocks, except the final block. That final block
    // receives a level-3 table for the 0.0.9 page-permission experiment.
    for index in 0..256 {
        let address = RAM_BASE + index * BLOCK_SIZE;
        if index == PROTECTION_BLOCK_INDEX {
            let l3 = addr_of_mut!(PROTECTION_L3_TABLE.0) as usize;
            write_volatile(l2_ram.add(index), table_descriptor(l3));
        } else {
            write_volatile(l2_ram.add(index), normal_block_descriptor(address));
        }
    }

    // The final 2 MiB block is split into 4 KiB pages for the protection
    // experiment. Its first two entries are intentionally left unmapped until
    // install_protection_test_mappings() installs the test pages. The QEMU
    // boot FDT occupies the upper 1 MiB of this block, so map entries 256..511
    // as privileged normal RAM before enabling the MMU. This makes the FDT
    // readable at BOOT_FDT_BASE without exposing it to the frame allocator.
    let protection_l3 = addr_of_mut!(PROTECTION_L3_TABLE.0) as *mut u64;
    let fdt_block_base = RAM_BASE + PROTECTION_BLOCK_INDEX * BLOCK_SIZE;
    for page_index in 256..ENTRIES {
        let page_address = fdt_block_base + page_index * FRAME_SIZE;
        write_volatile(
            protection_l3.add(page_index),
            normal_page_descriptor(page_address, false),
        );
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
