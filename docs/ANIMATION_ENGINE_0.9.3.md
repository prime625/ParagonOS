# ParagonOS 0.9.3 — Animation and Transition Engine

## Delivered

- Allocation-free scalar tweens with explicit duration, elapsed time, restart,
  endpoint guarantees, and deterministic advancement.
- Fixed-point easing: linear, smooth-step, quadratic, cubic, back, elastic, and
  spring-like curves. Fixed-point math avoids requiring floating-point state
  in the animation engine and makes tests repeatable.
- Rectangle tweens that interpolate position and size together.
- Fixed-capacity parallel timelines that animate arbitrary caller-defined property IDs.
- Packed RGB color interpolation for future theme, accent, and visual-state
  transitions.
- Timer-driven desktop animation updates at the existing 100 Hz timer rate.
- Animated window opening, closing, minimizing, maximizing, and restoring.
- Boot self-tests for easing endpoints, intermediate values, geometry, and
  color interpolation.

## Architecture

`src/graphics/animation.rs` is independent of the display backend. Its bounded
primitives can be reused by future UI components. `Desktop` owns the small
number of active window transitions, while the existing framebuffer renderer
continues to render the current interpolated window geometry. The main input
loop advances animations from monotonic physical-timer ticks and presents a
new frame only when an animation or input event changes the scene.

## Current limits

This milestone is a foundation, not a claim that every visual effect is already
implemented. The current renderer animates window geometry; it does not yet
provide general alpha compositing, arbitrary rotation, GPU shaders, blur,
particle systems, or user-authored animation graphs. Those can be layered onto
the reusable tween and timeline primitives in later graphics milestones.
There is no vertical-sync guarantee on ramfb, so presentation cadence is bounded
by the 100 Hz timer and QEMU's display path.
