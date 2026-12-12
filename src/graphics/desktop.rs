//! First ParagonOS graphical environment.
//!
//! This is an allocation-free software desktop scene and window compositor.
//! Pointer events are routed through the UI model; window movement, resizing,
//! maximize/restore, focus, minimize, and close are handled without allocation.

use super::{Color, Framebuffer};
use super::animation::{Easing, RectTween};
use super::text::{draw_text, TextStyle};
use super::file_manager::FileManager;
use super::theme::{Theme, Wallpaper};
use super::identity::IdentityEngine;
use super::living_wallpaper::LivingWallpaper;
use super::preferences::DesktopPreferences;
use core::sync::atomic::{AtomicUsize, Ordering};

const DESIGN_WIDTH: usize = 640;
const DESIGN_HEIGHT: usize = 480;

// Static test storage avoids consuming most of the 16 KiB boot stack.
static mut TEST_PIXELS: [u32; 64 * 48] = [0; 64 * 48];

// Last self-test checkpoint, read by the boot diagnostic if a test fails.
static SELF_TEST_STAGE: AtomicUsize = AtomicUsize::new(0);

pub fn self_test_stage() -> usize {
    let stage = SELF_TEST_STAGE.load(Ordering::Acquire);
    if stage == 103 {
        10_300 + super::identity::self_test_stage()
    } else {
        stage
    }
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoverTarget {
    Launcher, WelcomeTile, FilesTile, ThemeControl, WallpaperControl, IdentityControl,
    SystemButton, Close, Maximize, Minimize, FileRow(usize), DockWelcome, DockFiles,
}

#[derive(Clone, Copy)]
struct Window {
    bounds: Rect,
    title: &'static str,
    app: AppId,
    visible: bool,
    minimized: bool,
    maximized: bool,
    workspace: u8,
    restore_bounds: Rect,
    transition: Option<RectTween>,
    completion: Completion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Completion {
    None, Hide, Minimize, Maximize, Restore,
}

const EMPTY_WINDOW: Window = Window {
    bounds: Rect::new(0, 0, 0, 0),
    title: "",
    app: AppId::Welcome,
    visible: false,
    minimized: false,
    maximized: false,
    workspace: 0,
    restore_bounds: Rect::new(0, 0, 0, 0),
    transition: None,
    completion: Completion::None,
};

/// Fixed-capacity desktop state. No heap allocation is required.
pub struct Desktop {
    windows: [Window; 2],
    active: usize,
    dragging: Option<usize>,
    resizing: Option<usize>,
    launcher_open: bool,
    launcher_selection: u8,
    launcher_phase_ms: u32,
    launcher_progress_ms: u32,
    control_center_open: bool,
    alt_down: bool,
    shift_down: bool,
    control_down: bool,
    preferences_enabled: bool,
    drag_offset_x: usize,
    drag_offset_y: usize,
    files: FileManager,
    theme: Theme,
    wallpaper: Wallpaper,
    identity: IdentityEngine,
    living_wallpaper: LivingWallpaper,
    hovered: Option<HoverTarget>,
    spatial: super::spatial_workspace::SpatialWorkspace,
    notifications: super::notifications::NotificationCenter,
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
                    maximized: false,
                    workspace: 0,
                    restore_bounds: Rect::new(178, 82, 430, 310),
                    transition: None,
                    completion: Completion::None,
                },
                EMPTY_WINDOW,
            ],
            active: 0,
            dragging: None,
            resizing: None,
            launcher_open: false,
            launcher_selection: 0,
            launcher_phase_ms: 0,
            launcher_progress_ms: 0,
            control_center_open: false,
            alt_down: false,
            shift_down: false,
            control_down: false,
            preferences_enabled: false,
            drag_offset_x: 0,
            drag_offset_y: 0,
            files: FileManager::new(),
            theme: Theme::Midnight,
            wallpaper: Wallpaper::DeepSpace,
            identity: IdentityEngine::new(),
            living_wallpaper: LivingWallpaper::new(),
            hovered: None,
            spatial: super::spatial_workspace::SpatialWorkspace::new(),
            notifications: super::notifications::NotificationCenter::new(),
        }
    }

    /// Publish a native system or application notification.
    pub fn notify(&mut self, source: &'static str, title: &'static str, detail: &'static str,
        priority: super::notifications::Priority) -> u32 {
        self.notifications.publish(source, title, detail, priority)
    }

    pub fn notification_count(&self) -> usize { self.notifications.len() }
    pub fn unread_notification_count(&self) -> usize { self.notifications.unread_count() }

    pub fn active_title(&self) -> Option<&'static str> {
        self.windows.get(self.active)
            .filter(|window| window.visible && !window.minimized && window.workspace == self.spatial.active())
            .map(|window| window.title)
    }

    /// Restore saved appearance preferences after the persistent filesystem mounts.
    pub fn load_preferences(&mut self) {
        let loaded = DesktopPreferences::load();
        if let Some(preferences) = loaded {
            self.theme = preferences.theme;
            self.wallpaper = preferences.wallpaper;
            self.identity.set_mode(preferences.identity);
        }
        self.preferences_enabled = true;
        if loaded.is_none() { let _ = self.save_preferences(); }
    }

    fn save_preferences(&self) -> bool {
        if !self.preferences_enabled { return true; }
        DesktopPreferences {
            theme: self.theme,
            wallpaper: self.wallpaper,
            identity: self.identity.mode(),
        }.save()
    }

    fn cycle_theme(&mut self) { self.theme = self.theme.next(); let _ = self.save_preferences(); }
    fn cycle_wallpaper(&mut self) { self.wallpaper = self.wallpaper.next(); let _ = self.save_preferences(); }
    /// Configure independent native wallpaper effects for future settings UI.
    pub fn set_wallpaper_effects(&mut self, effects: super::living_wallpaper::WallpaperEffects) {
        self.living_wallpaper.set_effects(effects);
    }

    pub fn wallpaper_effects(&self) -> super::living_wallpaper::WallpaperEffects {
        self.living_wallpaper.effects()
    }
    fn cycle_identity(&mut self) { self.identity.cycle_mode(); let _ = self.save_preferences(); }

    fn focus_next_window(&mut self) -> bool {
        let next = 1usize.saturating_sub(self.active);
        if self.windows[next].visible && !self.windows[next].minimized && self.windows[next].workspace == self.spatial.active() {
            self.active = next;
            self.identity.set_files_context(self.windows[next].app == AppId::Files);
            true
        } else { false }
    }

    fn window_visible(&self, app: AppId) -> bool {
        self.windows.iter().any(|window| window.app == app && window.visible && !window.minimized)
    }

    /// Handle desktop keyboard shortcuts, overlay dismissal, and Alt+Tab focus.
    /// Key-up events are ignored except for tracking Alt modifier state.
    pub fn handle_key(&mut self, code: u16, pressed: bool) -> bool {
        if code == 56 || code == 100 { self.alt_down = pressed; return false; }
        if code == 42 || code == 54 { self.shift_down = pressed; return false; }
        if code == 29 || code == 97 { self.control_down = pressed; return false; }
        if !pressed { return false; }
        self.identity.note_keyboard_activity();
        if code == 67 { self.notifications.toggle_panel(); return true; } // F9
        if code == 68 { self.notifications.toggle_do_not_disturb(); return true; } // F10
        if self.notifications.is_open() && code == 1 { self.notifications.close_panel(); return true; }
        if self.control_down && self.alt_down {
            match code {
                105 => return self.switch_workspace_previous(),
                106 => return self.switch_workspace_next(),
                _ => {}
            }
        }
        if code == 66 { self.spatial.toggle_overview(); return true; }
        if self.spatial.overview_open() {
            return match code {
                1 | 66 => { self.spatial.close_overview(); true }
                105 => { self.spatial.select((self.spatial.active() + 2) % 3); self.activate_workspace_window(); true }
                106 => { self.spatial.next(); self.activate_workspace_window(); true }
                28 | 96 => { self.spatial.close_overview(); true }
                _ => false,
            };
        }
        if self.alt_down && code == 15 { return self.focus_next_window(); }
        if self.launcher_open {
            return match code {
                62 | 1 => { self.launcher_open = false; true }
                105 | 106 => { self.launcher_selection = 1 - self.launcher_selection; true }
                28 | 96 => {
                    let app = if self.launcher_selection == 0 { AppId::Welcome } else { AppId::Files };
                    self.launcher_open = false;
                    self.open_app(app);
                    true
                }
                _ => false,
            };
        }
        if self.control_center_open {
            return match code {
                65 => { self.control_center_open = false; true }
                1 => { self.control_center_open = false; true }
                _ => false,
            };
        }
        if self.active < self.windows.len() && self.windows[self.active].app == AppId::Files
            && self.windows[self.active].visible && !self.windows[self.active].minimized {
            if self.files.editor_open() {
                if code == 1 { self.files.close_editor(); return true; }
                let _ = self.files.handle_editor_key(code, self.shift_down, self.control_down);
                return true;
            }
            match code {
                103 => { self.files.move_selection(-1); return true; }
                108 => { self.files.move_selection(1); return true; }
                28 => { return self.files.activate_selected(); }
                14 => { return self.files.go_parent(); }
                49 => { let _ = self.files.create_new_file(); return true; }   // N
                32 => { let _ = self.files.create_new_folder(); return true; } // D
                111 => { let _ = self.files.delete_selected(); return true; }  // Delete
                18 => { let _ = self.files.open_editor_selected(); return true; } // E
                _ => {}
            }
        }
        match code {
            59 => { self.open_app(AppId::Welcome); true }
            60 => { self.open_app(AppId::Files); true }
            61 => { self.cycle_theme(); true }
            63 => { self.cycle_wallpaper(); true }
            64 => { self.cycle_identity(); true }
            65 => { self.control_center_open = !self.control_center_open; self.launcher_open = false; true }
            62 => { self.launcher_open = true; self.launcher_selection = 0; self.launcher_phase_ms = 0; self.control_center_open = false; true }
            1 => self.close_active(),
            _ => false,
        }
    }

    fn switch_workspace_next(&mut self) -> bool {
        if !self.spatial.next() { return false; }
        self.activate_workspace_window(); true
    }
    fn switch_workspace_previous(&mut self) -> bool {
        if !self.spatial.previous() { return false; }
        self.activate_workspace_window(); true
    }
    fn activate_workspace_window(&mut self) {
        if self.windows[self.active].workspace != self.spatial.active()
            || !self.windows[self.active].visible || self.windows[self.active].minimized {
            if let Some(index) = self.windows.iter().position(|w| w.visible && !w.minimized && w.workspace == self.spatial.active()) {
                self.active = index;
                self.identity.set_files_context(self.windows[index].app == AppId::Files);
            }
        }
        self.dragging = None; self.resizing = None;
    }

    fn close_active(&mut self) -> bool {
        if self.active >= self.windows.len() { return false; }
        if !self.windows[self.active].visible || self.windows[self.active].minimized {
            return false;
        }
        let index = self.active;
        let target = Rect::new(300, 400, 100, 64);
        self.begin_transition(index, target, 190, Easing::EaseInCubic, Completion::Hide);
        self.dragging = None;
        self.resizing = None;
        self.select_other_or(index);
        true
    }

    /// Route a pointer press to desktop icons, dock items, and window controls.
    /// Coordinates are framebuffer pixels; layout state remains in 640x480 design units.
    pub fn handle_pointer(&mut self, event: PointerEvent, width: usize, height: usize) -> bool {
        if !event.pressed || width == 0 || height == 0
            || event.x >= width || event.y >= height {
            return false;
        }
        self.identity.note_pointer_activity();
        self.hovered = self.hit_test_hover(event.x, event.y, width, height);
        if self.notifications.is_open() {
            let px = event.x.saturating_mul(DESIGN_WIDTH) / width;
            let py = event.y.saturating_mul(DESIGN_HEIGHT) / height;
            if Rect::new(370, 38, 262, 390).contains(px, py) {
                if Rect::new(132, 3, 48, 23).contains(px, py) { self.notifications.close_panel(); return true; }
                if Rect::new(588, 44, 34, 22).contains(px, py) { self.notifications.close_panel(); return true; }
                if Rect::new(386, 88, 112, 28).contains(px, py) { self.notifications.toggle_do_not_disturb(); return true; }
                if Rect::new(510, 88, 108, 28).contains(px, py) { self.notifications.clear(); return true; }
                for index in 0..self.notifications.len().min(5) {
                    let row_y = 130 + index * 52;
                    if Rect::new(592, row_y, 26, 40).contains(px, py) {
                        if let Some(item) = self.notifications.get(index) { let id = item.id; self.notifications.dismiss(id); }
                        return true;
                    }
                }
                return true;
            }
            self.notifications.close_panel();
            if Rect::new(132, 3, 48, 23).contains(px, py) { return true; }
            return true;
        }
        if self.control_center_open {
            let theme = scaled_rect(Rect::new(204, 150, 232, 42), width, height);
            let wallpaper = scaled_rect(Rect::new(204, 208, 232, 42), width, height);
            let identity = scaled_rect(Rect::new(204, 266, 232, 42), width, height);
            if theme.contains(event.x, event.y) { self.cycle_theme(); return true; }
            if wallpaper.contains(event.x, event.y) { self.cycle_wallpaper(); return true; }
            if identity.contains(event.x, event.y) { self.cycle_identity(); return true; }
            self.control_center_open = false;
            return true;
        }
        let px = event.x.saturating_mul(DESIGN_WIDTH) / width;
        let py = event.y.saturating_mul(DESIGN_HEIGHT) / height;
        self.dragging = None;
        if self.spatial.overview_open() {
            for id in 0..3u8 {
                let card = scaled_rect(Rect::new(92 + id as usize * 154, 174, 140, 118), width, height);
                if card.contains(event.x, event.y) { self.spatial.select(id); self.activate_workspace_window(); return true; }
            }
            self.spatial.close_overview(); return true;
        }
        for id in 0..3u8 {
            if scaled_rect(Rect::new(400 + id as usize * 46, 3, 42, 23), width, height).contains(event.x, event.y) {
                self.spatial.select(id); self.activate_workspace_window(); return true;
            }
        }
        if self.launcher_open {
            if scaled_rect(Rect::new(212, 174, 216, 66), width, height).contains(event.x, event.y) {
                self.launcher_selection = 0;
                self.launcher_open = false;
                self.open_app(AppId::Welcome);
                return true;
            }
            if scaled_rect(Rect::new(212, 260, 216, 66), width, height).contains(event.x, event.y) {
                self.launcher_selection = 1;
                self.launcher_open = false;
                self.open_app(AppId::Files);
                return true;
            }
            self.launcher_open = false;
            return true;
        }
        if scaled_rect(Rect::new(132, 3, 48, 23), width, height).contains(event.x, event.y) {
            self.notifications.toggle_panel();
            self.launcher_open = false;
            return true;
        }
        if scaled_rect(Rect::new(8, 3, 118, 23), width, height).contains(event.x, event.y) {
            self.launcher_open = true;
            self.launcher_phase_ms = 0;
            self.control_center_open = false;
            return true;
        }
        if scaled_rect(Rect::new(548, 3, 84, 23), width, height).contains(event.x, event.y) {
            self.control_center_open = true;
            self.launcher_open = false;
            return true;
        }
        self.resizing = None;

        if scaled_rect(Rect::new(28, 164, 112, 54), width, height).contains(event.x, event.y) {
            self.open_app(AppId::Files); return true;
        }
        if scaled_rect(Rect::new(28, 94, 112, 54), width, height).contains(event.x, event.y) {
            self.open_app(AppId::Welcome); return true;
        }
        if scaled_rect(Rect::new(28, 316, 112, 22), width, height).contains(event.x, event.y) {
            self.cycle_theme(); return true;
        }
        if scaled_rect(Rect::new(28, 342, 112, 22), width, height).contains(event.x, event.y) {
            self.cycle_wallpaper(); return true;
        }

        // Test the visually topmost window first (the active window is rendered last).
        let order = [self.active, 1usize.saturating_sub(self.active)];
        for index in order {
            let window = self.windows[index];
            if !window.visible || window.minimized || window.workspace != self.spatial.active() { continue; }
            let r = window.bounds;
            let bounds = scaled_rect(r, width, height);
            let close = scaled_rect(Rect::new(r.x + r.width - 25, r.y + 7, 16, 16), width, height);
            let maximize = scaled_rect(Rect::new(r.x + r.width - 48, r.y + 7, 16, 16), width, height);
            let minimize = scaled_rect(Rect::new(r.x + r.width - 70, r.y + 7, 16, 16), width, height);
            let resize = scaled_rect(Rect::new(r.x + r.width - 13, r.y + r.height - 13, 12, 12), width, height);

            if window.app == AppId::Files && bounds.contains(event.x, event.y) {
                let local_x = px.saturating_sub(r.x);
                let local_y = py.saturating_sub(r.y);
                if local_y >= 113 && local_y < 113 + 7 * 22 && local_x >= 14 && local_x < 208 {
                    let row = (local_y - 113) / 22;
                    self.active = index;
                    let _ = self.files.activate_entry(self.files.visible_index(row));
                    return true;
                }
            }

            if close.contains(event.x, event.y) {
                self.begin_transition(index, Rect::new(300, 400, 100, 64), 190,
                    Easing::EaseInCubic, Completion::Hide);
                self.dragging = None; self.resizing = None;
                self.select_other_or(index); return true;
            }
            if maximize.contains(event.x, event.y) {
                self.active = index;
                self.identity.set_files_context(window.app == AppId::Files);
                self.toggle_maximize(index);
                return true;
            }
            if minimize.contains(event.x, event.y) {
                self.begin_transition(index, Rect::new(300, 400, 100, 64), 240,
                    Easing::EaseInOutCubic, Completion::Minimize);
                self.select_other_or(index); return true;
            }
            if window.app == AppId::Welcome
                && scaled_rect(Rect::new(r.x + 22, r.y + 222, 142, 34), width, height)
                    .contains(event.x, event.y) {
                self.open_app(AppId::Files); return true;
            }
            if resize.contains(event.x, event.y) && !window.maximized && window.transition.is_none() {
                self.active = index;
                self.identity.set_files_context(window.app == AppId::Files);
                self.resizing = Some(index);
                return true;
            }
            let title_bar = scaled_rect(Rect::new(r.x, r.y, r.width, 30), width, height);
            if title_bar.contains(event.x, event.y) && window.transition.is_none() {
                self.active = index;
                self.identity.set_files_context(window.app == AppId::Files);
                self.dragging = Some(index);
                self.drag_offset_x = px.saturating_sub(r.x);
                self.drag_offset_y = py.saturating_sub(r.y);
                return true;
            }
            if bounds.contains(event.x, event.y) {
                self.active = index;
                self.identity.set_files_context(window.app == AppId::Files);
                return true;
            }
        }
        if scaled_rect(Rect::new(270, 438, 44, 34), width, height).contains(event.x, event.y) {
            self.open_app(AppId::Welcome); return true;
        }
        if scaled_rect(Rect::new(326, 438, 44, 34), width, height).contains(event.x, event.y) {
            self.open_app(AppId::Files); return true;
        }
        false
    }

    /// Update hover feedback without requiring a button press. Returns true
    /// only when the hovered control changes, so the caller can avoid needless
    /// framebuffer presentations while the pointer is stationary.
    pub fn pointer_hover(&mut self, x: usize, y: usize, width: usize, height: usize) -> bool {
        if width == 0 || height == 0 || x >= width || y >= height { return false; }
        let next = self.hit_test_hover(x, y, width, height);
        let mut changed = next != self.hovered;
        self.hovered = next;
        // Hovering an Orbit Deck card also moves keyboard focus to that card,
        // keeping mouse and keyboard selection in one shared state.
        if self.launcher_open {
            let selection = match next {
                Some(HoverTarget::WelcomeTile) => Some(0),
                Some(HoverTarget::FilesTile) => Some(1),
                _ => None,
            };
            if let Some(selection) = selection {
                if self.launcher_selection != selection {
                    self.launcher_selection = selection;
                    changed = true;
                }
            }
        }
        changed
    }

    fn hit_test_hover(&self, x: usize, y: usize, width: usize, height: usize) -> Option<HoverTarget> {
        if self.launcher_open {
            if scaled_rect(Rect::new(212, 174, 216, 66), width, height).contains(x, y) { return Some(HoverTarget::WelcomeTile); }
            if scaled_rect(Rect::new(212, 260, 216, 66), width, height).contains(x, y) { return Some(HoverTarget::FilesTile); }
            return None;
        }
        if self.control_center_open {
            if scaled_rect(Rect::new(204, 150, 232, 42), width, height).contains(x, y) { return Some(HoverTarget::ThemeControl); }
            if scaled_rect(Rect::new(204, 208, 232, 42), width, height).contains(x, y) { return Some(HoverTarget::WallpaperControl); }
            if scaled_rect(Rect::new(204, 266, 232, 42), width, height).contains(x, y) { return Some(HoverTarget::IdentityControl); }
            return None;
        }
        if scaled_rect(Rect::new(8, 3, 118, 23), width, height).contains(x, y) { return Some(HoverTarget::Launcher); }
        if scaled_rect(Rect::new(548, 3, 84, 23), width, height).contains(x, y) { return Some(HoverTarget::SystemButton); }
        if scaled_rect(Rect::new(28, 94, 112, 54), width, height).contains(x, y) { return Some(HoverTarget::WelcomeTile); }
        if scaled_rect(Rect::new(28, 164, 112, 54), width, height).contains(x, y) { return Some(HoverTarget::FilesTile); }
        if scaled_rect(Rect::new(28, 316, 112, 22), width, height).contains(x, y) { return Some(HoverTarget::ThemeControl); }
        if scaled_rect(Rect::new(28, 342, 112, 22), width, height).contains(x, y) { return Some(HoverTarget::WallpaperControl); }
        let order = [self.active, 1usize.saturating_sub(self.active)];
        for index in order {
            let window = self.windows[index];
            if !window.visible || window.minimized || window.workspace != self.spatial.active() { continue; }
            let r = window.bounds;
            if scaled_rect(Rect::new(r.x + r.width - 25, r.y + 7, 16, 16), width, height).contains(x, y) { return Some(HoverTarget::Close); }
            if scaled_rect(Rect::new(r.x + r.width - 48, r.y + 7, 16, 16), width, height).contains(x, y) { return Some(HoverTarget::Maximize); }
            if scaled_rect(Rect::new(r.x + r.width - 70, r.y + 7, 16, 16), width, height).contains(x, y) { return Some(HoverTarget::Minimize); }
            if window.app == AppId::Files {
                let px = x.saturating_mul(DESIGN_WIDTH) / width;
                let py = y.saturating_mul(DESIGN_HEIGHT) / height;
                let local_x = px.saturating_sub(r.x);
                let local_y = py.saturating_sub(r.y);
                if local_y >= 113 && local_y < 113 + 7 * 22 && local_x >= 14 && local_x < 208 {
                    let row = (local_y - 113) / 22;
                    let index = self.files.visible_index(row);
                    if index < self.files.entry_count() { return Some(HoverTarget::FileRow(index)); }
                }
            }
        }
        if scaled_rect(Rect::new(270, 438, 44, 34), width, height).contains(x, y) { return Some(HoverTarget::DockWelcome); }
        if scaled_rect(Rect::new(326, 438, 44, 34), width, height).contains(x, y) { return Some(HoverTarget::DockFiles); }
        None
    }

    /// Route mouse-wheel movement to the active file manager. Positive wheel
    /// values scroll upward; negative values scroll downward.
    pub fn pointer_scroll(&mut self, delta: i32) -> bool {
        if delta == 0 || self.active >= self.windows.len()
            || self.launcher_open || self.control_center_open { return false; }
        let window = self.windows[self.active];
        if !window.visible || window.minimized || window.app != AppId::Files { return false; }
        self.identity.note_pointer_activity();
        self.files.scroll_by(if delta > 0 { -3 } else { 3 });
        true
    }

    /// Update a drag or resize while the left mouse button remains held.
    pub fn pointer_move(&mut self, x: usize, y: usize, width: usize, height: usize, button_down: bool) -> bool {
        if width == 0 || height == 0 || x >= width || y >= height { return false; }
        self.identity.note_pointer_activity();
        if !button_down { return false; }
        let px = x.saturating_mul(DESIGN_WIDTH) / width;
        let py = y.saturating_mul(DESIGN_HEIGHT) / height;
        if let Some(index) = self.dragging {
            if index >= self.windows.len() || !self.windows[index].visible || self.windows[index].maximized { return false; }
            let w = self.windows[index].bounds.width;
            let h = self.windows[index].bounds.height;
            let max_x = DESIGN_WIDTH.saturating_sub(w).max(160);
            let max_y = 420usize.saturating_sub(h).max(36);
            self.windows[index].bounds.x = px.saturating_sub(self.drag_offset_x).clamp(160, max_x);
            self.windows[index].bounds.y = py.saturating_sub(self.drag_offset_y).clamp(36, max_y);
            return true;
        }
        if let Some(index) = self.resizing {
            if index >= self.windows.len() || !self.windows[index].visible { return false; }
            let r = self.windows[index].bounds;
            let right = px.max(r.x + 260).min(DESIGN_WIDTH.saturating_sub(8));
            let bottom = py.max(r.y + 180).min(420);
            self.windows[index].bounds.width = right.saturating_sub(r.x);
            self.windows[index].bounds.height = bottom.saturating_sub(r.y);
            return true;
        }
        false
    }

    /// End any in-progress move or resize operation on mouse-button release.
    pub fn pointer_release(&mut self) {
        self.dragging = None;
        self.resizing = None;
    }

    fn toggle_maximize(&mut self, index: usize) {
        if index >= self.windows.len() || self.windows[index].transition.is_some() { return; }
        let window = self.windows[index];
        if window.maximized {
            self.begin_transition(index, window.restore_bounds, 300, Easing::Spring, Completion::Restore);
        } else {
            self.windows[index].restore_bounds = window.bounds;
            self.begin_transition(index, Rect::new(162, 38, 470, 382), 340,
                Easing::EaseOutBack, Completion::Maximize);
        }
    }

    fn begin_transition(&mut self, index: usize, target: Rect, duration_ms: u32,
        easing: Easing, completion: Completion) {
        if index >= self.windows.len() { return; }
        let from = self.windows[index].bounds;
        self.windows[index].transition = Some(RectTween::new(from, target, duration_ms, easing));
        self.windows[index].completion = completion;
    }

    fn select_other_or(&mut self, excluded: usize) {
        if let Some(index) = self.windows.iter().enumerate()
            .find(|(index, window)| *index != excluded && window.visible && !window.minimized)
            .map(|(index, _)| index) {
            self.active = index;
            self.identity.set_files_context(self.windows[index].app == AppId::Files);
        } else {
            self.active = excluded;
            self.identity.set_files_context(false);
        }
    }

    /// Advance every active window transition by elapsed wall-clock time.
    /// Returns true when a frame needs to be presented.
    pub fn advance_animations(&mut self, delta_ms: u32) -> bool {
        if delta_ms == 0 { return false; }
        let mut changed = self.identity.advance(delta_ms);
        changed |= self.spatial.advance(delta_ms);
        changed |= self.living_wallpaper.advance(delta_ms);
        changed |= self.notifications.advance(delta_ms);
        if self.launcher_open {
            self.launcher_progress_ms = self.launcher_progress_ms.saturating_add(delta_ms).min(260);
            self.launcher_phase_ms = self.launcher_phase_ms.wrapping_add(delta_ms) % 1_600;
            changed = true;
        } else if self.launcher_progress_ms > 0 {
            self.launcher_progress_ms = self.launcher_progress_ms.saturating_sub(delta_ms);
            changed = true;
        }
        if !self.launcher_open && self.launcher_progress_ms > 0 {
            self.launcher_phase_ms = self.launcher_phase_ms.wrapping_add(delta_ms) % 1_600;
        }
        for index in 0..self.windows.len() {
            let Some(mut transition) = self.windows[index].transition else { continue; };
            self.windows[index].bounds = transition.advance(delta_ms);
            self.windows[index].transition = Some(transition);
            changed = true;
            if transition.is_finished() {
                self.windows[index].bounds = transition.target();
                self.windows[index].transition = None;
                let completion = self.windows[index].completion;
                self.windows[index].completion = Completion::None;
                match completion {
                    Completion::None => {}
                    Completion::Hide => {
                        self.windows[index].visible = false;
                        self.windows[index].minimized = false;
                    }
                    Completion::Minimize => self.windows[index].minimized = true,
                    Completion::Maximize => self.windows[index].maximized = true,
                    Completion::Restore => self.windows[index].maximized = false,
                }
            }
        }
        changed
    }

    pub fn has_active_animations(&self) -> bool {
        self.launcher_open && self.launcher_progress_ms < 260
            || !self.launcher_open && self.launcher_progress_ms > 0
            || self.spatial.transition_ms() > 0
            || self.windows.iter().any(|window| window.transition.is_some())
    }

    fn open_app(&mut self, app: AppId) {
        let index = match app { AppId::Welcome => 0, AppId::Files => 1 };
        let default_bounds = match app {
            AppId::Welcome => Rect::new(178, 82, 430, 310),
            AppId::Files => Rect::new(194, 98, 414, 294),
        };
        // The unused second slot starts as EMPTY_WINDOW. Assign its identity
        // whenever an app is opened so visibility checks, titles, and later
        // lifecycle operations refer to the actual application.
        self.windows[index].app = app;
        self.windows[index].workspace = self.spatial.active();
        self.windows[index].title = match app {
            AppId::Welcome => "WELCOME TO PARAGONOS",
            AppId::Files => "FILES",
        };
        if !self.windows[index].visible || self.windows[index].minimized
            || self.windows[index].transition.is_some() {
            if self.windows[index].restore_bounds.width < 260 {
                self.windows[index].restore_bounds = default_bounds;
            }
            let target = self.windows[index].restore_bounds;
            self.windows[index].bounds = Rect::new(300, 400, 100, 64);
            self.windows[index].visible = true;
            self.windows[index].minimized = false;
            self.windows[index].maximized = false;
            self.begin_transition(index, target, 280, Easing::EaseOutBack, Completion::None);
        }
        self.active = index;
        self.identity.set_files_context(app == AppId::Files);
        if app == AppId::Files { self.files.refresh(); }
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

        // Render the selected wallpaper as a deterministic software gradient.
        let ambient = self.identity.atmosphere();
        for y in 0..height {
            for x in 0..width {
                let base = self.wallpaper.color_at(x, y, width, height);
                // A restrained identity tint lets the environment change mood
                // without flattening the selected wallpaper or theme.
                let weight = 10u16 + ((y.saturating_mul(5) / height.max(1)) as u16).min(5);
                let color = Color {
                    red: ((base.red as u16 * (20 - weight) + ambient.red as u16 * weight) / 20) as u8,
                    green: ((base.green as u16 * (20 - weight) + ambient.green as u16 * weight) / 20) as u8,
                    blue: ((base.blue as u16 * (20 - weight) + ambient.blue as u16 * weight) / 20) as u8,
                };
                let _ = fb.put_pixel(x, y, color);
            }
        }
        self.living_wallpaper.render(fb, ambient);
        let palette = self.theme.palette();
        let accent = self.identity.accent_over(palette.accent);
        let panel = palette.panel;
        let panel_light = palette.panel_light;
        let text = palette.text;
        let muted = palette.muted;

        fill_scaled(fb, Rect::new(0, 0, DESIGN_WIDTH, 30), Color { red: 12, green: 20, blue: 34 });
        fill_scaled(fb, Rect::new(0, 29, DESIGN_WIDTH, 1), accent);
        fill_scaled(fb, Rect::new(8, 3, 118, 23), panel_light);
        if self.hovered == Some(HoverTarget::Launcher) { fill_scaled(fb, Rect::new(8, 3, 118, 23), accent); }
        fill_scaled(fb, Rect::new(8, 3, 3, 23), accent);
        let brand_size = scale_x(18, width).max(12);
        super::branding::draw_butterfly(fb, scale_x(12, width), scale_y(5, height), brand_size);
        text_scaled(fb, 34, 10, "PARAGON OS", text, 1);
        fill_scaled(fb, Rect::new(132, 3, 48, 23), panel_light);
        text_scaled(fb, 140, 10, "ALERT", text, 1);
        let unread = self.notifications.unread_count();
        if unread > 0 {
            fill_scaled(fb, Rect::new(169, 6, 7, 7), accent);
        }

        // Launcher rail and app shortcuts.
        fill_scaled(fb, Rect::new(16, 48, 136, 342), panel);
        fill_scaled(fb, Rect::new(16, 48, 136, 3), accent);
        text_scaled(fb, 29, 62, "LAUNCHER", muted, 1);
        draw_app_tile(fb, Rect::new(28, 94, 112, 54), "HOME", accent, text);
        draw_app_tile(fb, Rect::new(28, 164, 112, 54), "FILES", Color { red: 105, green: 139, blue: 232 }, text);
        if self.hovered == Some(HoverTarget::WelcomeTile) { outline_scaled(fb, Rect::new(28, 94, 112, 54), accent); }
        if self.hovered == Some(HoverTarget::FilesTile) { outline_scaled(fb, Rect::new(28, 164, 112, 54), accent); }
        fill_scaled(fb, Rect::new(28, 234, 112, 1), panel_light);
        text_scaled(fb, 29, 250, "SYSTEM", muted, 1);
        text_scaled(fb, 29, 272, "DISPLAY READY", text, 1);
        text_scaled(fb, 29, 292, "640 X 480", muted, 1);
        if self.hovered == Some(HoverTarget::ThemeControl) { fill_scaled(fb, Rect::new(25, 313, 118, 23), panel_light); }
        if self.hovered == Some(HoverTarget::WallpaperControl) { fill_scaled(fb, Rect::new(25, 339, 118, 23), panel_light); }
        text_scaled(fb, 29, 320, "THEME: CYCLE", text, 1);
        text_scaled(fb, 29, 346, "WALLPAPER: CYCLE", muted, 1);
        text_scaled(fb, 29, 372, "IDENTITY: F6", accent, 1);
        text_scaled(fb, 29, 382, self.identity.profile_name(), muted, 1);
        let active_label = self.active_title().unwrap_or("DESKTOP");
        text_scaled(fb, 188, 10, active_label, muted, 1);
        for id in 0..3u8 {
            let x = 400 + id as usize * 46;
            let selected = self.spatial.active() == id;
            fill_scaled(fb, Rect::new(x, 3, 42, 23), if selected { accent } else { panel_light });
            let label = match id { 0 => "HOME", 1 => "MAKE", _ => "GO" };
            text_scaled(fb, x + 7, 10, label, if selected { Color::WHITE } else { text }, 1);
        }
        fill_scaled(fb, Rect::new(548, 3, 84, 23), panel_light);
        if self.hovered == Some(HoverTarget::SystemButton) { fill_scaled(fb, Rect::new(548, 3, 84, 23), accent); }
        text_scaled(fb, 562, 10, "CONTROL", text, 1);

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

        // Application launcher overlay. It is intentionally rendered last so
        // it remains readable above every application window.
        if self.launcher_progress_ms > 0 {
            // The supplied butterfly is the launcher seed: it grows from the
            // top-left brand mark into the full Orbit Deck, then contracts back.
            let progress = self.launcher_progress_ms.min(260) as usize;
            let eased = progress * progress * (780 - 2 * progress) / (260 * 260);
            fill_scaled(fb, Rect::new(0, 30, DESIGN_WIDTH, 450), Color { red: 5, green: 9, blue: 20 });
            let deck_w = 312 * eased / 260;
            let deck_h = 356 * eased / 260;
            let deck_x = 320usize.saturating_sub(deck_w / 2);
            let deck_y = 240usize.saturating_sub(deck_h / 2);
            let deck = scaled_rect(Rect::new(deck_x, deck_y, deck_w.max(1), deck_h.max(1)), width, height);
            super::ui::Panel::draw(fb, deck.x, deck.y, deck.width, deck.height,
                super::ui::PanelStyle {
                    fill: Color { red: 19, green: 29, blue: 55 },
                    border: Color { red: 69, green: 91, blue: 143 },
                    accent, radius: scale_x(24, width).max(8), border_width: 1,
                });
            let butterfly_size = (8 + 22 * eased / 260).max(8);
            let butterfly_x = 12 + (190usize.saturating_sub(12)) * eased / 260;
            let butterfly_y = 5 + (84usize.saturating_sub(5)) * eased / 260;
            let butterfly = scale_x(butterfly_size, width).max(6);
            super::branding::draw_butterfly(fb, scale_x(butterfly_x, width), scale_y(butterfly_y, height), butterfly);
            if progress >= 110 {
            text_scaled(fb, 230, 91, "ORBIT DECK", text, 2);
            text_scaled(fb, 194, 137, "PICK A PLACE TO EXPLORE", muted, 1);
            let orbit = Color { red: 69, green: 91, blue: 143 };
            let dot = scale_x(7, width).max(3);
            // Three independently phased markers travel around the deck. The
            // path is interpolated with integer arithmetic for deterministic
            // animation on the bare-metal software renderer.
            for (phase_offset, color) in [
                (0u32, accent),
                (533u32, Color { red: 105, green: 139, blue: 232 }),
                (1_066u32, Color { red: 86, green: 203, blue: 171 }),
            ] {
                let (x, y) = orbit_position(self.launcher_phase_ms.wrapping_add(phase_offset) % 1_600);
                fb.fill_round_rect(scale_x(x, width), scale_y(y, height), dot, dot, dot / 2, color);
            }
            let bob = ((self.launcher_phase_ms % 800) * 6 / 800) as usize;
            let bob = if self.launcher_phase_ms % 1_600 < 800 { bob } else { 6 - bob };
            let welcome_y = 174usize.saturating_sub(if self.launcher_selection == 0 { bob } else { 0 });
            let files_y = 260usize.saturating_sub(if self.launcher_selection == 1 { bob } else { 0 });
            let welcome = scaled_rect(Rect::new(212, welcome_y, 216, 66), width, height);
            let files = scaled_rect(Rect::new(212, files_y, 216, 66), width, height);
            super::ui::AppCard::draw(fb, welcome.x, welcome.y, welcome.width, welcome.height,
                accent, "WELCOME", text, self.launcher_selection == 0);
            super::ui::AppCard::draw(fb, files.x, files.y, files.width, files.height,
                Color { red: 105, green: 139, blue: 232 }, "FILES", text,
                self.launcher_selection == 1);
            text_scaled(fb, 204, 374, "ARROWS SELECT  ENTER OPENS  ESC CLOSES", muted, 1);
            }
        }

        // Bottom dock.
        fill_scaled(fb, Rect::new(244, 432, 152, 42), Color { red: 15, green: 25, blue: 42 });
        fill_scaled(fb, Rect::new(270, 438, 44, 30), panel_light);
        fill_scaled(fb, Rect::new(326, 438, 44, 30), panel_light);
        if self.hovered == Some(HoverTarget::DockWelcome) { fill_scaled(fb, Rect::new(270, 438, 44, 30), accent); }
        if self.hovered == Some(HoverTarget::DockFiles) { fill_scaled(fb, Rect::new(326, 438, 44, 30), accent); }
        fill_scaled(fb, Rect::new(281, 447, 22, 12), if self.active == 0 && self.windows[0].visible && !self.windows[0].minimized { accent } else { Color { red: 105, green: 139, blue: 232 } });
        fill_scaled(fb, Rect::new(337, 447, 22, 12), if self.active == 1 && self.windows[1].visible && !self.windows[1].minimized { accent } else { Color { red: 105, green: 139, blue: 232 } });

        if self.spatial.overview_open() {
            fill_scaled(fb, Rect::new(0, 30, DESIGN_WIDTH, 450), Color { red: 5, green: 8, blue: 18 });
            text_scaled(fb, 232, 104, "YOUR SPACES", text, 2);
            text_scaled(fb, 212, 132, "CHOOSE A PLACE TO CONTINUE", muted, 1);
            for id in 0..3u8 {
                let x = 92 + id as usize * 154;
                let active = self.spatial.active() == id;
                let tint = match id { 0 => Color { red: 61, green: 117, blue: 190 }, 1 => Color { red: 147, green: 73, blue: 178 }, _ => Color { red: 35, green: 151, blue: 137 } };
                fill_scaled(fb, Rect::new(x, 174, 140, 118), panel);
                fill_scaled(fb, Rect::new(x, 174, 140, 5), tint);
                fill_scaled(fb, Rect::new(x + 12, 190, 116, 62), tint);
                if active { outline_scaled(fb, Rect::new(x - 2, 172, 144, 122), accent); }
                let name = super::spatial_workspace::SpatialWorkspace::info(id).map(|w| w.name).unwrap_or("SPACE");
                text_scaled(fb, x + 14, 266, name, text, 1);
            }
            text_scaled(fb, 236, 330, "CTRL + ALT + ARROWS TO TRAVEL", muted, 1);
            text_scaled(fb, 266, 352, "F8 CLOSES OVERVIEW", muted, 1);
        }

        if self.control_center_open {
            fill_scaled(fb, Rect::new(0, 30, DESIGN_WIDTH, 450), Color { red: 5, green: 10, blue: 19 });
            fill_scaled(fb, Rect::new(178, 82, 284, 286), panel);
            fill_scaled(fb, Rect::new(178, 82, 284, 3), accent);
            text_scaled(fb, 204, 106, "CONTROL CENTER", text, 2);
            text_scaled(fb, 204, 128, "DESKTOP APPEARANCE", muted, 1);
            fill_scaled(fb, Rect::new(204, 150, 232, 42), panel_light);
            fill_scaled(fb, Rect::new(204, 208, 232, 42), panel_light);
            fill_scaled(fb, Rect::new(204, 266, 232, 42), panel_light);
            if self.hovered == Some(HoverTarget::ThemeControl) { outline_scaled(fb, Rect::new(204, 150, 232, 42), accent); }
            if self.hovered == Some(HoverTarget::WallpaperControl) { outline_scaled(fb, Rect::new(204, 208, 232, 42), accent); }
            if self.hovered == Some(HoverTarget::IdentityControl) { outline_scaled(fb, Rect::new(204, 266, 232, 42), accent); }
            text_scaled(fb, 218, 158, "THEME", muted, 1);
            text_scaled(fb, 218, 174, self.theme.name(), text, 1);
            text_scaled(fb, 218, 216, "WALLPAPER", muted, 1);
            text_scaled(fb, 218, 232, self.wallpaper.name(), text, 1);
            text_scaled(fb, 218, 274, "IDENTITY", muted, 1);
            text_scaled(fb, 218, 290, self.identity.mode().name(), text, 1);
            text_scaled(fb, 204, 342, "F7 / ESC TO CLOSE", muted, 1);
        }

        // Notification surfaces are layered above applications, like the
        // Intelligence Feed in the Vision X prototype.
        if self.notifications.is_open() {
            super::ui::Panel::draw(fb, scale_x(370, width), scale_y(38, height),
                scale_x(262, width), scale_y(390, height), super::ui::PanelStyle {
                    fill: Color { red: 15, green: 25, blue: 43 },
                    border: Color { red: 76, green: 112, blue: 151 }, accent,
                    radius: scale_x(13, width).max(5), border_width: 1,
                });
            text_scaled(fb, 386, 54, "INTELLIGENCE FEED", text, 1);
            text_scaled(fb, 591, 54, "CLOSE", muted, 1);
            fill_scaled(fb, Rect::new(386, 76, 230, 1), panel_light);
            fill_scaled(fb, Rect::new(386, 88, 112, 28), panel_light);
            fill_scaled(fb, Rect::new(510, 88, 108, 28), panel_light);
            text_scaled(fb, 394, 98, if self.notifications.do_not_disturb() { "DND: ON" } else { "DND: OFF" }, text, 1);
            text_scaled(fb, 526, 98, "CLEAR ALL", text, 1);
            let shown = self.notifications.len().min(5);
            if shown == 0 { text_scaled(fb, 392, 150, "YOUR SPACE IS QUIET", muted, 1); }
            for index in 0..shown {
                if let Some(item) = self.notifications.get(index) {
                    let y = 130 + index * 52;
                    fill_scaled(fb, Rect::new(386, y, 230, 46), panel_light);
                    fill_scaled(fb, Rect::new(386, y, 3, 46), match item.priority {
                        super::notifications::Priority::Low => muted,
                        super::notifications::Priority::Normal => accent,
                        super::notifications::Priority::High => Color { red: 242, green: 174, blue: 82 },
                        super::notifications::Priority::Critical => Color { red: 238, green: 91, blue: 112 },
                    });
                    text_scaled(fb, 396, y + 6, item.title, text, 1);
                    text_scaled(fb, 396, y + 22, item.detail, muted, 1);
                    text_scaled(fb, 598, y + 16, "X", text, 1);
                }
            }
            text_scaled(fb, 390, 402, "F9 FEED  F10 QUIET MODE", muted, 1);
        } else if let Some(progress) = self.notifications.toast_progress_ms() {
            let slide = if progress < 220 { 220 - progress } else if progress > 3_350 { (progress - 3_350) * 220 / 250 } else { 0 };
            let x = 632usize.saturating_add(slide as usize);
            super::ui::Panel::draw(fb, scale_x(x.saturating_sub(264), width), scale_y(40, height),
                scale_x(264, width), scale_y(64, height), super::ui::PanelStyle {
                    fill: Color { red: 17, green: 30, blue: 51 },
                    border: Color { red: 76, green: 112, blue: 151 }, accent,
                    radius: scale_x(12, width).max(5), border_width: 1,
                });
            if let Some(item) = self.notifications.toast_notification() {
                text_scaled(fb, x.saturating_sub(250), 52, item.title, text, 1);
                text_scaled(fb, x.saturating_sub(250), 72, item.detail, muted, 1);
            }
        }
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
        if !window.visible || window.minimized || window.workspace != self.spatial.active() { return; }
        let r = window.bounds;
        fill_scaled(fb, Rect::new(r.x + 5, r.y + 7, r.width, r.height), Color { red: 7, green: 12, blue: 22 });
        fill_scaled(fb, r, Color { red: 226, green: 234, blue: 244 });
        fill_scaled(fb, Rect::new(r.x + 1, r.y + 1, r.width - 2, 30), panel);
        let palette = self.theme.palette();
        fill_scaled(fb, Rect::new(r.x + 1, r.y + 31, r.width - 2, r.height - 32), palette.window_body);
        text_scaled(fb, r.x + 14, r.y + 12, window.title, text, 1);
        fill_scaled(fb, Rect::new(r.x + r.width - 70, r.y + 7, 16, 16), panel_light);
        fill_scaled(fb, Rect::new(r.x + r.width - 48, r.y + 7, 16, 16), panel_light);
        fill_scaled(fb, Rect::new(r.x + r.width - 25, r.y + 7, 16, 16), Color { red: 205, green: 83, blue: 91 });
        fill_scaled(fb, Rect::new(r.x + r.width - 66, r.y + 14, 8, 2), muted);
        fill_scaled(fb, Rect::new(r.x + r.width - 44, r.y + 11, 8, 8), muted);
        fill_scaled(fb, Rect::new(r.x + r.width - 42, r.y + 13, 4, 4), panel_light);
        if self.hovered == Some(HoverTarget::Minimize) { fill_scaled(fb, Rect::new(r.x + r.width - 70, r.y + 7, 16, 16), accent); }
        if self.hovered == Some(HoverTarget::Maximize) { fill_scaled(fb, Rect::new(r.x + r.width - 48, r.y + 7, 16, 16), accent); }
        if self.hovered == Some(HoverTarget::Close) { fill_scaled(fb, Rect::new(r.x + r.width - 25, r.y + 7, 16, 16), Color { red: 244, green: 110, blue: 116 }); }
        fill_scaled(fb, Rect::new(r.x + r.width - 8, r.y + r.height - 8, 5, 5), accent);

        match window.app {
            AppId::Welcome => {
                text_scaled(fb, r.x + 22, r.y + 56, "WELCOME TO PARAGONOS", palette.window_ink, 2);
                text_scaled(fb, r.x + 22, r.y + 91, "YOUR SPACE. YOUR FLOW.", palette.window_muted, 1);
                fill_scaled(fb, Rect::new(r.x + 22, r.y + 116, r.width - 44, 1), palette.line);
                text_scaled(fb, r.x + 22, r.y + 137, "GRAPHICAL SHELL ONLINE", palette.window_ink, 1);
                text_scaled(fb, r.x + 22, r.y + 159, "WINDOW COMPOSITOR READY", palette.window_muted, 1);
                text_scaled(fb, r.x + 22, r.y + 181, "BUILT FOR ADAPTIVE IDENTITY", palette.window_muted, 1);
                fill_scaled(fb, Rect::new(r.x + 22, r.y + 222, 142, 34), accent);
                text_scaled(fb, r.x + 37, r.y + 235, "EXPLORE FILES", Color::WHITE, 1);
            }
            AppId::Files => self.render_file_manager(fb, r),
        }
    }

    fn render_file_manager(&self, fb: &mut Framebuffer<'_>, r: Rect) {
        let palette = self.theme.palette();
        let ink = palette.window_ink;
        let muted = palette.window_muted;
        let line = palette.line;
        let row_bg = palette.row;
        text_scaled(fb, r.x + 16, r.y + 48, "LOCATION", muted, 1);
        fill_scaled(fb, Rect::new(r.x + 14, r.y + 64, 382, 22), row_bg);
        let path = self.files.path_text();
        text_scaled(fb, r.x + 22, r.y + 72, path, ink, 1);
        fill_scaled(fb, Rect::new(r.x + 210, r.y + 92, 1, r.height.saturating_sub(105)), line);
        text_scaled(fb, r.x + 16, r.y + 96, "NAME", muted, 1);
        text_scaled(fb, r.x + 226, r.y + 96, "PREVIEW", muted, 1);
        if self.files.editor_open() {
            fill_scaled(fb, Rect::new(r.x + 14, r.y + 96, r.width - 28, r.height - 148), row_bg);
            text_scaled(fb, r.x + 22, r.y + 106, "TEXT EDITOR  |  ASCII  |  512 BYTE LIMIT", muted, 1);
            for line_index in 0..7 {
                if let Some(line_text) = self.files.editor_visible_line(line_index) {
                    text_scaled(fb, r.x + 22, r.y + 126 + line_index * 17, line_text, ink, 1);
                }
            }
            let (cursor_row, cursor_column) = self.files.editor_cursor_position();
            if cursor_row < 7 && cursor_column < 48 {
                fill_scaled(fb, Rect::new(r.x + 22 + cursor_column * 8, r.y + 125 + cursor_row * 17, 1, 12), self.theme.palette().accent);
            }
            text_scaled(fb, r.x + 16, r.y + r.height - 42, "ARROWS MOVE  HOME/END  DEL  CTRL+S SAVE", muted, 1);
        } else {
            let count = self.files.entry_count().min(7);
            for row in 0..count {
                let index = self.files.visible_index(row);
                let y = r.y + 116 + row * 22;
                if index == self.files.selected() || self.hovered == Some(HoverTarget::FileRow(index)) {
                    fill_scaled(fb, Rect::new(r.x + 14, y - 3, 188, 19), row_bg);
                    if self.hovered == Some(HoverTarget::FileRow(index)) {
                        fill_scaled(fb, Rect::new(r.x + 14, y - 3, 3, 19), self.theme.palette().accent);
                    }
                }
                if let Some(entry) = self.files.entry(index) {
                    let label = core::str::from_utf8(entry).unwrap_or("?");
                    text_scaled(fb, r.x + 22, y, label, ink, 1);
                }
            }
            if count == 0 { text_scaled(fb, r.x + 22, r.y + 122, "EMPTY FOLDER", muted, 1); }
            if let Some(preview) = self.files.preview_text() {
                for (line_index, line_text) in preview.lines().take(5).enumerate() {
                    text_scaled(fb, r.x + 226, r.y + 122 + line_index * 20, line_text, ink, 1);
                }
            } else { text_scaled(fb, r.x + 226, r.y + 122, "SELECT A FILE", muted, 1); }
            text_scaled(fb, r.x + 16, r.y + r.height - 42, "E EDIT  N FILE  D FOLDER  DEL", muted, 1);
        }
        text_scaled(fb, r.x + 16, r.y + r.height - 24, self.files.status(), muted, 1);
    }
}

/// Return a smoothly interpolated point on Orbit Deck's decorative path.
/// Coordinates are expressed in the 640x480 desktop design space.
fn orbit_position(phase_ms: u32) -> (usize, usize) {
    const POINTS: [(i32, i32); 8] = [
        (320, 151), (416, 190), (455, 280), (416, 365),
        (320, 390), (224, 365), (185, 280), (224, 190),
    ];
    let phase = phase_ms % 1_600;
    let segment = (phase / 200) as usize;
    let fraction = (phase % 200) as i64;
    let from = POINTS[segment];
    let to = POINTS[(segment + 1) % POINTS.len()];
    let x = from.0 as i64 + (to.0 - from.0) as i64 * fraction / 200;
    let y = from.1 as i64 + (to.1 - from.1) as i64 * fraction / 200;
    (x.max(0) as usize, y.max(0) as usize)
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

fn outline_scaled(fb: &mut Framebuffer<'_>, rect: Rect, color: Color) {
    fill_scaled(fb, Rect::new(rect.x, rect.y, rect.width, 2), color);
    fill_scaled(fb, Rect::new(rect.x, rect.y + rect.height.saturating_sub(2), rect.width, 2), color);
    fill_scaled(fb, Rect::new(rect.x, rect.y, 2, rect.height), color);
    fill_scaled(fb, Rect::new(rect.x + rect.width.saturating_sub(2), rect.y, 2, rect.height), color);
}

fn draw_app_tile(fb: &mut Framebuffer<'_>, rect: Rect, label: &str, icon: Color, text: Color) {
    let tile = scaled_rect(rect, fb.width(), fb.height());
    super::ui::AppCard::draw(
        fb, tile.x, tile.y, tile.width, tile.height, icon, label, text, false,
    );
}

/// Exercise the desktop-facing notification controls and delivery policy.
pub fn notification_interaction_self_test() -> bool {
    let mut desktop = Desktop::new();
    let first = desktop.notify(
        "TEST", "Notification test", "Verify the native notification feed.",
        super::notifications::Priority::Normal,
    );
    if first == 0 || desktop.notification_count() != 1
        || desktop.unread_notification_count() != 1 { return false; }

    // F9 opens the feed and marks its current entries as read.
    if !desktop.handle_key(67, true) || !desktop.notifications.is_open()
        || desktop.unread_notification_count() != 0 { return false; }
    if !desktop.handle_key(1, true) || desktop.notifications.is_open() { return false; }

    // F10 enables quiet mode: ordinary notices remain stored but do not toast.
    if !desktop.handle_key(68, true) || !desktop.notifications.do_not_disturb() { return false; }
    // The first notification's toast is still active. Let it expire before
    // checking that DND suppresses a newly published ordinary notification.
    if !desktop.notifications.advance(3_600)
        || desktop.notifications.toast_progress_ms().is_some() { return false; }
    desktop.notify(
        "TEST", "Quiet notification", "Stored without interrupting the user.",
        super::notifications::Priority::Normal,
    );
    if desktop.notifications.toast_progress_ms().is_some() { return false; }

    // Critical notices are still delivered while quiet mode is active.
    desktop.notify(
        "SYSTEM", "Critical notification", "Urgent system attention required.",
        super::notifications::Priority::Critical,
    );
    if desktop.notifications.toast_progress_ms().is_none()
        || desktop.notifications.toast_notification().map(|item| item.title)
            != Some("Critical notification") { return false; }

    desktop.handle_key(67, true);
    if !desktop.notifications.is_open() { return false; }
    desktop.notifications.clear();
    desktop.notification_count() == 0 && desktop.unread_notification_count() == 0
}

/// Verify hover state transitions and wheel routing without touching hardware.
pub fn advanced_interaction_self_test() -> bool {
    let mut desktop = Desktop::new();
    if !desktop.pointer_hover(12, 8, DESIGN_WIDTH, DESIGN_HEIGHT) { return false; }
    if desktop.pointer_hover(12, 8, DESIGN_WIDTH, DESIGN_HEIGHT) { return false; }
    if !desktop.handle_key(62, true) { return false; }
    if !desktop.pointer_hover(220, 180, DESIGN_WIDTH, DESIGN_HEIGHT) { return false; }
    if !desktop.handle_key(1, true) { return false; }
    if !desktop.handle_key(60, true) { return false; }
    if !desktop.pointer_scroll(-1) { return false; }
    if !desktop.handle_key(65, true) || !desktop.control_center_open { return false; }
    if !desktop.handle_pointer(PointerEvent::press(220, 170), DESIGN_WIDTH, DESIGN_HEIGHT)
        || desktop.theme != Theme::Light { return false; }
    if !desktop.handle_key(65, true) || desktop.control_center_open { return false; }
    let _ = desktop.handle_key(56, true); // modifier state is recorded even when not consumed
    if !desktop.handle_key(15, true) || desktop.active_title() != Some("WELCOME TO PARAGONOS") { return false; }
    let _ = desktop.handle_key(56, false);
    let _ = desktop.handle_key(29, true);
    let _ = desktop.handle_key(56, true);
    if !desktop.handle_key(106, true) || desktop.spatial.active() != 1 { return false; }
    if !desktop.handle_key(66, true) || !desktop.spatial.overview_open() { return false; }
    if !desktop.handle_pointer(PointerEvent::press(320, 220), DESIGN_WIDTH, DESIGN_HEIGHT)
        || desktop.spatial.active() != 1 || desktop.spatial.overview_open() { return false; }
    if !desktop.handle_key(60, true) || desktop.active_title() != Some("FILES")
        || !desktop.advance_animations(300) { return false; }
    if !desktop.handle_key(105, true) || desktop.spatial.active() != 0
        || desktop.active_title() != Some("WELCOME TO PARAGONOS") { return false; }
    if !desktop.handle_key(106, true) || desktop.spatial.active() != 1
        || desktop.active_title() != Some("FILES") { return false; }
    true
}

/// Draw the initial desktop into a caller-owned software framebuffer.
pub fn render_default(fb: &mut Framebuffer<'_>) -> bool {
    Desktop::new().render(fb)
}

/// Advance a test transition to completion and verify that it has settled.
fn finish_test_transition(desktop: &mut Desktop, elapsed_ms: u32) -> bool {
    desktop.advance_animations(elapsed_ms) && !desktop.has_active_animations()
}

/// Verify scene composition, pointer hit testing, app launch, and window controls.
/// Each transition scenario gets a fresh desktop model so one unfinished
/// transition cannot invalidate a later, unrelated input assertion.
pub fn self_test() -> bool {
    // Granular diagnostics for the pre-render desktop self-test phase.
    SELF_TEST_STAGE.store(101, Ordering::Release);
    if !super::spatial_workspace::self_test() { return false; }
    SELF_TEST_STAGE.store(102, Ordering::Release);
    if !FileManager::self_test() { return false; }
    // Adaptive Identity is tested independently during graphics boot setup.
    // Do not run the same stack-heavy test again inside the desktop self-test:
    // the desktop test already exercises IdentityEngine through Desktop state.
    SELF_TEST_STAGE.store(103, Ordering::Release);
    SELF_TEST_STAGE.store(104, Ordering::Release);
    if !super::living_wallpaper::self_test() { return false; }
    SELF_TEST_STAGE.store(105, Ordering::Release);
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
    let initial = Desktop::new();
    if !initial.render(&mut fb) || fb.encoded_pixel_at(0, 0).unwrap_or(0) == 0 {
        return false;
    }
    SELF_TEST_STAGE.store(2, Ordering::Release);
    // Theme and wallpaper cycles update palette and wallpaper rendering.
    let mut appearance = Desktop::new();
    let before = fb.encoded_pixel_at(0, 0).unwrap_or(0);
    if !appearance.handle_key(61, true) || !appearance.handle_key(63, true)
        || !appearance.render(&mut fb)
        || fb.encoded_pixel_at(0, 0).unwrap_or(0) == before
        || !super::theme::self_test()
    { return false; }
    let theme_click = PointerEvent::press(70, 325);
    let wallpaper_click = PointerEvent::press(70, 350);
    if !appearance.handle_pointer(theme_click, DESIGN_WIDTH, DESIGN_HEIGHT)
        || !appearance.handle_pointer(wallpaper_click, DESIGN_WIDTH, DESIGN_HEIGHT)
    { return false; }

    SELF_TEST_STAGE.store(3, Ordering::Release);
    let width = DESIGN_WIDTH;
    let height = DESIGN_HEIGHT;

    // Keyboard launch and Escape-close transitions.
    let mut keyboard = Desktop::new();
    if !keyboard.handle_key(60, true)
        || keyboard.active_title() != Some("FILES")
        || !finish_test_transition(&mut keyboard, 300)
        || !keyboard.window_visible(AppId::Files)
        || !keyboard.handle_key(1, true)
        || !finish_test_transition(&mut keyboard, 220)
        || keyboard.window_visible(AppId::Files)
    {
        return false;
    }

    SELF_TEST_STAGE.store(4, Ordering::Release);
    // Keyboard launcher toggle, app selection, and Escape dismissal.
    let mut launcher = Desktop::new();
    if !launcher.handle_key(62, true) || !launcher.launcher_open
        || !launcher.render(&mut fb)
        || !launcher.handle_pointer(PointerEvent::press(240, 290), width, height)
        || launcher.launcher_open
        || launcher.active_title() != Some("FILES")
        || !finish_test_transition(&mut launcher, 300)
        || !launcher.handle_key(62, true) || !launcher.handle_key(1, true)
        || launcher.launcher_open
    {
        return false;
    }

    // Pointer hover and keyboard focus share the same Orbit Deck selection.
    let mut pointer_selection = Desktop::new();
    if !pointer_selection.handle_key(62, true)
        || !pointer_selection.pointer_hover(320, 290, width, height)
        || pointer_selection.launcher_selection != 1
        || pointer_selection.hovered != Some(HoverTarget::FilesTile)
        || !pointer_selection.pointer_hover(320, 205, width, height)
        || pointer_selection.launcher_selection != 0
        || pointer_selection.hovered != Some(HoverTarget::WelcomeTile)
    {
        return false;
    }

    // Orbit Deck continuously advances its native orbit animation while open.
    let mut orbit_animation = Desktop::new();
    if !orbit_animation.handle_key(62, true)
        || !orbit_animation.has_active_animations()
        || !orbit_animation.advance_animations(100)
        || orbit_animation.launcher_phase_ms != 100
        || orbit_position(0) == orbit_position(100)
        || !orbit_animation.render(&mut fb)
    {
        return false;
    }

    // Butterfly-to-deck expansion and reverse contraction are both timed.
    let mut launcher_motion = Desktop::new();
    if !launcher_motion.handle_key(62, true)
        || launcher_motion.launcher_progress_ms != 0
        || !launcher_motion.advance_animations(130)
        || launcher_motion.launcher_progress_ms != 130
        || !launcher_motion.render(&mut fb)
        || !launcher_motion.handle_key(1, true)
        || !launcher_motion.advance_animations(65)
        || launcher_motion.launcher_progress_ms != 65
        || !launcher_motion.advance_animations(100)
        || launcher_motion.launcher_progress_ms != 0
        || launcher_motion.has_active_animations()
    {
        return false;
    }

    // Orbit Deck keyboard selection and Enter launch.
    let mut orbit_keys = Desktop::new();
    if !orbit_keys.handle_key(62, true)
        || !orbit_keys.handle_key(106, true)
        || orbit_keys.launcher_selection != 1
        || !orbit_keys.handle_key(28, true)
        || orbit_keys.launcher_open
        || orbit_keys.active_title() != Some("FILES")
        || !finish_test_transition(&mut orbit_keys, 300)
    {
        return false;
    }

    SELF_TEST_STAGE.store(5, Ordering::Release);
    // Launcher rail click and animated close.
    let mut pointer = Desktop::new();
    if !pointer.handle_pointer(PointerEvent::press(80, 190), width, height)
        || !finish_test_transition(&mut pointer, 300)
        || !pointer.window_visible(AppId::Files)
        || pointer.active_title() != Some("FILES")
    {
        return false;
    }
    let close_x = 194 + 414 - 25 + 4;
    let close_y = 98 + 7 + 4;
    if !pointer.handle_pointer(PointerEvent::press(close_x, close_y), width, height)
        || !finish_test_transition(&mut pointer, 220)
        || pointer.window_visible(AppId::Files)
    {
        return false;
    }

    SELF_TEST_STAGE.store(5, Ordering::Release);
    // Welcome call-to-action launches Files.
    let mut welcome = Desktop::new();
    if !welcome.handle_pointer(PointerEvent::press(230, 320), width, height)
        || !finish_test_transition(&mut welcome, 300)
        || !welcome.window_visible(AppId::Files)
    {
        return false;
    }

    SELF_TEST_STAGE.store(6, Ordering::Release);
    // Minimize and restore through the dock, then exercise drag/maximize/resize.
    let mut desktop = Desktop::new();
    if !desktop.handle_pointer(PointerEvent::press(80, 190), width, height)
        || !finish_test_transition(&mut desktop, 300)
        || !desktop.window_visible(AppId::Files)
    {
        return false;
    }
    if !desktop.handle_pointer(
        PointerEvent::press(194 + 414 - 62, 98 + 15), width, height,
    ) || !finish_test_transition(&mut desktop, 260)
        || desktop.window_visible(AppId::Files)
    {
        return false;
    }
    if !desktop.handle_pointer(PointerEvent::press(348, 454), width, height)
        || !finish_test_transition(&mut desktop, 300)
        || !desktop.window_visible(AppId::Files)
    {
        return false;
    }

    SELF_TEST_STAGE.store(7, Ordering::Release);
    let old_x = desktop.windows[1].bounds.x;
    let old_y = desktop.windows[1].bounds.y;
    if !desktop.handle_pointer(PointerEvent::press(old_x + 40, old_y + 15), width, height)
        || !desktop.pointer_move(old_x + 60, old_y + 35, width, height, true)
        || desktop.windows[1].bounds.x <= old_x
    {
        return false;
    }
    desktop.pointer_release();

    SELF_TEST_STAGE.store(8, Ordering::Release);
    let restore_bounds = desktop.windows[1].bounds;
    if !desktop.handle_pointer(
        PointerEvent::press(restore_bounds.x + restore_bounds.width - 40,
            restore_bounds.y + 15), width, height,
    ) || !finish_test_transition(&mut desktop, 360)
        || !desktop.windows[1].maximized
    {
        return false;
    }
    if !desktop.handle_pointer(PointerEvent::press(162 + 470 - 40, 38 + 15), width, height)
        || !finish_test_transition(&mut desktop, 320)
        || desktop.windows[1].maximized
        || desktop.windows[1].bounds != restore_bounds
    {
        return false;
    }

    SELF_TEST_STAGE.store(9, Ordering::Release);
    let r = desktop.windows[1].bounds;
    if !desktop.handle_pointer(
        PointerEvent::press(r.x + r.width - 7, r.y + r.height - 7), width, height,
    ) || !desktop.pointer_move(DESIGN_WIDTH - 10, 420, width, height, true)
        || desktop.windows[1].bounds.width <= r.width
    {
        return false;
    }
    desktop.pointer_release();

    SELF_TEST_STAGE.store(10, Ordering::Release);
    let passed = !desktop.handle_pointer(
        PointerEvent::press(usize::MAX, usize::MAX), width, height,
    );
    if passed { SELF_TEST_STAGE.store(0, Ordering::Release); }
    passed
}
