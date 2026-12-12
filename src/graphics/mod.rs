//! Small, allocation-free software graphics and text foundation.
//!
//! This module deliberately does not claim to drive a physical display yet.
//! It provides a checked CPU framebuffer abstraction and basic drawing
//! primitives that a display driver can target in a later milestone.

pub mod font;
pub mod text;
pub mod desktop;
pub mod animation;
pub mod file_manager;
pub mod theme;
pub mod identity;
pub mod living_wallpaper;
pub mod preferences;
pub mod branding;
pub mod ui;
pub mod spatial_workspace;
pub mod notifications;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// A 32-bit pixel represented as 0x00RRGGBB.
    Xrgb8888,
    /// A 32-bit pixel represented as 0x00BBGGRR.
    Xbgr8888,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Color {
    pub const BLACK: Self = Self { red: 0, green: 0, blue: 0 };
    pub const WHITE: Self = Self { red: 255, green: 255, blue: 255 };
    pub const RED: Self = Self { red: 255, green: 0, blue: 0 };
    pub const GREEN: Self = Self { red: 0, green: 255, blue: 0 };
    pub const BLUE: Self = Self { red: 0, green: 0, blue: 255 };
}

pub struct Framebuffer<'a> {
    pixels: &'a mut [u32],
    width: usize,
    height: usize,
    stride: usize,
    format: PixelFormat,
}

impl<'a> Framebuffer<'a> {
    /// Construct a framebuffer over caller-owned memory. `stride` is measured
    /// in pixels and may exceed `width` to support padded scanlines.
    pub fn new(
        pixels: &'a mut [u32],
        width: usize,
        height: usize,
        stride: usize,
        format: PixelFormat,
    ) -> Option<Self> {
        if width == 0 || height == 0 || stride < width {
            return None;
        }
        let required = stride.checked_mul(height)?;
        if pixels.len() < required {
            return None;
        }
        Some(Self { pixels, width, height, stride, format })
    }

    pub fn width(&self) -> usize { self.width }
    pub fn height(&self) -> usize { self.height }
    pub fn stride(&self) -> usize { self.stride }
    pub fn format(&self) -> PixelFormat { self.format }

    /// Return the already-encoded pixel value at a visible coordinate.
    /// This is intended for display backends copying a completed render target.
    pub fn encoded_pixel_at(&self, x: usize, y: usize) -> Option<u32> {
        if x >= self.width || y >= self.height { return None; }
        let index = y.checked_mul(self.stride)?.checked_add(x)?;
        self.pixels.get(index).copied()
    }

    fn encode(&self, color: Color) -> u32 {
        match self.format {
            PixelFormat::Xrgb8888 => {
                ((color.red as u32) << 16) | ((color.green as u32) << 8) | color.blue as u32
            }
            PixelFormat::Xbgr8888 => {
                ((color.blue as u32) << 16) | ((color.green as u32) << 8) | color.red as u32
            }
        }
    }

    /// Write one pixel. Returns false when the coordinate is outside the view.
    pub fn put_pixel(&mut self, x: usize, y: usize, color: Color) -> bool {
        if x >= self.width || y >= self.height { return false; }
        let index = match y.checked_mul(self.stride).and_then(|row| row.checked_add(x)) {
            Some(index) if index < self.pixels.len() => index,
            _ => return false,
        };
        self.pixels[index] = self.encode(color);
        true
    }

    pub fn clear(&mut self, color: Color) {
        let value = self.encode(color);
        for y in 0..self.height {
            let start = y * self.stride;
            self.pixels[start..start + self.width].fill(value);
        }
    }

    /// Fill a clipped rectangle. Coordinates and dimensions use pixels.
    pub fn fill_rect(&mut self, x: usize, y: usize, width: usize, height: usize, color: Color) {
        if width == 0 || height == 0 || x >= self.width || y >= self.height { return; }
        let right = x.saturating_add(width).min(self.width);
        let bottom = y.saturating_add(height).min(self.height);
        let value = self.encode(color);
        for row in y..bottom {
            let start = row * self.stride + x;
            self.pixels[start..start + (right - x)].fill(value);
        }
    }

    /// Fill a clipped rounded rectangle using an integer-only corner test.
    /// The radius is clamped so it can never exceed half the smaller dimension.
    pub fn fill_round_rect(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        radius: usize,
        color: Color,
    ) {
        if width == 0 || height == 0 || x >= self.width || y >= self.height { return; }

        let right = x.saturating_add(width).min(self.width);
        let bottom = y.saturating_add(height).min(self.height);
        let radius = radius.min(width.min(height) / 2);
        if radius == 0 {
            self.fill_rect(x, y, width, height, color);
            return;
        }

        let r2 = radius.saturating_mul(radius);
        let value = self.encode(color);
        for py in y..bottom {
            let local_y = py - y;
            let corner_y = if local_y < radius {
                radius - 1 - local_y
            } else if local_y >= height.saturating_sub(radius) {
                local_y - height.saturating_sub(radius)
            } else {
                0
            };

            let row_start = py * self.stride;
            for px in x..right {
                let local_x = px - x;
                let corner_x = if local_x < radius {
                    radius - 1 - local_x
                } else if local_x >= width.saturating_sub(radius) {
                    local_x - width.saturating_sub(radius)
                } else {
                    0
                };

                let in_corner = (local_x < radius || local_x >= width.saturating_sub(radius))
                    && (local_y < radius || local_y >= height.saturating_sub(radius));
                if !in_corner
                    || corner_x.saturating_mul(corner_x)
                        .saturating_add(corner_y.saturating_mul(corner_y)) <= r2
                {
                    let index = row_start + px;
                    if index < self.pixels.len() { self.pixels[index] = value; }
                }
            }
        }
    }

    /// Draw a clipped integer line using Bresenham's algorithm.
    pub fn draw_line(&mut self, x0: isize, y0: isize, x1: isize, y1: isize, color: Color) {
        let (mut x, mut y) = (x0, y0);
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut error = dx + dy;
        loop {
            if x >= 0 && y >= 0 {
                let _ = self.put_pixel(x as usize, y as usize, color);
            }
            if x == x1 && y == y1 { break; }
            let twice = 2 * error;
            if twice >= dy { error += dy; x += sx; }
            if twice <= dx { error += dx; y += sy; }
        }
    }
}

/// Boot-time tests for framebuffer validation, pixel formats, clipping,
/// padded stride handling, and drawing primitives.
pub fn self_test() -> bool {
    let mut storage = [0xDEAD_BEEFu32; 4 * 4];
    {
        let mut fb = match Framebuffer::new(&mut storage, 3, 3, 4, PixelFormat::Xrgb8888) {
            Some(fb) => fb,
            None => return false,
        };
        if fb.width() != 3 || fb.height() != 3 || fb.stride() != 4 { return false; }
        fb.clear(Color::BLACK);
        if !fb.put_pixel(1, 1, Color::RED) || fb.put_pixel(3, 1, Color::WHITE) { return false; }
        fb.fill_rect(2, 2, usize::MAX, usize::MAX, Color::BLUE);
        fb.draw_line(0, 0, 2, 2, Color::GREEN);
    }
    if storage[0] != 0x0000_FF00 || storage[5] != 0x0000_FF00
        || storage[10] != 0x0000_FF00 || storage[3] != 0xDEAD_BEEF
        || storage[7] != 0xDEAD_BEEF || storage[11] != 0xDEAD_BEEF {
        return false;
    }
    let mut pixel = [0u32; 1];
    let mut bgr = match Framebuffer::new(&mut pixel, 1, 1, 1, PixelFormat::Xbgr8888) {
        Some(fb) => fb,
        None => return false,
    };
    if !bgr.put_pixel(0, 0, Color::RED) || pixel[0] != 0x0000_00FF { return false; }
    let mut too_small = [0u32; 3];
    Framebuffer::new(&mut too_small, 2, 2, 2, PixelFormat::Xrgb8888).is_none()
        && Framebuffer::new(&mut too_small, 2, 2, 1, PixelFormat::Xrgb8888).is_none()
}
