//! Bounded ELF64 little-endian AArch64 ET_EXEC loader for the bootstrap
//! process address spaces. Supports PT_LOAD segments inside the 2 MiB
//! private user window; dynamic linking, relocations, TLS and ET_DYN are not
//! supported yet.

use crate::memory;

const ELF_HEADER_SIZE: usize = 64;
const PROGRAM_HEADER_SIZE: usize = 56;
const MAX_PROGRAM_HEADERS: usize = 16;
const PT_LOAD: u32 = 1;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
const EM_AARCH64: u16 = 183;
const ET_EXEC: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElfError {
    Truncated, BadMagic, UnsupportedFormat, InvalidHeader, TooManyHeaders,
    InvalidSegment, SegmentOutOfRange, OverlappingSegments, NoLoadableSegments,
    InvalidEntry, OutOfMemory, MappingFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadedImage { pub entry: usize, pub segments: usize, pub pages: usize }

fn read_u64(b: &[u8], o: usize) -> Result<u64, ElfError> {
    let s = b.get(o..o+8).ok_or(ElfError::Truncated)?;
    Ok(u64::from_le_bytes([s[0],s[1],s[2],s[3],s[4],s[5],s[6],s[7]]))
}
fn read_u32(b: &[u8], o: usize) -> Result<u32, ElfError> {
    let s = b.get(o..o+4).ok_or(ElfError::Truncated)?;
    Ok(u32::from_le_bytes([s[0],s[1],s[2],s[3]]))
}
fn read_u16(b: &[u8], o: usize) -> Result<u16, ElfError> {
    let s = b.get(o..o+2).ok_or(ElfError::Truncated)?;
    Ok(u16::from_le_bytes([s[0],s[1]]))
}

// Keep early-kernel ELF memory operations scalar. The kernel has not yet
// enabled FP/ASIMD access or implemented SIMD register context switching.
// Volatile byte accesses prevent LLVM from replacing these loops with NEON
// vector loads/stores, which would trap while CPACR_EL1.FPEN is zero.
unsafe fn zero_bytes_scalar(dst: *mut u8, len: usize) {
    for i in 0..len {
        core::ptr::write_volatile(dst.add(i), 0);
    }
}

unsafe fn copy_bytes_scalar(dst: *mut u8, src: *const u8, len: usize) {
    for i in 0..len {
        let byte = core::ptr::read_volatile(src.add(i));
        core::ptr::write_volatile(dst.add(i), byte);
    }
}

fn write_test_bytes(dst: *mut u8, offset: usize, bytes: &[u8]) {
    for (i, byte) in bytes.iter().enumerate() {
        unsafe { core::ptr::write_volatile(dst.add(offset + i), *byte); }
    }
}

#[derive(Clone, Copy)]
struct Segment { offset: usize, vaddr: usize, filesz: usize, memsz: usize, flags: u32 }

/// Validate and load an ELF image into a process's private user mappings.
/// All segment bytes are copied into newly allocated physical frames and the
/// remaining p_memsz bytes are zero-filled. This routine runs at EL1.
pub fn load(root: usize, image: &[u8]) -> Result<LoadedImage, ElfError> {
    if image.len() < ELF_HEADER_SIZE { return Err(ElfError::Truncated); }
    if &image[0..4] != b"\x7fELF" { return Err(ElfError::BadMagic); }
    if image[4] != 2 || image[5] != 1 || image[6] != 1 { return Err(ElfError::UnsupportedFormat); }
    if read_u16(image,16)? != ET_EXEC || read_u16(image,18)? != EM_AARCH64 || read_u32(image,20)? != 1 {
        return Err(ElfError::UnsupportedFormat);
    }
    if read_u16(image,52)? as usize != ELF_HEADER_SIZE || read_u16(image,54)? as usize != PROGRAM_HEADER_SIZE {
        return Err(ElfError::InvalidHeader);
    }
    let entry = usize::try_from(read_u64(image,24)?).map_err(|_| ElfError::InvalidHeader)?;
    let phoff = usize::try_from(read_u64(image,32)?).map_err(|_| ElfError::InvalidHeader)?;
    let phnum = read_u16(image,56)? as usize;
    if phnum == 0 || phnum > MAX_PROGRAM_HEADERS { return Err(ElfError::TooManyHeaders); }
    let table_size = phnum.checked_mul(PROGRAM_HEADER_SIZE).ok_or(ElfError::InvalidHeader)?;
    let table_end = phoff.checked_add(table_size).ok_or(ElfError::InvalidHeader)?;
    if table_end > image.len() { return Err(ElfError::Truncated); }

    let window_start = memory::PROCESS_USER_VA;
    let window_end = window_start + memory::PROCESS_USER_WINDOW_SIZE;
    let mut segments = [Segment { offset:0,vaddr:0,filesz:0,memsz:0,flags:0 }; MAX_PROGRAM_HEADERS];
    let mut count = 0usize;
    let mut entry_executable = false;
    for i in 0..phnum {
        let p = phoff + i * PROGRAM_HEADER_SIZE;
        if read_u32(image,p)? != PT_LOAD { continue; }
        let flags = read_u32(image,p+4)?;
        let offset = usize::try_from(read_u64(image,p+8)?).map_err(|_| ElfError::InvalidSegment)?;
        let vaddr = usize::try_from(read_u64(image,p+16)?).map_err(|_| ElfError::InvalidSegment)?;
        let filesz = usize::try_from(read_u64(image,p+32)?).map_err(|_| ElfError::InvalidSegment)?;
        let memsz = usize::try_from(read_u64(image,p+40)?).map_err(|_| ElfError::InvalidSegment)?;
        let align = read_u64(image,p+48)? as usize;
        if memsz == 0 || filesz > memsz || offset.checked_add(filesz).filter(|e| *e <= image.len()).is_none() || vaddr.checked_add(memsz).is_none() {
            return Err(ElfError::InvalidSegment);
        }
        let end = vaddr + memsz;
        if vaddr < window_start || end > window_end || (align > 1 && (!align.is_power_of_two() || (vaddr % align) != (offset % align))) {
            return Err(ElfError::SegmentOutOfRange);
        }
        if (flags & (PF_W|PF_X)) == (PF_W|PF_X) { return Err(ElfError::InvalidSegment); }
        for old in &segments[..count] {
            let old_start_page = old.vaddr & !(memory::FRAME_SIZE-1);
            let old_end_page = (old.vaddr + old.memsz + memory::FRAME_SIZE-1) & !(memory::FRAME_SIZE-1);
            let new_start_page = vaddr & !(memory::FRAME_SIZE-1);
            let new_end_page = (end + memory::FRAME_SIZE-1) & !(memory::FRAME_SIZE-1);
            if new_start_page < old_end_page && old_start_page < new_end_page {
                return Err(ElfError::OverlappingSegments);
            }
        }
        if (flags & PF_X) != 0 && entry >= vaddr && entry < end { entry_executable = true; }
        segments[count] = Segment { offset,vaddr,filesz,memsz,flags };
        count += 1;
    }
    if count == 0 { return Err(ElfError::NoLoadableSegments); }
    if !entry_executable { return Err(ElfError::InvalidEntry); }

    let mut total_pages = 0usize;
    for seg in &segments[..count] {
        let first = seg.vaddr & !(memory::FRAME_SIZE-1);
        let end = (seg.vaddr + seg.memsz + memory::FRAME_SIZE-1) & !(memory::FRAME_SIZE-1);
        for va in (first..end).step_by(memory::FRAME_SIZE) {
            let frame = memory::allocate_frame().ok_or(ElfError::OutOfMemory)?;
            unsafe {
                if !memory::map_process_elf_page(root, va, frame, (seg.flags & PF_W) != 0, (seg.flags & PF_X) != 0) {
                    let _ = memory::free_frame(frame);
                    return Err(ElfError::MappingFailed);
                }
            }
            total_pages += 1;
        }
    }
    let previous_root = memory::current_address_space_root();
    if !unsafe { memory::switch_address_space(root) } { return Err(ElfError::MappingFailed); }
    for seg in &segments[..count] {
        unsafe {
            let dst = seg.vaddr as *mut u8;
            zero_bytes_scalar(dst, seg.memsz);
            copy_bytes_scalar(dst, image.as_ptr().add(seg.offset), seg.filesz);
        }
        let first = seg.vaddr & !(memory::FRAME_SIZE - 1);
        let end = (seg.vaddr + seg.memsz + memory::FRAME_SIZE - 1) & !(memory::FRAME_SIZE - 1);
        for va in (first..end).step_by(memory::FRAME_SIZE) {
            if !unsafe { memory::finalize_process_elf_page(root, va, (seg.flags & PF_W) != 0, (seg.flags & PF_X) != 0) } {
                unsafe { let _ = memory::switch_address_space(previous_root); }
                return Err(ElfError::MappingFailed);
            }
        }
    }
    unsafe {
        // Ensure newly written instructions are visible to instruction fetch
        // before the image is eventually entered at EL0.
        core::arch::asm!("dsb ish", "ic ialluis", "dsb ish", "isb", options(nostack, preserves_flags));
        let _ = memory::switch_address_space(previous_root);
    }
    Ok(LoadedImage { entry, segments: count, pages: total_pages })
}

/// Pure header rejection smoke tests; no address-space mutation occurs.
pub fn validation_self_test() -> bool {
    let bad = [0u8; ELF_HEADER_SIZE];
    matches!(load(0, &bad), Err(ElfError::BadMagic))
}

/// Build a tiny in-memory AArch64 ELF64 executable and exercise PT_LOAD mapping,
/// file copying, BSS zero-fill, entry validation and restoration of TTBR0.
pub fn loader_self_test(root: usize) -> bool {
    // Avoid `[0; N]` and slice copy helpers here: optimized implementations
    // may use SIMD even when the kernel has not enabled FP/ASIMD access.
    let mut image_storage = core::mem::MaybeUninit::<[u8; 0x1004]>::uninit();
    let image_ptr = image_storage.as_mut_ptr() as *mut u8;
    unsafe { zero_bytes_scalar(image_ptr, 0x1004); }
    write_test_bytes(image_ptr, 0, b"\x7fELF");
    write_test_bytes(image_ptr, 4, &[2, 1, 1]);
    write_test_bytes(image_ptr, 16, &ET_EXEC.to_le_bytes());
    write_test_bytes(image_ptr, 18, &EM_AARCH64.to_le_bytes());
    write_test_bytes(image_ptr, 20, &1u32.to_le_bytes());
    let va = memory::PROCESS_USER_VA + 0x10000;
    write_test_bytes(image_ptr, 24, &(va as u64).to_le_bytes());
    write_test_bytes(image_ptr, 32, &(ELF_HEADER_SIZE as u64).to_le_bytes());
    write_test_bytes(image_ptr, 52, &(ELF_HEADER_SIZE as u16).to_le_bytes());
    write_test_bytes(image_ptr, 54, &(PROGRAM_HEADER_SIZE as u16).to_le_bytes());
    write_test_bytes(image_ptr, 56, &1u16.to_le_bytes());
    let p = ELF_HEADER_SIZE;
    write_test_bytes(image_ptr, p, &PT_LOAD.to_le_bytes());
    write_test_bytes(image_ptr, p+4, &PF_X.to_le_bytes());
    write_test_bytes(image_ptr, p+8, &0x1000u64.to_le_bytes());
    write_test_bytes(image_ptr, p+16, &(va as u64).to_le_bytes());
    write_test_bytes(image_ptr, p+32, &4u64.to_le_bytes());
    write_test_bytes(image_ptr, p+40, &16u64.to_le_bytes());
    write_test_bytes(image_ptr, p+48, &0x1000u64.to_le_bytes());
    write_test_bytes(image_ptr, 0x1000, &[0xC0,0x03,0x5F,0xD6]);
    let image = unsafe { image_storage.assume_init() };
    let loaded = match load(root, &image) { Ok(v) => v, Err(_) => return false };
    if loaded.entry != va || loaded.segments != 1 || loaded.pages != 1
        || !unsafe { memory::process_elf_page_permissions_valid(root, va, false, true) } { return false; }
    let previous = memory::current_address_space_root();
    if !unsafe { memory::switch_address_space(root) } { return false; }
    let valid = unsafe {
        let bytes = va as *const u8;
        let expected = [0xC0u8, 0x03, 0x5F, 0xD6];
        let mut matches = true;
        for i in 0..4 {
            if core::ptr::read_volatile(bytes.add(i)) != expected[i] { matches = false; }
        }
        for i in 4..16 {
            if core::ptr::read_volatile(bytes.add(i)) != 0 { matches = false; }
        }
        matches
    };
    unsafe { let _ = memory::switch_address_space(previous); }
    valid
}
