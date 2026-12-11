//! Reusable, allocation-free native UI primitives for the ParagonOS visual system.
//! These are opaque software-rendered components; true alpha compositing and blur
//! are intentionally not implied by the glass-inspired palette.
use super::{Color, Framebuffer};
use super::text::{draw_text, TextStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Insets { pub left: usize, pub top: usize, pub right: usize, pub bottom: usize }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelStyle {
    pub fill: Color,
    pub border: Color,
    pub accent: Color,
    pub radius: usize,
    pub border_width: usize,
}

impl PanelStyle {
    pub const fn new(fill: Color, border: Color, accent: Color, radius: usize) -> Self {
        Self { fill, border, accent, radius, border_width: 1 }
    }
}

pub struct Panel;
impl Panel {
    pub fn draw(fb: &mut Framebuffer<'_>, x: usize, y: usize, width: usize, height: usize, style: PanelStyle) {
        if width == 0 || height == 0 { return; }
        fb.fill_round_rect(x, y, width, height, style.radius, style.fill);
        let b = style.border_width.min(width.min(height) / 2);
        for i in 0..b {
            let w = width.saturating_sub(i * 2);
            let h = height.saturating_sub(i * 2);
            if w < 2 || h < 2 { break; }
            fb.draw_line((x+i) as isize, (y+i) as isize, (x+i+w-1) as isize, (y+i) as isize, style.border);
            fb.draw_line((x+i) as isize, (y+i+h-1) as isize, (x+i+w-1) as isize, (y+i+h-1) as isize, style.border);
            fb.draw_line((x+i) as isize, (y+i) as isize, (x+i) as isize, (y+i+h-1) as isize, style.border);
            fb.draw_line((x+i+w-1) as isize, (y+i) as isize, (x+i+w-1) as isize, (y+i+h-1) as isize, style.border);
        }
        if style.accent.red != 0 || style.accent.green != 0 || style.accent.blue != 0 {
            fb.fill_round_rect(x.saturating_add(3), y.saturating_add(3), width.saturating_sub(6).min(3), height.saturating_sub(6), 1, style.accent);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonStyle { pub normal: Color, pub hovered: Color, pub border: Color, pub radius: usize }

pub struct Button;
impl Button {
    pub fn draw(fb: &mut Framebuffer<'_>, x: usize, y: usize, width: usize, height: usize, style: ButtonStyle, hovered: bool) {
        if width == 0 || height == 0 { return; }
        fb.fill_round_rect(x, y, width, height, style.radius, if hovered { style.hovered } else { style.normal });
        if width > 2 && height > 2 {
            fb.draw_line(x as isize + 1, y as isize + 1, x as isize + width as isize - 2, y as isize + 1, style.border);
        }
    }
}

pub struct AppCard;
impl AppCard {
    pub fn draw(fb: &mut Framebuffer<'_>, x: usize, y: usize, width: usize, height: usize,
        icon: Color, label: &str, text: Color, hovered: bool) {
        if width < 12 || height < 12 { return; }
        let base = Color { red: 34, green: 43, blue: 78 };
        let active = Color { red: 55, green: 66, blue: 112 };
        Panel::draw(fb, x, y, width, height, PanelStyle {
            fill: if hovered { active } else { base },
            border: if hovered { icon } else { Color { red: 74, green: 86, blue: 126 } },
            accent: Color::BLACK, radius: 7, border_width: 1,
        });
        let icon_size = 24usize.min(height.saturating_sub(12)).min(width.saturating_sub(18));
        let ix = x.saturating_add(9);
        let iy = y.saturating_add(height.saturating_sub(icon_size) / 2);
        fb.fill_round_rect(ix, iy, icon_size, icon_size, 6.min(icon_size / 2), icon);
        let tx = ix.saturating_add(icon_size).saturating_add(10);
        let ty = y.saturating_add(height.saturating_sub(7) / 2);
        let _ = draw_text(fb, tx, ty, label, TextStyle::new(text));
    }
}

pub struct IconContainer;
impl IconContainer {
    pub fn draw(fb: &mut Framebuffer<'_>, x: usize, y: usize, size: usize, color: Color, radius: usize, highlighted: bool) {
        if size == 0 { return; }
        let fill = if highlighted { Color { red: color.red.saturating_add(18), green: color.green.saturating_add(18), blue: color.blue.saturating_add(18) } } else { color };
        fb.fill_round_rect(x, y, size, size, radius.min(size / 2), fill);
        if size > 3 {
            let edge = Color { red: 220, green: 230, blue: 255 };
            fb.draw_line(x as isize + 2, y as isize + 1, x as isize + size as isize - 3, y as isize + 1, edge);
        }
    }
}

/// Exercises reusable panel, button, card and icon drawing on a padded target.
pub fn self_test() -> bool {
    // Use a padded 48-pixel view so every component, including the icon,
    // is drawn inside the visible area while scanline padding stays guarded.
    const WIDTH: usize = 48;
    const HEIGHT: usize = 32;
    const STRIDE: usize = 56;
    const GUARD: u32 = 0xA5A5_A5A5;
    let mut pixels = [GUARD; STRIDE * HEIGHT];
    {
        let Some(mut fb) = Framebuffer::new(&mut pixels, WIDTH, HEIGHT, STRIDE, super::PixelFormat::Xrgb8888) else { return false; };
        fb.clear(Color::BLACK);
        Panel::draw(&mut fb, 1, 1, 14, 12, PanelStyle::new(
            Color { red: 20, green: 30, blue: 50 }, Color::WHITE, Color::BLACK, 3));
        Button::draw(&mut fb, 17, 1, 13, 10, ButtonStyle {
            normal: Color { red: 40, green: 70, blue: 110 }, hovered: Color::BLUE, border: Color::WHITE, radius: 3,
        }, true);
        AppCard::draw(&mut fb, 1, 16, 29, 14, Color { red: 180, green: 40, blue: 150 }, "APP", Color::WHITE, true);
        IconContainer::draw(&mut fb, 35, 2, 6, Color::GREEN, 2, false);
    }
    let padding_intact = (0..HEIGHT).all(|row| {
        pixels[row * STRIDE + WIDTH..(row + 1) * STRIDE]
            .iter().all(|pixel| *pixel == GUARD)
    });
    let panel_drawn = pixels[5 * STRIDE + 5] != 0;
    let button_drawn = pixels[6 * STRIDE + 22] == 0x0000_00FF;
    let card_drawn = pixels[20 * STRIDE + 5] != 0;
    let icon_drawn = pixels[5 * STRIDE + 38] == 0x0000_FF00;
    padding_intact && panel_drawn && button_drawn && card_drawn && icon_drawn
}
