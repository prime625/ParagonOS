//! ParagonOS Adaptive Identity Engine 2.0.
//!
//! Provides persistent user-selectable identities plus automatic context
//! adaptation. Identity changes are expressed as bounded accent transitions;
//! the engine is fixed-capacity, allocation-free, and front-end reusable.

use super::animation::{Easing, Tween};
use super::Color;
use core::sync::atomic::{AtomicUsize, Ordering};

static IDENTITY_SELF_TEST_STAGE: AtomicUsize = AtomicUsize::new(0);

pub fn self_test_stage() -> usize {
    IDENTITY_SELF_TEST_STAGE.load(Ordering::Acquire)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityMode {
    Adaptive,
    Calm,
    Focus,
    Creative,
    Unwind,
    Play,
    Explore,
}

impl IdentityMode {
    // Values 0..=3 are retained for compatibility with 1.x preference records.
    pub const fn index(self) -> u8 {
        match self {
            Self::Adaptive => 0, Self::Calm => 1, Self::Focus => 2,
            Self::Creative => 3, Self::Unwind => 4, Self::Play => 5,
            Self::Explore => 6,
        }
    }
    pub fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Adaptive), 1 => Some(Self::Calm),
            2 => Some(Self::Focus), 3 => Some(Self::Creative),
            4 => Some(Self::Unwind), 5 => Some(Self::Play),
            6 => Some(Self::Explore), _ => None,
        }
    }
    pub const fn next(self) -> Self {
        match self {
            Self::Adaptive => Self::Explore,
            Self::Explore => Self::Focus,
            Self::Focus => Self::Unwind,
            Self::Unwind => Self::Play,
            Self::Play => Self::Creative,
            Self::Creative => Self::Calm,
            Self::Calm => Self::Adaptive,
        }
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::Adaptive => "AUTO", Self::Calm => "CALM",
            Self::Focus => "FOCUS", Self::Creative => "CREATE",
            Self::Unwind => "UNWIND", Self::Play => "PLAY",
            Self::Explore => "EXPLORE",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Context { Explore, Focus }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile { Calm, Focus, Explore, Creative, Unwind, Play }

impl Profile {
    const fn name(self) -> &'static str {
        match self {
            Self::Calm => "CALM", Self::Focus => "FOCUS",
            Self::Explore => "EXPLORE", Self::Creative => "CREATE",
            Self::Unwind => "UNWIND", Self::Play => "PLAY",
        }
    }
    const fn accent(self) -> Color {
        match self {
            Self::Calm => Color { red: 151, green: 139, blue: 226 },
            Self::Focus => Color { red: 54, green: 174, blue: 226 },
            Self::Explore => Color { red: 75, green: 205, blue: 166 },
            Self::Creative => Color { red: 238, green: 157, blue: 82 },
            Self::Unwind => Color { red: 166, green: 126, blue: 222 },
            Self::Play => Color { red: 255, green: 112, blue: 168 },
        }
    }
}

/// Identity state. Idle time and transition duration are milliseconds.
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
            mode: IdentityMode::Adaptive, context: Context::Explore,
            profile: Profile::Explore, idle_ms: 0,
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
    /// Blend identity with the active theme rather than replacing its palette.
    pub fn accent_over(&self, base: Color) -> Color {
        let identity = self.accent();
        Color {
            red: ((identity.red as u16 * 3 + base.red as u16 * 2) / 5) as u8,
            green: ((identity.green as u16 * 3 + base.green as u16 * 2) / 5) as u8,
            blue: ((identity.blue as u16 * 3 + base.blue as u16 * 2) / 5) as u8,
        }
    }
    /// Low-intensity ambient tint used by the desktop wallpaper compositor.
    pub fn atmosphere(&self) -> Color { self.accent() }
    pub fn cycle_mode(&mut self) { self.set_mode(self.mode.next()); }
    pub fn set_mode(&mut self, mode: IdentityMode) {
        self.mode = mode;
        self.retarget();
    }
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
            IdentityMode::Unwind => Profile::Unwind,
            IdentityMode::Play => Profile::Play,
            IdentityMode::Explore => Profile::Explore,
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
    IDENTITY_SELF_TEST_STAGE.store(1, Ordering::Release);
    if identity.mode() != IdentityMode::Adaptive || identity.profile_name() != "EXPLORE" { return false; }
    IDENTITY_SELF_TEST_STAGE.store(2, Ordering::Release);
    identity.set_files_context(true);
    if identity.profile_name() != "FOCUS" { return false; }
    IDENTITY_SELF_TEST_STAGE.store(3, Ordering::Release);
    let start = identity.accent();
    let _ = identity.advance(450);
    let middle = identity.accent();
    if middle == start || middle == Profile::Focus.accent() { return false; }
    IDENTITY_SELF_TEST_STAGE.store(4, Ordering::Release);
    let _ = identity.advance(450);
    if identity.accent() != Profile::Focus.accent() { return false; }
    IDENTITY_SELF_TEST_STAGE.store(5, Ordering::Release);
    identity.set_mode(IdentityMode::Unwind);
    if identity.profile_name() != "UNWIND" { return false; }
    IDENTITY_SELF_TEST_STAGE.store(6, Ordering::Release);
    let _ = identity.advance(900);
    if identity.accent() != Profile::Unwind.accent() { return false; }
    IDENTITY_SELF_TEST_STAGE.store(7, Ordering::Release);
    identity.set_mode(IdentityMode::Play);
    let _ = identity.advance(900);
    if identity.accent() != Profile::Play.accent() { return false; }
    IDENTITY_SELF_TEST_STAGE.store(8, Ordering::Release);
    identity.set_mode(IdentityMode::Explore);
    let _ = identity.advance(900);
    if identity.accent() != Profile::Explore.accent() { return false; }
    IDENTITY_SELF_TEST_STAGE.store(9, Ordering::Release);
    identity.set_mode(IdentityMode::Creative);
    let _ = identity.advance(900);
    if identity.accent() != Profile::Creative.accent() { return false; }
    IDENTITY_SELF_TEST_STAGE.store(10, Ordering::Release);
    identity.set_mode(IdentityMode::Calm);
    let _ = identity.advance(900);
    if identity.accent() != Profile::Calm.accent() { return false; }
    IDENTITY_SELF_TEST_STAGE.store(11, Ordering::Release);
    identity.set_mode(IdentityMode::Adaptive);
    identity.set_files_context(true);
    let _ = identity.advance(900);
    if identity.accent() != Profile::Focus.accent() { return false; }
    IDENTITY_SELF_TEST_STAGE.store(12, Ordering::Release);
    let _ = identity.advance(15_000);
    if identity.profile_name() != "CALM" { return false; }
    IDENTITY_SELF_TEST_STAGE.store(13, Ordering::Release);
    identity.note_pointer_activity();
    if identity.profile_name() != "FOCUS" { return false; }
    IDENTITY_SELF_TEST_STAGE.store(14, Ordering::Release);
    let _ = identity.advance(900);
    IDENTITY_SELF_TEST_STAGE.store(15, Ordering::Release);
    let passed = IdentityMode::from_index(4) == Some(IdentityMode::Unwind)
        && IdentityMode::from_index(5) == Some(IdentityMode::Play)
        && IdentityMode::from_index(6) == Some(IdentityMode::Explore)
        && IdentityMode::from_index(7).is_none()
        && IdentityMode::Calm.index() == 1;
    if passed { IDENTITY_SELF_TEST_STAGE.store(16, Ordering::Release); }
    passed
}
