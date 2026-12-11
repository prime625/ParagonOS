# ParagonOS 2.1.0 — Living Wallpapers

## Overview

ParagonOS wallpapers now have a lightweight native animation layer. The
existing Deep Space, Aurora Wave, and Ember Dusk gradients remain the base;
the new renderer adds moving environmental detail without replacing those
presets or the Adaptive Identity colour system.

## Effects

- **Aurora ribbons:** three slowly moving, identity-tinted curves rendered
  with clipped integer lines.
- **Floating particles:** eighteen deterministic drifting light points.
- **Ambient glow:** a low-intensity pulse that follows the current identity
  accent colour.
- **Independent controls:** `WallpaperEffects` exposes `aurora`, `particles`,
  and `ambient_glow` booleans. `Desktop::set_wallpaper_effects` applies a
  configuration and `Desktop::wallpaper_effects` reads it back.

All effects default to enabled. Disabling all effects stops wallpaper animation
updates and leaves the underlying static wallpaper unchanged.

## Implementation constraints

- Native Rust software framebuffer; no browser, GPU, floating-point math,
  heap allocation, or external assets are required.
- Animation uses the frame delta already supplied to `Desktop::advance_animations`.
- The phase clock is bounded and wraps safely.
- Rendering uses existing clipped framebuffer primitives.
- The selected Adaptive Identity accent colours the environment.

## Verification

A boot-time self-test checks phase advancement, non-empty rendered output,
configuration read/write, and that disabling all effects prevents further
updates or drawing. GitHub Actions remains responsible for the AArch64 build
and QEMU boot verification.
