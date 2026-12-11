//! ParagonOS visual identity assets and low-cost software rendering.
use super::{Color, Framebuffer};

const BUTTERFLY: &[u8; 8192] = include_bytes!("../../assets/butterfly.rgb565");

/// Draw the supplied ParagonOS butterfly artwork from a compact RGB565 sprite.
/// Black pixels are treated as transparent; nearest-neighbour scaling is used.
pub fn draw_butterfly(fb: &mut Framebuffer<'_>, x: usize, y: usize, size: usize) {
    if size == 0 { return; }
    for dy in 0..size {
        let sy = dy.saturating_mul(64) / size;
        for dx in 0..size {
            let sx = dx.saturating_mul(64) / size;
            let i = (sy * 64 + sx) * 2;
            let packed = u16::from_le_bytes([BUTTERFLY[i], BUTTERFLY[i + 1]]);
            if packed == 0 { continue; }
            let color = Color {
                red: (((packed >> 11) & 0x1f) as u8) * 255 / 31,
                green: (((packed >> 5) & 0x3f) as u8) * 255 / 63,
                blue: ((packed & 0x1f) as u8) * 255 / 31,
            };
            let _ = fb.put_pixel(x.saturating_add(dx), y.saturating_add(dy), color);
        }
    }
}

pub fn self_test() -> bool {
    if BUTTERFLY.len() != 64 * 64 * 2 { return false; }
    let mut pixels = [0u32; 32 * 32];
    let mut fb = match Framebuffer::new(&mut pixels, 32, 32, 32, super::PixelFormat::Xrgb8888) {
        Some(value) => value, None => return false,
    };
    fb.clear(Color::BLACK);
    draw_butterfly(&mut fb, 0, 0, 32);
    drop(fb);
    pixels.iter().any(|pixel| *pixel != 0)
}
