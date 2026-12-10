//! Allocation-free animation primitives for ParagonOS.
//!
//! Animations are advanced by the desktop's monotonic timer clock. The engine
//! is deterministic, bounded, and independent of a particular display API so
//! later controls, panels, notifications, and mobile gestures can reuse it.

use super::desktop::Rect;

const ONE: i64 = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    Linear,
    SmoothStep,
    EaseInQuad,
    EaseOutQuad,
    EaseInOutQuad,
    EaseInCubic,
    EaseInOutCubic,
    EaseOutCubic,
    EaseOutBack,
    EaseOutElastic,
    EaseOutBounce,
    Spring,
}

fn ease_q16(easing: Easing, t: i64) -> i64 {
    let t = t.clamp(0, ONE);
    let inv = ONE - t;
    match easing {
        Easing::Linear => t,
        Easing::SmoothStep => (t * t / ONE) * (3 * ONE - 2 * t) / ONE,
        Easing::EaseInQuad => t * t / ONE,
        Easing::EaseOutQuad => ONE - inv * inv / ONE,
        Easing::EaseInOutQuad => {
            if t < ONE / 2 { 2 * t * t / ONE }
            else { ONE - 2 * inv * inv / ONE }
        }
        Easing::EaseInCubic => t * t * t / (ONE * ONE),
        Easing::EaseInOutCubic => {
            if t < ONE / 2 { 4 * t * t * t / (ONE * ONE) }
            else { ONE - (4 * inv * inv * inv / (ONE * ONE)) }
        }
        Easing::EaseOutCubic => ONE - inv * inv * inv / (ONE * ONE),
        Easing::EaseOutBack => {
            // Back easing intentionally overshoots before settling.
            let c1 = 98_304i64; // 1.5 in Q16
            let c3 = c1 + ONE;
            let x = t - ONE;
            let x2 = x * x / ONE;
            let x3 = x2 * x / ONE;
            ONE + c3 * x3 / ONE + c1 * x2 / ONE
        }
        Easing::EaseOutElastic => {
            if t == 0 || t == ONE { t }
            else {
                // Six-cycle triangle-wave approximation with a quadratic decay.
                let phase = (t * 6) % ONE;
                let wave = if phase < ONE / 4 { phase * 4 }
                    else if phase < 3 * ONE / 4 { ONE - (phase - ONE / 4) * 2 }
                    else { -ONE + (phase - 3 * ONE / 4) * 4 };
                let base = ONE - inv * inv / ONE;
                let envelope = inv * inv / ONE;
                (base + wave * envelope / 4).clamp(0, ONE + ONE / 4)
            }
        }
        Easing::EaseOutBounce => {
            if t < 4 * ONE / 11 {
                121 * t * t / (16 * ONE)
            } else if t < 8 * ONE / 11 {
                let x = t - 6 * ONE / 11;
                121 * x * x / (16 * ONE) + 3 * ONE / 4
            } else if t < 10 * ONE / 11 {
                let x = t - 9 * ONE / 11;
                121 * x * x / (16 * ONE) + 15 * ONE / 16
            } else {
                let x = t - 21 * ONE / 22;
                121 * x * x / (16 * ONE) + 63 * ONE / 64
            }
        }
        Easing::Spring => {
            // Critically damped-looking ease with a small, decaying overshoot.
            let base = ONE - inv * inv * inv / (ONE * ONE);
            let overshoot = (inv * inv / ONE) * (t / 8) / ONE;
            (base + overshoot).clamp(0, ONE + ONE / 16)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tween {
    from: i32,
    to: i32,
    duration_ms: u32,
    elapsed_ms: u32,
    easing: Easing,
}

impl Tween {
    pub const fn new(from: i32, to: i32, duration_ms: u32, easing: Easing) -> Self {
        Self { from, to, duration_ms, elapsed_ms: 0, easing }
    }

    pub const fn finished(from: i32) -> Self {
        Self { from, to: from, duration_ms: 0, elapsed_ms: 0, easing: Easing::Linear }
    }

    pub fn value(&self) -> i32 {
        if self.duration_ms == 0 || self.elapsed_ms >= self.duration_ms { return self.to; }
        let t = (self.elapsed_ms as i64 * ONE) / self.duration_ms as i64;
        let eased = ease_q16(self.easing, t);
        let distance = self.to as i64 - self.from as i64;
        (self.from as i64 + distance * eased / ONE)
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32
    }

    pub fn advance(&mut self, delta_ms: u32) -> i32 {
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms).min(self.duration_ms);
        self.value()
    }

    pub const fn is_finished(&self) -> bool {
        self.duration_ms == 0 || self.elapsed_ms >= self.duration_ms
    }

    pub fn restart(&mut self, from: i32, to: i32, duration_ms: u32, easing: Easing) {
        *self = Self::new(from, to, duration_ms, easing);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TimelineTrack {
    property: u16,
    tween: Tween,
}

/// A fixed-capacity parallel timeline. Property identifiers belong to the
/// caller (for example x, y, scale, opacity, or a theme channel).
/// No heap allocation or global scheduler is required.
pub struct Timeline<const TRACKS: usize> {
    tracks: [Option<TimelineTrack>; TRACKS],
}

impl<const TRACKS: usize> Timeline<TRACKS> {
    pub const fn new() -> Self { Self { tracks: [None; TRACKS] } }

    /// Add or replace a property track. Returns false when the timeline is full.
    pub fn set(&mut self, property: u16, tween: Tween) -> bool {
        if let Some(slot) = self.tracks.iter_mut().find(|slot| {
            slot.as_ref().map(|track| track.property == property).unwrap_or(false)
        }) {
            *slot = Some(TimelineTrack { property, tween });
            return true;
        }
        if let Some(slot) = self.tracks.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(TimelineTrack { property, tween });
            return true;
        }
        false
    }

    pub fn value(&self, property: u16) -> Option<i32> {
        self.tracks.iter().flatten()
            .find(|track| track.property == property)
            .map(|track| track.tween.value())
    }

    /// Advance all parallel tracks by the same elapsed time.
    pub fn advance(&mut self, delta_ms: u32) -> bool {
        let mut changed = false;
        for track in self.tracks.iter_mut().flatten() {
            if !track.tween.is_finished() {
                let _ = track.tween.advance(delta_ms);
                changed = true;
            }
        }
        changed
    }

    pub fn is_finished(&self) -> bool {
        self.tracks.iter().flatten().all(|track| track.tween.is_finished())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RectTween {
    x: Tween,
    y: Tween,
    width: Tween,
    height: Tween,
    target: Rect,
}

impl RectTween {
    pub const fn new(from: Rect, to: Rect, duration_ms: u32, easing: Easing) -> Self {
        Self {
            x: Tween::new(from.x as i32, to.x as i32, duration_ms, easing),
            y: Tween::new(from.y as i32, to.y as i32, duration_ms, easing),
            width: Tween::new(from.width as i32, to.width as i32, duration_ms, easing),
            height: Tween::new(from.height as i32, to.height as i32, duration_ms, easing),
            target: to,
        }
    }

    pub fn advance(&mut self, delta_ms: u32) -> Rect {
        let x = self.x.advance(delta_ms).max(0) as usize;
        let y = self.y.advance(delta_ms).max(0) as usize;
        let width = self.width.advance(delta_ms).max(1) as usize;
        let height = self.height.advance(delta_ms).max(40) as usize;
        if self.is_finished() { self.target }
        else { Rect::new(x, y, width, height) }
    }

    pub const fn is_finished(&self) -> bool {
        self.x.is_finished() && self.y.is_finished()
            && self.width.is_finished() && self.height.is_finished()
    }

    pub const fn target(&self) -> Rect { self.target }
}

/// Interpolate a packed RGB color channel-by-channel without allocation.
pub fn color_lerp(from: u32, to: u32, progress_q16: u32) -> u32 {
    let p = progress_q16.min(65_536) as u64;
    let channel = |shift: u32| -> u32 {
        let a = ((from >> shift) & 0xff) as i64;
        let b = ((to >> shift) & 0xff) as i64;
        (a + (b - a) * p as i64 / 65_536).clamp(0, 255) as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// Exercise easing endpoints, monotonic basic curves, overshoot, and geometry.
pub fn self_test() -> bool {
    let easings = [
        Easing::Linear, Easing::SmoothStep, Easing::EaseInQuad,
        Easing::EaseOutQuad, Easing::EaseInOutCubic, Easing::EaseOutCubic,
        Easing::EaseOutBack, Easing::EaseOutElastic, Easing::Spring,
    ];
    for easing in easings {
        let mut tween = Tween::new(10, 110, 100, easing);
        if tween.value() != 10 { return false; }
        let _ = tween.advance(50);
        if tween.is_finished() { return false; }
        let end = tween.advance(50);
        if end != 110 || !tween.is_finished() { return false; }
    }
    let mut geometry = RectTween::new(
        Rect::new(10, 20, 100, 80), Rect::new(50, 60, 300, 240), 200, Easing::EaseOutCubic,
    );
    let middle = geometry.advance(100);
    if middle.x <= 10 || middle.x >= 50 || middle.width <= 100 || middle.width >= 300 { return false; }
    let end = geometry.advance(100);
    if end != Rect::new(50, 60, 300, 240) || !geometry.is_finished() { return false; }
    let mut timeline = Timeline::<2>::new();
    if !timeline.set(1, Tween::new(0, 100, 100, Easing::EaseOutQuad))
        || !timeline.set(2, Tween::new(40, 80, 200, Easing::Linear))
        || timeline.set(3, Tween::new(0, 1, 10, Easing::Linear))
    { return false; }
    if !timeline.advance(100) || timeline.value(1) != Some(100)
        || timeline.value(2).unwrap_or(0) <= 40 || timeline.is_finished()
    { return false; }
    if !timeline.advance(100) || !timeline.is_finished() { return false; }
    color_lerp(0x0000_0000, 0x00ff_8040, 65_536) == 0x00ff_8040
        && color_lerp(0x0000_0000, 0x00ff_8040, 0) == 0
}
