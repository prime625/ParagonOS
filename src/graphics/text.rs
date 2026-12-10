//! Clipped bitmap text renderer layered over the software framebuffer.
use super::{Color, Framebuffer};
use super::font::{glyph, GLYPH_HEIGHT, GLYPH_WIDTH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextStyle {
    pub foreground: Color,
    pub background: Option<Color>,
    pub scale: usize,
    /// Horizontal distance between glyphs, in output pixels.
    pub spacing: usize,
}

impl TextStyle {
    pub const fn new(foreground: Color) -> Self {
        Self { foreground, background: None, scale: 1, spacing: 1 }
    }
    pub const fn with_background(mut self, color: Color) -> Self { self.background = Some(color); self }
    pub const fn scaled(mut self, scale: usize) -> Self { self.scale = scale; self }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextMetrics { pub width: usize, pub height: usize, pub lines: usize }

pub fn measure(text: &str, style: TextStyle) -> Option<TextMetrics> {
    if style.scale == 0 { return None; }
    let advance = GLYPH_WIDTH.checked_add(style.spacing)?.checked_mul(style.scale)?;
    let line_height = GLYPH_HEIGHT.checked_mul(style.scale)?;
    let mut line_width = 0usize;
    let mut max_width = 0usize;
    let mut lines = 1usize;
    for ch in text.chars() {
        if ch == '\n' { max_width = max_width.max(line_width.saturating_sub(style.spacing * style.scale)); line_width = 0; lines += 1; }
        else { line_width = line_width.checked_add(advance)?; }
    }
    if line_width != 0 { line_width = line_width.saturating_sub(style.spacing * style.scale); }
    max_width = max_width.max(line_width);
    Some(TextMetrics { width: max_width, height: line_height.checked_mul(lines)?, lines })
}

/// Draw text at a top-left origin. Newlines advance vertically; drawing clips naturally.
pub fn draw_text(fb: &mut Framebuffer<'_>, x: usize, y: usize, text: &str, style: TextStyle) -> Option<TextMetrics> {
    let metrics = measure(text, style)?;
    let scale = style.scale;
    let advance = (GLYPH_WIDTH + style.spacing).checked_mul(scale)?;
    let mut pen_x = x;
    let mut pen_y = y;
    for ch in text.chars() {
        if ch == '\n' { pen_x = x; pen_y = pen_y.checked_add(GLYPH_HEIGHT.checked_mul(scale)?)?; continue; }
        let rows = glyph(ch);
        if let Some(bg) = style.background {
            for sy in 0..GLYPH_HEIGHT * scale {
                for sx in 0..GLYPH_WIDTH * scale { let _ = fb.put_pixel(pen_x.saturating_add(sx), pen_y.saturating_add(sy), bg); }
            }
        }
        for (gy, bits) in rows.iter().enumerate() {
            for gx in 0..GLYPH_WIDTH {
                if bits & (1 << (GLYPH_WIDTH - 1 - gx)) != 0 {
                    for dy in 0..scale { for dx in 0..scale {
                        let _ = fb.put_pixel(pen_x.saturating_add(gx * scale + dx), pen_y.saturating_add(gy * scale + dy), style.foreground);
                    }}
                }
            }
        }
        pen_x = pen_x.checked_add(advance)?;
    }
    Some(metrics)
}

pub fn self_test() -> bool {
    let mut pixels = [0u32; 32 * 16];
    let mut fb = match Framebuffer::new(&mut pixels, 32, 16, 32, super::PixelFormat::Xrgb8888) { Some(v) => v, None => return false };
    let style = TextStyle::new(Color::WHITE);
    let m = match draw_text(&mut fb, 0, 0, "A1", style) { Some(v) => v, None => return false };
    if m.width != 11 || m.height != 7 || m.lines != 1 { return false; }
    if measure("A\nB", style).map(|v| (v.width, v.height, v.lines)) != Some((5, 14, 2)) { return false; }
    let scaled = TextStyle::new(Color::GREEN).scaled(2);
    if draw_text(&mut fb, 28, 14, "PARAGON", scaled).is_none() { return false; }
    drop(fb);
    !pixels.iter().all(|p| *p == 0)
}
