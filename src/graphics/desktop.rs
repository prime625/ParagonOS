//! First ParagonOS graphical environment.
//!
//! This is an allocation-free software desktop scene and window compositor.
//! Pointer events can be routed through the UI model; a physical mouse/touch
//! driver is intentionally a later platform integration step.

use super::{Color, Framebuffer};
use super::text::{draw_text, TextStyle};

const DESIGN_WIDTH: usize = 640;
const DESIGN_HEIGHT: usize = 480;

// Static test storage avoids consuming most of the 16 KiB boot stack.
static mut TEST_PIXELS: [u32; 64 * 48] = [0; 64 * 48];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Rect {
    pub const fn new(x: usize, y: usize, width: usize, height: usize) -> Self {
        Self { x, y, width, height }
    }

    pub fn contains(self, x: usize, y: usize) -> bool {
        x >= self.x
            && y >= self.y
            && x < self.x.saturating_add(self.width)
            && y < self.y.saturating_add(self.height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerEvent {
    pub x: usize,
    pub y: usize,
    pub pressed: bool,
}

impl PointerEvent {
    pub const fn press(x: usize, y: usize) -> Self {
        Self { x, y, pressed: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AppId {
    Welcome,
    Files,
}

#[derive(Clone, Copy)]
struct Window {
    bounds: Rect,
    title: &'static str,
    app: AppId,
    visible: bool,
    minimized: bool,
}

const EMPTY_WINDOW: Window = Window {
    bounds: Rect::new(0, 0, 0, 0),
    title: "",
    app: AppId::Welcome,
    visible: false,
    minimized: false,
};

/// Fixed-capacity desktop state. No heap allocation is required.
pub struct Desktop {
    windows: [Window; 2],
    active: usize,
}

impl Desktop {
    pub const fn new() -> Self {
        Self {
            windows: [
                Window {
                    bounds: Rect::new(178, 82, 430, 310),
                    title: "WELCOME TO PARAGONOS",
                    app: AppId::Welcome,
                    visible: true,
                    minimized: false,
                },
                EMPTY_WINDOW,
            ],
            active: 0,
        }
    }

    pub fn active_title(&self) -> Option<&'static str> {
        self.windows.get(self.active)
            .filter(|window| window.visible && !window.minimized)
            .map(|window| window.title)
    }

    fn window_visible(&self, app: AppId) -> bool {
        self.windows.iter().any(|window| window.app == app && window.visible && !window.minimized)
    }

    /// Handle desktop keyboard shortcuts. F1 opens Welcome, F2 opens Files,
    /// and Escape closes the active window. Key-up events are ignored.
    pub fn handle_key(&mut self, code: u16, pressed: bool) -> bool {
        if !pressed { return false; }
        match code {
            59 => { self.open_app(AppId::Welcome); true }
            60 => { self.open_app(AppId::Files); true }
            1 => self.close_active(),
            _ => false,
        }
    }

    fn close_active(&mut self) -> bool {
        if self.active >= self.windows.len() { return false; }
        if !self.windows[self.active].visible || self.windows[self.active].minimized {
            return false;
        }
        self.windows[self.active].visible = false;
        self.windows[self.active].minimized = false;
        self.select_fallback();
        true
    }

    /// Route a pointer press to desktop icons, dock items, and window controls.
    /// Returns true when a UI element consumed the event.
    pub fn handle_pointer(&mut self, event: PointerEvent, width: usize, height: usize) -> bool {
        if !event.pressed || width == 0 || height == 0
            || event.x >= width || event.y >= height {
            return false;
        }

        // Launcher tiles. Their design-space coordinates are scaled to the
        // actual framebuffer so hit testing and rendering share one layout.
        if scaled_rect(Rect::new(28, 164, 112, 54), width, height).contains(event.x, event.y) {
            self.open_app(AppId::Files);
            return true;
        }
        if scaled_rect(Rect::new(28, 94, 112, 54), width, height).contains(event.x, event.y) {
            self.open_app(AppId::Welcome);
            return true;
        }

        // Window controls are checked from the front-most window backwards.
        for index in (0..self.windows.len()).rev() {
            let window = self.windows[index];
            if !window.visible || window.minimized { continue; }
            let bounds = scaled_rect(window.bounds, width, height);
            let close = scaled_rect(
                Rect::new(window.bounds.x + window.bounds.width - 25,
                    window.bounds.y + 7, 16, 16), width, height);
            let minimize = scaled_rect(
                Rect::new(window.bounds.x + window.bounds.width - 48,
                    window.bounds.y + 7, 16, 16), width, height);
            if close.contains(event.x, event.y) {
                self.windows[index].visible = false;
                self.windows[index].minimized = false;
                self.select_fallback();
                return true;
            }
            if window.app == AppId::Welcome
                && scaled_rect(Rect::new(window.bounds.x + 22, window.bounds.y + 222, 142, 34), width, height)
                    .contains(event.x, event.y)
            {
                self.open_app(AppId::Files);
                return true;
            }
            if minimize.contains(event.x, event.y) {
                self.windows[index].minimized = true;
                self.select_fallback();
                return true;
            }
            let title_bar = scaled_rect(
                Rect::new(window.bounds.x, window.bounds.y, window.bounds.width, 30),
                width, height);
            if title_bar.contains(event.x, event.y) {
                self.active = index;
                return true;
            }
            if bounds.contains(event.x, event.y) {
                self.active = index;
                return true;
            }
        }

        // Dock shortcuts restore the corresponding application.
        if scaled_rect(Rect::new(270, 438, 44, 34), width, height).contains(event.x, event.y) {
            self.open_app(AppId::Welcome);
            return true;
        }
        if scaled_rect(Rect::new(326, 438, 44, 34), width, height).contains(event.x, event.y) {
            self.open_app(AppId::Files);
            return true;
        }
        false
    }

    fn open_app(&mut self, app: AppId) {
        let index = match app { AppId::Welcome => 0, AppId::Files => 1 };
        if index == 1 && !self.windows[index].visible {
            self.windows[index] = Window {
                bounds: Rect::new(194, 98, 414, 294),
                title: "FILES",
                app,
                visible: true,
                minimized: false,
            };
        } else {
            self.windows[index].visible = true;
            self.windows[index].minimized = false;
        }
        self.active = index;
    }

    fn select_fallback(&mut self) {
        if self.active < self.windows.len()
            && self.windows[self.active].visible
            && !self.windows[self.active].minimized {
            return;
        }
        self.active = self.windows.iter().position(|window| window.visible && !window.minimized)
            .unwrap_or(0);
    }

    /// Render the desktop and a simple high-contrast software pointer.
    pub fn render_with_cursor(&self, fb: &mut Framebuffer<'_>, cursor_x: usize, cursor_y: usize) -> bool {
        if !self.render(fb) { return false; }
        let black = Color { red: 5, green: 9, blue: 16 };
        let white = Color { red: 250, green: 252, blue: 255 };
        // A compact arrow cursor, clipped by the framebuffer primitives.
        fb.fill_rect(cursor_x, cursor_y, 2, 15, black);
        fb.fill_rect(cursor_x + 1, cursor_y + 12, 7, 2, black);
        fb.fill_rect(cursor_x + 2, cursor_y + 10, 4, 2, black);
        fb.fill_rect(cursor_x + 1, cursor_y + 1, 1, 10, white);
        fb.fill_rect(cursor_x + 2, cursor_y + 11, 3, 1, white);
        true
    }

    /// Composite the wallpaper, shell panels, desktop shortcuts and windows.
    pub fn render(&self, fb: &mut Framebuffer<'_>) -> bool {
        let width = fb.width();
        let height = fb.height();
        if width < 32 || height < 24 { return false; }

        // Atmospheric two-tone wallpaper, built from clipped horizontal bands.
        for y in 0..height {
            let t = y.saturating_mul(100) / height.max(1);
            let color = Color {
                red: (10 + t / 5) as u8,
                green: (20 + t / 3) as u8,
                blue: (42 + t / 2) as u8,
            };
            fb.fill_rect(0, y, width, 1, color);
        }
        let accent = Color { red: 36, green: 184, blue: 218 };
        let panel = Color { red: 19, green: 31, blue: 51 };
        let panel_light = Color { red: 31, green: 48, blue: 72 };
        let text = Color { red: 232, green: 240, blue: 250 };
        let muted = Color { red: 151, green: 174, blue: 198 };

        fill_scaled(fb, Rect::new(0, 0, DESIGN_WIDTH, 30), Color { red: 12, green: 20, blue: 34 });
        fill_scaled(fb, Rect::new(0, 29, DESIGN_WIDTH, 1), accent);
        text_scaled(fb, 16, 10, "PARAGONOS", text, 1);
        text_scaled(fb, 472, 10, "ADAPTIVE IDENTITY", muted, 1);

        // Launcher rail and app shortcuts.
        fill_scaled(fb, Rect::new(16, 48, 136, 342), panel);
        fill_scaled(fb, Rect::new(16, 48, 136, 3), accent);
        text_scaled(fb, 29, 62, "LAUNCHER", muted, 1);
        draw_app_tile(fb, Rect::new(28, 94, 112, 54), "HOME", accent, text);
        draw_app_tile(fb, Rect::new(28, 164, 112, 54), "FILES", Color { red: 105, green: 139, blue: 232 }, text);
        fill_scaled(fb, Rect::new(28, 234, 112, 1), panel_light);
        text_scaled(fb, 29, 250, "SYSTEM", muted, 1);
        text_scaled(fb, 29, 272, "DISPLAY READY", text, 1);
        text_scaled(fb, 29, 292, "640 X 480", muted, 1);

        // Desktop identity mark behind the windows.
        fill_scaled(fb, Rect::new(194, 48, 10, 10), accent);
        fill_scaled(fb, Rect::new(208, 48, 10, 10), Color { red: 110, green: 151, blue: 230 });
        fill_scaled(fb, Rect::new(222, 48, 10, 10), Color { red: 86, green: 203, blue: 171 });
        text_scaled(fb, 242, 50, "A NEW KIND OF COMPUTING", muted, 1);

        // Non-active windows are composited first; active window is always topmost.
        for index in 0..self.windows.len() {
            if index != self.active { self.render_window(fb, index, panel, panel_light, text, muted, accent); }
        }
        self.render_window(fb, self.active, panel, panel_light, text, muted, accent);

        // Bottom dock.
        fill_scaled(fb, Rect::new(244, 432, 152, 42), Color { red: 15, green: 25, blue: 42 });
        fill_scaled(fb, Rect::new(270, 438, 44, 30), panel_light);
        fill_scaled(fb, Rect::new(326, 438, 44, 30), panel_light);
        fill_scaled(fb, Rect::new(281, 447, 22, 12), accent);
        fill_scaled(fb, Rect::new(337, 447, 22, 12), Color { red: 105, green: 139, blue: 232 });
        true
    }

    fn render_window(
        &self,
        fb: &mut Framebuffer<'_>,
        index: usize,
        panel: Color,
        panel_light: Color,
        text: Color,
        muted: Color,
        accent: Color,
    ) {
        let Some(window) = self.windows.get(index).copied() else { return; };
        if !window.visible || window.minimized { return; }
        let r = window.bounds;
        fill_scaled(fb, Rect::new(r.x + 5, r.y + 7, r.width, r.height), Color { red: 7, green: 12, blue: 22 });
        fill_scaled(fb, r, Color { red: 226, green: 234, blue: 244 });
        fill_scaled(fb, Rect::new(r.x + 1, r.y + 1, r.width - 2, 30), panel);
        fill_scaled(fb, Rect::new(r.x + 1, r.y + 31, r.width - 2, r.height - 32), Color { red: 230, green: 237, blue: 246 });
        text_scaled(fb, r.x + 14, r.y + 12, window.title, text, 1);
        fill_scaled(fb, Rect::new(r.x + r.width - 48, r.y + 7, 16, 16), panel_light);
        fill_scaled(fb, Rect::new(r.x + r.width - 25, r.y + 7, 16, 16), Color { red: 205, green: 83, blue: 91 });
        fill_scaled(fb, Rect::new(r.x + r.width - 44, r.y + 14, 8, 2), muted);

        match window.app {
            AppId::Welcome => {
                text_scaled(fb, r.x + 22, r.y + 56, "WELCOME TO PARAGONOS", Color { red: 28, green: 45, blue: 68 }, 2);
                text_scaled(fb, r.x + 22, r.y + 91, "YOUR SPACE. YOUR FLOW.", Color { red: 65, green: 91, blue: 125 }, 1);
                fill_scaled(fb, Rect::new(r.x + 22, r.y + 116, r.width - 44, 1), Color { red: 194, green: 207, blue: 223 });
                text_scaled(fb, r.x + 22, r.y + 137, "GRAPHICAL SHELL ONLINE", Color { red: 34, green: 65, blue: 94 }, 1);
                text_scaled(fb, r.x + 22, r.y + 159, "WINDOW COMPOSITOR READY", Color { red: 65, green: 91, blue: 125 }, 1);
                text_scaled(fb, r.x + 22, r.y + 181, "BUILT FOR ADAPTIVE IDENTITY", Color { red: 65, green: 91, blue: 125 }, 1);
                fill_scaled(fb, Rect::new(r.x + 22, r.y + 222, 142, 34), accent);
                text_scaled(fb, r.x + 37, r.y + 235, "EXPLORE FILES", Color::WHITE, 1);
            }
            AppId::Files => {
                text_scaled(fb, r.x + 22, r.y + 55, "PLACES", Color { red: 28, green: 45, blue: 68 }, 1);
                text_scaled(fb, r.x + 22, r.y + 82, "HOME", Color { red: 45, green: 65, blue: 90 }, 1);
                text_scaled(fb, r.x + 22, r.y + 105, "DOCUMENTS", Color { red: 45, green: 65, blue: 90 }, 1);
                text_scaled(fb, r.x + 22, r.y + 128, "DOWNLOADS", Color { red: 45, green: 65, blue: 90 }, 1);
                fill_scaled(fb, Rect::new(r.x + 138, r.y + 48, 1, r.height - 65), Color { red: 194, green: 207, blue: 223 });
                text_scaled(fb, r.x + 158, r.y + 55, "FILESYSTEM", Color { red: 28, green: 45, blue: 68 }, 1);
                fill_scaled(fb, Rect::new(r.x + 158, r.y + 83, 210, 34), Color { red: 214, green: 225, blue: 239 });
                text_scaled(fb, r.x + 172, r.y + 96, "DOCUMENTS", Color { red: 45, green: 65, blue: 90 }, 1);
                fill_scaled(fb, Rect::new(r.x + 158, r.y + 128, 210, 34), Color { red: 214, green: 225, blue: 239 });
                text_scaled(fb, r.x + 172, r.y + 141, "PERSISTENT STORAGE", Color { red: 45, green: 65, blue: 90 }, 1);
            }
        }
    }
}

fn scaled_rect(rect: Rect, width: usize, height: usize) -> Rect {
    let x = scale_x(rect.x, width);
    let y = scale_y(rect.y, height);
    let right = scale_x(rect.x.saturating_add(rect.width), width);
    let bottom = scale_y(rect.y.saturating_add(rect.height), height);
    Rect::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
}

fn scale_x(value: usize, width: usize) -> usize { value.saturating_mul(width) / DESIGN_WIDTH }
fn scale_y(value: usize, height: usize) -> usize { value.saturating_mul(height) / DESIGN_HEIGHT }

fn fill_scaled(fb: &mut Framebuffer<'_>, rect: Rect, color: Color) {
    let scaled = scaled_rect(rect, fb.width(), fb.height());
    fb.fill_rect(scaled.x, scaled.y, scaled.width.max(1), scaled.height.max(1), color);
}

fn text_scaled(fb: &mut Framebuffer<'_>, x: usize, y: usize, value: &str, color: Color, scale: usize) {
    let px = scale_x(x, fb.width());
    let py = scale_y(y, fb.height());
    let _ = draw_text(fb, px, py, value, TextStyle::new(color).scaled(scale.max(1)));
}

fn draw_app_tile(fb: &mut Framebuffer<'_>, rect: Rect, label: &str, icon: Color, text: Color) {
    fill_scaled(fb, rect, Color { red: 29, green: 45, blue: 67 });
    fill_scaled(fb, Rect::new(rect.x + 9, rect.y + 13, 24, 24), icon);
    text_scaled(fb, rect.x + 43, rect.y + 23, label, text, 1);
}

/// Draw the initial desktop into a caller-owned software framebuffer.
pub fn render_default(fb: &mut Framebuffer<'_>) -> bool {
    Desktop::new().render(fb)
}

/// Verify scene composition, pointer hit testing, app launch, and window close.
pub fn self_test() -> bool {
    // Static storage keeps this test independent of the small boot stack.
    let pixels = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(TEST_PIXELS) as *mut u32,
            64 * 48,
        )
    };
    let mut fb = match Framebuffer::new(pixels, 64, 48, 64, super::PixelFormat::Xrgb8888) {
        Some(framebuffer) => framebuffer,
        None => return false,
    };
    let mut desktop = Desktop::new();
    if !desktop.render(&mut fb) || fb.encoded_pixel_at(0, 0).unwrap_or(0) == 0 {
        return false;
    }
    if !desktop.handle_key(60, true)
        || desktop.active_title() != Some("FILES")
        || !desktop.handle_key(1, true)
        || desktop.window_visible(AppId::Files)
        || !desktop.handle_key(59, true)
        || desktop.active_title() != Some("WELCOME TO PARAGONOS")
    {
        return false;
    }
    let files_x = scale_x(80, fb.width());
    let files_y = scale_y(190, fb.height());
    if !desktop.handle_pointer(PointerEvent::press(files_x, files_y), fb.width(), fb.height())
        || !desktop.window_visible(AppId::Files)
        || desktop.active_title() != Some("FILES") {
        return false;
    }
    let close_x = scale_x(194 + 414 - 25 + 4, fb.width());
    let close_y = scale_y(98 + 7 + 4, fb.height());
    if !desktop.handle_pointer(PointerEvent::press(close_x, close_y), fb.width(), fb.height())
        || desktop.window_visible(AppId::Files) {
        return false;
    }
    // The Welcome window's primary action opens Files.
    if !desktop.handle_pointer(
        PointerEvent::press(scale_x(230, fb.width()), scale_y(320, fb.height())),
        fb.width(), fb.height(),
    ) || !desktop.window_visible(AppId::Files) {
        return false;
    }
    // Minimize and restore through the dock.
    if !desktop.handle_pointer(
        PointerEvent::press(scale_x(194 + 414 - 40, fb.width()), scale_y(98 + 15, fb.height())),
        fb.width(), fb.height(),
    ) || desktop.window_visible(AppId::Files) {
        return false;
    }
    if !desktop.handle_pointer(
        PointerEvent::press(scale_x(348, fb.width()), scale_y(454, fb.height())),
        fb.width(), fb.height(),
    ) || !desktop.window_visible(AppId::Files) {
        return false;
    }
    !desktop.handle_pointer(PointerEvent::press(0, 0), fb.width(), fb.height())
        && !desktop.handle_pointer(PointerEvent::press(usize::MAX, usize::MAX), fb.width(), fb.height())
}
