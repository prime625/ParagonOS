//! Memory-mapped framebuffer display backend.
//!
//! The platform layer is responsible for discovering a framebuffer, mapping its
//! physical range, and ensuring that the memory remains reserved. Once that
//! handoff is complete, this driver validates the geometry and performs
//! volatile writes suitable for a device-visible framebuffer.

use core::ptr::{write_volatile, NonNull};

use crate::graphics::{Color, Framebuffer, PixelFormat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayConfig {
    pub width: usize,
    pub height: usize,
    /// Number of 32-bit pixels between scanlines; may exceed width.
    pub stride: usize,
    pub format: PixelFormat,
}

impl DisplayConfig {
    pub fn required_pixels(self) -> Option<usize> {
        if self.width == 0 || self.height == 0 || self.stride < self.width {
            return None;
        }
        self.stride.checked_mul(self.height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayError {
    NullAddress,
    UnalignedAddress,
    InvalidGeometry,
    IncompatibleSource,
}

pub struct DisplayDevice {
    base: NonNull<u32>,
    config: DisplayConfig,
    pixel_count: usize,
}

impl DisplayDevice {
    /// Attach to a framebuffer that the platform has already mapped and reserved.
    ///
    /// # Safety
    /// `base` must point to at least `config.required_pixels()` writable,
    /// device-visible `u32` pixels for the entire lifetime of this object. The
    /// mapping must remain active and must not be handed to the frame allocator.
    pub unsafe fn attach(base: *mut u32, config: DisplayConfig) -> Result<Self, DisplayError> {
        let base = NonNull::new(base).ok_or(DisplayError::NullAddress)?;
        if (base.as_ptr() as usize) % core::mem::align_of::<u32>() != 0 {
            return Err(DisplayError::UnalignedAddress);
        }
        let pixel_count = config.required_pixels().ok_or(DisplayError::InvalidGeometry)?;
        Ok(Self { base, config, pixel_count })
    }

    pub fn config(&self) -> DisplayConfig { self.config }
    pub fn pixel_count(&self) -> usize { self.pixel_count }

    fn encode(&self, color: Color) -> u32 {
        match self.config.format {
            PixelFormat::Xrgb8888 => ((color.red as u32) << 16)
                | ((color.green as u32) << 8) | color.blue as u32,
            PixelFormat::Xbgr8888 => ((color.blue as u32) << 16)
                | ((color.green as u32) << 8) | color.red as u32,
        }
    }

    pub fn put_pixel(&mut self, x: usize, y: usize, color: Color) -> bool {
        if x >= self.config.width || y >= self.config.height { return false; }
        let Some(index) = y.checked_mul(self.config.stride).and_then(|v| v.checked_add(x)) else {
            return false;
        };
        if index >= self.pixel_count { return false; }
        unsafe { write_volatile(self.base.as_ptr().add(index), self.encode(color)); }
        true
    }

    pub fn clear(&mut self, color: Color) {
        let value = self.encode(color);
        for y in 0..self.config.height {
            let row = y * self.config.stride;
            for x in 0..self.config.width {
                unsafe { write_volatile(self.base.as_ptr().add(row + x), value); }
            }
        }
    }

    /// Copy a completed software framebuffer to the display using volatile stores.
    pub fn present(&mut self, source: &Framebuffer<'_>) -> Result<(), DisplayError> {
        if source.width() != self.config.width
            || source.height() != self.config.height
            || source.format() != self.config.format
        {
            return Err(DisplayError::IncompatibleSource);
        }
        for y in 0..self.config.height {
            for x in 0..self.config.width {
                let index = y * self.config.stride + x;
                let value = source.encoded_pixel_at(x, y)
                    .ok_or(DisplayError::IncompatibleSource)?;
                unsafe { write_volatile(self.base.as_ptr().add(index), value); }
            }
        }
        Ok(())
    }
}

/// Exercise the display backend against ordinary test memory. This validates
/// geometry, volatile pixel writes, scanline padding, and software presentation.
pub fn self_test() -> bool {
    let config = DisplayConfig {
        width: 3, height: 2, stride: 4, format: PixelFormat::Xrgb8888,
    };
    let mut front = [0xA5A5_A5A5u32; 8];
    let mut display = match unsafe { DisplayDevice::attach(front.as_mut_ptr(), config) } {
        Ok(device) => device,
        Err(_) => return false,
    };
    if display.pixel_count() != 8 || !display.put_pixel(1, 0, Color::RED)
        || display.put_pixel(3, 0, Color::WHITE) {
        return false;
    }

    let mut back = [0u32; 8];
    let mut source = match Framebuffer::new(&mut back, 3, 2, 4, PixelFormat::Xrgb8888) {
        Some(fb) => fb,
        None => return false,
    };
    source.clear(Color::BLUE);
    source.put_pixel(2, 1, Color::GREEN);
    if display.present(&source).is_err() { return false; }
    if front[0] != 0x0000_00FF || front[2] != 0x0000_00FF
        || front[6] != 0x0000_FF00 || front[3] != 0xA5A5_A5A5
        || front[7] != 0xA5A5_A5A5 {
        return false;
    }

    DisplayConfig { width: 0, ..config }.required_pixels().is_none()
        && DisplayConfig { width: 3, height: 2, stride: 2, format: config.format }
            .required_pixels().is_none()
        && DisplayConfig { width: usize::MAX, height: 2, stride: usize::MAX, format: config.format }
            .required_pixels().is_none()
}
