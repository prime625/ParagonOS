//! Adaptive visual identity engine.
//!
//! Selects a restrained accent identity from desktop context and interaction
//! activity, with bounded RGB transitions. It is allocation-free and can be
//! reused by other ParagonOS front ends.

use super::animation::{Easing, Tween};
use super::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityMode {
    Adaptive,
    Calm,
    Focus,
    Creative,
}

impl IdentityMode {
    pub const fn index(self) -> u8 {
        match self { Self::Adaptive => 0, Self::Calm => 1, Self::Focus => 2, Self::Creative => 3 }
    }
    pub fn from_index(index: u8) -> Option<Self> {
        match index { 0 => Some(Self::Adaptive), 1 => Some(Self::Calm), 2 => Some(Self::Focus), 3 => Some(Self::Creative), _ => None }
    }
    pub const fn next(self) -> Self {
        match self {
            Self::Adaptive => Self::Calm,
            Self::Calm => Self::Focus,
            Self::Focus => Self::Creative,
            Self::Creative => Self::Adaptive,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Adaptive => "AUTO",
            Self::Calm => "CALM",
            Self::Focus => "FOCUS",
            Self::Creative => "CREATE",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Context {
    Explore,
    Focus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile {
    Calm,
    Focus,
    Explore,
    Creative,
}

impl Profile {
    const fn name(self) -> &'static str {
        match self {
            Self::Calm => "CALM",
            Self::Focus => "FOCUS",
            Self::Explore => "EXPLORE",
            Self::Creative => "CREATE",
        }
    }

    const fn accent(self) -> Color {
        match self {
            Self::Calm => Color { red: 151, green: 139, blue: 226 },
            Self::Focus => Color { red: 54, green: 174, blue: 226 },
            Self::Explore => Color { red: 75, green: 205, blue: 166 },
            Self::Creative => Color { red: 238, green: 157, blue: 82 },
        }
    }
}

/// Adaptive identity state. Idle time and transition duration are milliseconds.
pub struct IdentityEngine {
    mode: IdentityMode,
    context: Context,
    profile: Profile,
    idle_ms: u32,
    red: Tween,
    green: Tween,
    blue: Tween,
}

impl IdentityEngine {
    pub const fn new() -> Self {
        let initial = Profile::Explore.accent();
        Self {
            mode: IdentityMode::Adaptive,
            context: Context::Explore,
            profile: Profile::Explore,
            idle_ms: 0,
            red: Tween::finished(initial.red as i32),
            green: Tween::finished(initial.green as i32),
            blue: Tween::finished(initial.blue as i32),
        }
    }

    pub const fn mode(&self) -> IdentityMode { self.mode }

    pub fn profile_name(&self) -> &'static str { self.profile.name() }

    pub fn accent(&self) -> Color {
        Color {
            red: self.red.value().clamp(0, 255) as u8,
            green: self.green.value().clamp(0, 255) as u8,
            blue: self.blue.value().clamp(0, 255) as u8,
        }
    }

    /// Blend the adaptive identity with the selected desktop theme so both
    /// systems remain visible instead of one replacing the other's palette.
    pub fn accent_over(&self, base: Color) -> Color {
        let identity = self.accent();
        Color {
            red: ((identity.red as u16 * 3 + base.red as u16 * 2) / 5) as u8,
            green: ((identity.green as u16 * 3 + base.green as u16 * 2) / 5) as u8,
            blue: ((identity.blue as u16 * 3 + base.blue as u16 * 2) / 5) as u8,
        }
    }

    /// Cycle between automatic adaptation and three explicit visual identities.
    pub fn cycle_mode(&mut self) {
        self.set_mode(self.mode.next());
    }

    pub fn set_mode(&mut self, mode: IdentityMode) {
        self.mode = mode;
        self.retarget();
    }

    /// Pointer and keyboard activity reset the idle timer while preserving the
    /// active application's context (Explore or Focus).
    pub fn note_pointer_activity(&mut self) {
        self.idle_ms = 0;
        if self.mode == IdentityMode::Adaptive { self.retarget(); }
    }

    pub fn note_keyboard_activity(&mut self) {
        self.idle_ms = 0;
        if self.mode == IdentityMode::Adaptive { self.retarget(); }
    }

    pub fn set_files_context(&mut self, files_active: bool) {
        if self.mode == IdentityMode::Adaptive {
            self.context = if files_active { Context::Focus } else { Context::Explore };
            self.retarget();
        }
    }

    /// Advance idle detection and the three synchronized accent channels.
    /// Returns true while a transition is active or when an idle threshold is crossed.
    pub fn advance(&mut self, delta_ms: u32) -> bool {
        if delta_ms == 0 { return false; }
        let was_idle = self.idle_ms >= 15_000;
        self.idle_ms = self.idle_ms.saturating_add(delta_ms).min(60_000);
        if !was_idle && self.idle_ms >= 15_000 && self.mode == IdentityMode::Adaptive {
            self.retarget();
        }
        let red_active = !self.red.is_finished();
        let green_active = !self.green.is_finished();
        let blue_active = !self.blue.is_finished();
        if red_active { let _ = self.red.advance(delta_ms); }
        if green_active { let _ = self.green.advance(delta_ms); }
        if blue_active { let _ = self.blue.advance(delta_ms); }
        red_active || green_active || blue_active || (!was_idle && self.idle_ms >= 15_000)
    }

    fn desired_profile(&self) -> Profile {
        match self.mode {
            IdentityMode::Calm => Profile::Calm,
            IdentityMode::Focus => Profile::Focus,
            IdentityMode::Creative => Profile::Creative,
            IdentityMode::Adaptive => {
                if self.idle_ms >= 15_000 { Profile::Calm }
                else if self.context == Context::Focus { Profile::Focus }
                else { Profile::Explore }
            }
        }
    }

    fn retarget(&mut self) {
        let target_profile = self.desired_profile();
        if target_profile == self.profile { return; }
        let from = self.accent();
        let to = target_profile.accent();
        self.red.restart(from.red as i32, to.red as i32, 900, Easing::EaseInOutCubic);
        self.green.restart(from.green as i32, to.green as i32, 900, Easing::EaseInOutCubic);
        self.blue.restart(from.blue as i32, to.blue as i32, 900, Easing::EaseInOutCubic);
        self.profile = target_profile;
    }
}

pub fn self_test() -> bool {
    let mut identity = IdentityEngine::new();
    if identity.mode() != IdentityMode::Adaptive || identity.profile_name() != "EXPLORE" {
        return false;
    }
    identity.set_files_context(true);
    if identity.profile_name() != "FOCUS" { return false; }
    let start = identity.accent();
    let _ = identity.advance(450);
    let middle = identity.accent();
    if middle == start || middle == Profile::Focus.accent() { return false; }
    let _ = identity.advance(450);
    if identity.accent() != Profile::Focus.accent() { return false; }
    identity.cycle_mode();
    if identity.mode() != IdentityMode::Calm || identity.profile_name() != "CALM" { return false; }
    let _ = identity.advance(900);
    if identity.accent() != Profile::Calm.accent() { return false; }
    identity.cycle_mode();
    identity.cycle_mode();
    if identity.mode() != IdentityMode::Creative { return false; }
    let _ = identity.advance(900);
    if identity.accent() != Profile::Creative.accent() { return false; }
    identity.cycle_mode();
    if identity.mode() != IdentityMode::Adaptive { return false; }
    let _ = identity.advance(900);
    identity.note_pointer_activity();
    if identity.profile_name() != "FOCUS" { return false; }
    let _ = identity.advance(900);
    if identity.accent() != Profile::Focus.accent() { return false; }
    let _ = identity.advance(15_000);
    if identity.profile_name() != "CALM" { return false; }
    identity.note_pointer_activity();
    if identity.profile_name() != "FOCUS" { return false; }
    let _ = identity.advance(900);
    identity.accent() == Profile::Focus.accent()
}
