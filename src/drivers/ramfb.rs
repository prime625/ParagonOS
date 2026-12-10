//! QEMU `ramfb` display discovery and initialization for the AArch64 `virt` board.
//!
//! The firmware configuration MMIO range is discovered from the boot-time FDT.
//! The framebuffer itself is statically reserved in kernel BSS, so the physical
//! allocator cannot recycle its pages. QEMU updates its display when the guest
//! writes the `etc/ramfb` firmware-configuration item through fw_cfg DMA.

use core::ptr::{read_volatile, write_volatile};

use crate::drivers::display::{DisplayConfig, DisplayDevice};
use crate::graphics::{Color, Framebuffer, PixelFormat};

const FDT_MAGIC: u32 = 0xd00d_feed;
const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_NOP: u32 = 4;
const FDT_END: u32 = 9;
const FW_CFG_FILE_DIR: u16 = 0x0019;
const FW_CFG_DMA_SELECT: u32 = 1 << 3;
const FW_CFG_DMA_READ: u32 = 1 << 1;
const FW_CFG_DMA_WRITE: u32 = 1 << 4;
const WIDTH: usize = 640;
const HEIGHT: usize = 480;
const STRIDE: usize = WIDTH * 4;
const PIXELS: usize = WIDTH * HEIGHT;
const FOURCC_XRGB8888: u32 = 0x3432_5258; // DRM_FORMAT_XRGB8888 ('X','R','2','4')
const DMA_TIMEOUT: usize = 1_000_000;

#[repr(C, align(16))]
struct DmaAccess {
    control: u32,
    length: u32,
    address: u64,
}

static mut DMA_ACCESS: DmaAccess = DmaAccess { control: 0, length: 0, address: 0 };
static mut FW_CFG_DIRECTORY: [u8; 16 * 1024] = [0; 16 * 1024];
static mut RAMFB_CONFIG: [u8; 28] = [0; 28];
// These buffers are part of the kernel image/BSS and therefore reserved before
// the frame allocator starts handing out memory.
static mut FRONT_BUFFER: [u32; PIXELS] = [0; PIXELS];
static mut BACK_BUFFER: [u32; PIXELS] = [0; PIXELS];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RamfbError {
    InvalidFdt,
    FwCfgNotFound,
    DmaUnavailable,
    RamfbFileNotFound,
    DmaFailed,
    InvalidFramebuffer,
}

fn be32(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
}
fn align4(value: usize) -> Option<usize> { value.checked_add(3).map(|v| v & !3) }

/// Locate `qemu,fw-cfg-mmio` in the QEMU-provided FDT and return its MMIO base.
///
/// FDT property order is not significant: QEMU's node may place `reg` before
/// `compatible`. Keep both values until END_NODE instead of assuming a fixed
/// ordering. The root bus cell counts describe the `reg` tuple on QEMU virt.
fn discover_fw_cfg(fdt: usize) -> Result<usize, RamfbError> {
    unsafe {
        let header = core::slice::from_raw_parts(fdt as *const u8, 40);
        if be32(&header[0..4]) != Some(FDT_MAGIC) {
            return Err(RamfbError::InvalidFdt);
        }
        let total = be32(&header[4..8]).ok_or(RamfbError::InvalidFdt)? as usize;
        let struct_off = be32(&header[8..12]).ok_or(RamfbError::InvalidFdt)? as usize;
        let strings_off = be32(&header[12..16]).ok_or(RamfbError::InvalidFdt)? as usize;
        let strings_size = be32(&header[32..36]).ok_or(RamfbError::InvalidFdt)? as usize;
        let struct_size = be32(&header[36..40]).ok_or(RamfbError::InvalidFdt)? as usize;
        if total < 40 || total > 2 * 1024 * 1024
            || struct_off.checked_add(struct_size).filter(|v| *v <= total).is_none()
            || strings_off.checked_add(strings_size).filter(|v| *v <= total).is_none()
        {
            return Err(RamfbError::InvalidFdt);
        }

        let structure = core::slice::from_raw_parts((fdt + struct_off) as *const u8, struct_size);
        let strings = core::slice::from_raw_parts((fdt + strings_off) as *const u8, strings_size);
        let mut pos = 0usize;
        let mut depth = 0usize;
        let mut address_cells = 2usize;
        let mut size_cells = 2usize;
        let mut node_match = false;
        let mut node_reg: Option<usize> = None;

        while pos.checked_add(4).filter(|v| *v <= structure.len()).is_some() {
            let token = be32(&structure[pos..pos + 4]).ok_or(RamfbError::InvalidFdt)?;
            pos += 4;
            match token {
                FDT_BEGIN_NODE => {
                    let tail = structure.get(pos..).ok_or(RamfbError::InvalidFdt)?;
                    let name_len = tail.iter().position(|b| *b == 0).ok_or(RamfbError::InvalidFdt)?;
                    pos = align4(pos.checked_add(name_len + 1).ok_or(RamfbError::InvalidFdt)?)
                        .ok_or(RamfbError::InvalidFdt)?;
                    depth += 1;
                    if depth > 32 { return Err(RamfbError::InvalidFdt); }
                    node_match = false;
                    node_reg = None;
                }
                FDT_END_NODE => {
                    if node_match {
                        if let Some(address) = node_reg {
                            return Ok(address);
                        }
                    }
                    depth = depth.saturating_sub(1);
                    node_match = false;
                    node_reg = None;
                }
                FDT_PROP => {
                    let len = be32(structure.get(pos..).ok_or(RamfbError::InvalidFdt)?)
                        .ok_or(RamfbError::InvalidFdt)? as usize;
                    let nameoff = be32(structure.get(pos + 4..).ok_or(RamfbError::InvalidFdt)?)
                        .ok_or(RamfbError::InvalidFdt)? as usize;
                    pos += 8;
                    let value_end = pos.checked_add(len).ok_or(RamfbError::InvalidFdt)?;
                    let value = structure.get(pos..value_end).ok_or(RamfbError::InvalidFdt)?;
                    let name_tail = strings.get(nameoff..).ok_or(RamfbError::InvalidFdt)?;
                    let name_len = name_tail.iter().position(|b| *b == 0).ok_or(RamfbError::InvalidFdt)?;
                    let name = &name_tail[..name_len];

                    if depth == 1 && name == b"#address-cells" && len == 4 {
                        address_cells = be32(value).ok_or(RamfbError::InvalidFdt)? as usize;
                    } else if depth == 1 && name == b"#size-cells" && len == 4 {
                        size_cells = be32(value).ok_or(RamfbError::InvalidFdt)? as usize;
                    } else if depth == 2 && name == b"compatible" {
                        node_match = value.split(|byte| *byte == 0)
                            .any(|entry| entry == b"qemu,fw-cfg-mmio");
                    } else if depth == 2 && name == b"reg" {
                        let cells = address_cells.checked_add(size_cells)
                            .ok_or(RamfbError::InvalidFdt)?;
                        if address_cells == 0 || address_cells > 2 || cells > 4 || len < cells * 4 {
                            return Err(RamfbError::InvalidFdt);
                        }
                        let mut address = 0u64;
                        for i in 0..address_cells {
                            address = (address << 32)
                                | be32(&value[i * 4..i * 4 + 4])
                                    .ok_or(RamfbError::InvalidFdt)? as u64;
                        }
                        node_reg = Some(usize::try_from(address).map_err(|_| RamfbError::InvalidFdt)?);
                    }
                    pos = align4(value_end).ok_or(RamfbError::InvalidFdt)?;
                }
                FDT_NOP => {}
                FDT_END => break,
                _ => return Err(RamfbError::InvalidFdt),
            }
            if pos > structure.len() { return Err(RamfbError::InvalidFdt); }
        }
    }
    Err(RamfbError::FwCfgNotFound)
}

unsafe fn dma_transfer(base: usize, selector: u16, read: bool, buffer: *const u8, len: usize) -> Result<(), RamfbError> {
    if len > u32::MAX as usize { return Err(RamfbError::DmaFailed); }
    let descriptor = core::ptr::addr_of_mut!(DMA_ACCESS);
    write_volatile(core::ptr::addr_of_mut!((*descriptor).control), ((selector as u32) << 16 | FW_CFG_DMA_SELECT | if read { FW_CFG_DMA_READ } else { FW_CFG_DMA_WRITE }).to_be());
    write_volatile(core::ptr::addr_of_mut!((*descriptor).length), (len as u32).to_be());
    write_volatile(core::ptr::addr_of_mut!((*descriptor).address), (buffer as u64).to_be());
    core::arch::asm!("dmb oshst", options(nostack, preserves_flags));
    write_volatile((base + 16) as *mut u64, (descriptor as u64).to_be());
    core::arch::asm!("dmb osh", options(nostack, preserves_flags));
    for _ in 0..DMA_TIMEOUT {
        let status = u32::from_be(read_volatile(core::ptr::addr_of!((*descriptor).control)));
        if status == 0 { return Ok(()); }
        if status & 1 != 0 { return Err(RamfbError::DmaFailed); }
        core::hint::spin_loop();
    }
    Err(RamfbError::DmaFailed)
}

unsafe fn find_ramfb_selector(base: usize) -> Result<u16, RamfbError> {
    let directory = core::ptr::addr_of_mut!(FW_CFG_DIRECTORY) as *mut u8;
    dma_transfer(base, FW_CFG_FILE_DIR, true, directory, 4)?;
    let count = be32(core::slice::from_raw_parts(directory, 4))
        .ok_or(RamfbError::DmaFailed)? as usize;
    if count > (16 * 1024 - 4) / 64 { return Err(RamfbError::DmaFailed); }
    let directory_len = 4 + count * 64;
    dma_transfer(base, FW_CFG_FILE_DIR, true, directory, directory_len)?;
    let bytes = core::slice::from_raw_parts(directory, directory_len);
    for index in 0..count {
        let entry = &bytes[4 + index * 64..4 + (index + 1) * 64];
        if entry[8..].starts_with(b"etc/ramfb\0") {
            return Ok(u16::from_be_bytes([entry[4], entry[5]]));
        }
    }
    Err(RamfbError::RamfbFileNotFound)
}

fn draw_desktop(pixels: &mut [u32]) -> bool {
    let mut fb = match Framebuffer::new(pixels, WIDTH, HEIGHT, WIDTH, PixelFormat::Xrgb8888) {
        Some(fb) => fb,
        None => return false,
    };
    crate::graphics::desktop::render_default(&mut fb)
}

/// Re-render the current desktop scene and present it to the configured ramfb.
/// This is called by the polling input loop after a user interaction.
pub fn present_desktop(
    desktop: &crate::graphics::desktop::Desktop,
    cursor_x: usize,
    cursor_y: usize,
) -> bool {
    unsafe {
        let back = core::ptr::addr_of_mut!(BACK_BUFFER) as *mut u32;
        let front = core::ptr::addr_of_mut!(FRONT_BUFFER) as *mut u32;
        {
            let back_slice = core::slice::from_raw_parts_mut(back, PIXELS);
            let mut framebuffer = match Framebuffer::new(back_slice, WIDTH, HEIGHT, WIDTH, PixelFormat::Xrgb8888) {
                Some(value) => value,
                None => return false,
            };
            if !desktop.render_with_cursor(&mut framebuffer, cursor_x, cursor_y) { return false; }
        }
        let source = match Framebuffer::new(
            core::slice::from_raw_parts_mut(back, PIXELS), WIDTH, HEIGHT, WIDTH, PixelFormat::Xrgb8888,
        ) {
            Some(value) => value,
            None => return false,
        };
        let mut display = match DisplayDevice::attach(front, DisplayConfig {
            width: WIDTH, height: HEIGHT, stride: WIDTH, format: PixelFormat::Xrgb8888,
        }) {
            Ok(value) => value,
            Err(_) => return false,
        };
        if display.present(&source).is_err() { return false; }
        core::arch::asm!("dsb osh", options(nostack, preserves_flags));
        true
    }
}

/// Discover fw_cfg from the QEMU `virt` FDT, configure ramfb, and present the initial desktop.
pub fn initialize(fdt_address: usize) -> Result<(), RamfbError> {
    if fdt_address == 0 { return Err(RamfbError::InvalidFdt); }
    let base = discover_fw_cfg(fdt_address)?;
    if base == 0 || base & 7 != 0 { return Err(RamfbError::FwCfgNotFound); }
    unsafe {
        // The DMA address register returns the QEMU CFG signature when idle.
        if read_volatile((base + 16) as *const u64) != 0x5145_4d55_2043_4647u64.to_be() {
            return Err(RamfbError::DmaUnavailable);
        }
        let selector = find_ramfb_selector(base)?;
        let front = core::ptr::addr_of_mut!(FRONT_BUFFER) as *mut u32;
        let back = core::ptr::addr_of_mut!(BACK_BUFFER) as *mut u32;
        if !draw_desktop(core::slice::from_raw_parts_mut(back, PIXELS)) {
            return Err(RamfbError::InvalidFramebuffer);
        }
        let config = core::ptr::addr_of_mut!(RAMFB_CONFIG) as *mut u8;
        let mut ramfb_config = [0u8; 28];
        ramfb_config[0..8].copy_from_slice(&(front as u64).to_be_bytes());
        ramfb_config[8..12].copy_from_slice(&FOURCC_XRGB8888.to_be_bytes());
        ramfb_config[12..16].copy_from_slice(&0u32.to_be_bytes());
        ramfb_config[16..20].copy_from_slice(&(WIDTH as u32).to_be_bytes());
        ramfb_config[20..24].copy_from_slice(&(HEIGHT as u32).to_be_bytes());
        ramfb_config[24..28].copy_from_slice(&(STRIDE as u32).to_be_bytes());
        core::ptr::copy_nonoverlapping(ramfb_config.as_ptr(), config, ramfb_config.len());
        dma_transfer(base, selector, false, config, ramfb_config.len())?;
        let mut display = DisplayDevice::attach(front, DisplayConfig {
            width: WIDTH, height: HEIGHT, stride: WIDTH, format: PixelFormat::Xrgb8888,
        }).map_err(|_| RamfbError::InvalidFramebuffer)?;
        let source = Framebuffer::new(core::slice::from_raw_parts_mut(back, PIXELS), WIDTH, HEIGHT, WIDTH, PixelFormat::Xrgb8888)
            .ok_or(RamfbError::InvalidFramebuffer)?;
        display.present(&source).map_err(|_| RamfbError::InvalidFramebuffer)?;
        core::arch::asm!("dsb osh", options(nostack, preserves_flags));
    }
    Ok(())
}
