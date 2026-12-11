//! ParagonOS 2.1 living wallpaper compositor.
//!
//! Integer-only, allocation-free ambient motion layered over the selected
//! wallpaper. Effects are independently configurable and identity-tinted.

use super::{Color, Framebuffer};

// Keep the 64x48 test framebuffer out of the 16 KiB boot stack. This test runs
// during early kernel startup, before the normal desktop task context exists.
static mut TEST_PIXELS: [u32; 64 * 48] = [0; 64 * 48];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallpaperEffects {
    pub aurora: bool,
    pub particles: bool,
    pub ambient_glow: bool,
}

impl WallpaperEffects {
    pub const fn all_enabled() -> Self {
        Self { aurora: true, particles: true, ambient_glow: true }
    }
    pub const fn disabled() -> Self {
        Self { aurora: false, particles: false, ambient_glow: false }
    }
}

pub struct LivingWallpaper {
    phase_ms: u32,
    effects: WallpaperEffects,
}

impl LivingWallpaper {
    pub const fn new() -> Self {
        Self { phase_ms: 0, effects: WallpaperEffects::all_enabled() }
    }
    pub const fn effects(&self) -> WallpaperEffects { self.effects }
    pub fn set_effects(&mut self, effects: WallpaperEffects) { self.effects = effects; }
    pub const fn phase_ms(&self) -> u32 { self.phase_ms }

    /// Advance a bounded animation clock; large scheduler delays cannot overflow it.
    pub fn advance(&mut self, delta_ms: u32) -> bool {
        if delta_ms == 0 || !(self.effects.aurora || self.effects.particles || self.effects.ambient_glow) {
            return false;
        }
        self.phase_ms = self.phase_ms.wrapping_add(delta_ms) % 60_000;
        true
    }

    pub fn render(&self, fb: &mut Framebuffer<'_>, identity: Color) {
        if !(self.effects.aurora || self.effects.particles || self.effects.ambient_glow) { return; }
        let width = fb.width();
        let height = fb.height();
        if width < 8 || height < 8 { return; }
        let phase = (self.phase_ms / 24) as usize;

        if self.effects.ambient_glow {
            let pulse = triangle(phase / 3, 32) as u16;
            let color = Color {
                red: mix(identity.red, 18, 8 + pulse / 8),
                green: mix(identity.green, 28, 8 + pulse / 8),
                blue: mix(identity.blue, 48, 8 + pulse / 8),
            };
            let y = height.saturating_mul(3) / 5;
            for x in (0..width).step_by(3) {
                let _ = fb.put_pixel(x, y, color);
            }
        }

        if self.effects.aurora {
            for band in 0..3usize {
                let mut previous: Option<(isize, isize)> = None;
                let step = (width / 48).max(1);
                for x in (0..width).step_by(step) {
                    let wave = triangle((x / 3 + phase + band * 17) % 64, 32) as isize - 16;
                    let base_y = height.saturating_mul(42 + band * 9) / 100;
                    let y = (base_y as isize + wave * (height / 110).max(1) as isize)
                        .clamp(0, height.saturating_sub(1) as isize);
                    let point = (x as isize, y);
                    if let Some((px, py)) = previous {
                        let tint = Color {
                            red: mix(identity.red, [48, 94, 148][band], 3),
                            green: mix(identity.green, [224, 112, 190][band], 3),
                            blue: mix(identity.blue, [190, 235, 232][band], 3),
                        };
                        fb.draw_line(px, py, point.0, point.1, tint);
                        if band == 1 && height > 80 {
                            fb.draw_line(px, py + 1, point.0, point.1 + 1, dim(tint));
                        }
                    }
                    previous = Some(point);
                }
            }
        }

        if self.effects.particles {
            // Deterministic pseudo-random-looking drift; no RNG, heap, or float math.
            for index in 0..18usize {
                let seed = index * 97 + phase * (index % 3 + 1) * 3;
                let x = (seed.wrapping_mul(37) + index * 19) % width;
                let y = (height + index * 29 - (phase * (index % 2 + 1) % height)) % height;
                let brightness = 70 + ((index * 13 + phase / 2) % 100) as u8;
                let color = Color {
                    red: mix(identity.red, 170, 2).min(brightness),
                    green: mix(identity.green, 205, 2).min(brightness),
                    blue: mix(identity.blue, 255, 2).min(brightness),
                };
                let _ = fb.put_pixel(x, y, color);
                if index % 4 == 0 && x + 1 < width { let _ = fb.put_pixel(x + 1, y, dim(color)); }
            }
        }
    }
}

const fn triangle(value: usize, period: usize) -> usize {
    let p = value % period;
    if p < period / 2 { p * 2 } else { (period - p) * 2 }
}
fn mix(a: u8, b: u8, weight: u16) -> u8 {
    ((a as u16 * (8 - weight.min(8)) + b as u16 * weight.min(8)) / 8) as u8
}
fn dim(color: Color) -> Color {
    Color { red: color.red / 2, green: color.green / 2, blue: color.blue / 2 }
}

pub fn self_test() -> bool {
    let mut effect = LivingWallpaper::new();
    if effect.phase_ms() != 0 || !effect.advance(125) || effect.phase_ms() != 125 { return false; }

    // Use static test storage: two 64x48 u32 arrays (the framebuffer and its
    // previous-state copy) would exceed the kernel's 16 KiB boot stack.
    let pixels = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(TEST_PIXELS) as *mut u32,
            64 * 48,
        )
    };
    {
        let mut fb = match Framebuffer::new(pixels, 64, 48, 64, super::PixelFormat::Xrgb8888) {
            Some(fb) => fb, None => return false,
        };
        fb.clear(Color::BLACK);
        effect.render(&mut fb, Color { red: 60, green: 180, blue: 220 });
    }
    if pixels.iter().all(|pixel| *pixel == 0) { return false; }

    effect.set_effects(WallpaperEffects::disabled());
    let before = pixel_checksum(pixels);
    if effect.advance(100) { return false; }
    {
        let mut fb = match Framebuffer::new(pixels, 64, 48, 64, super::PixelFormat::Xrgb8888) {
            Some(fb) => fb, None => return false,
        };
        effect.render(&mut fb, Color::WHITE);
    }
    pixel_checksum(pixels) == before
}

fn pixel_checksum(pixels: &[u32]) -> u64 {
    pixels.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, pixel| {
        (hash ^ *pixel as u64).wrapping_mul(0x0000_0100_0000_01B3)
    })
}
