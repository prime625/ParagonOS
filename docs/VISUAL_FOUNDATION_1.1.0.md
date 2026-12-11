# ParagonOS 1.1.0 — Playful Visual Foundation

## Included
- Adds the supplied ParagonOS butterfly artwork as a 64x64 RGB565 sprite asset.
- Draws the butterfly through the native software framebuffer with nearest-neighbour scaling and a transparent black key.
- Adds a clipped rounded-rectangle fill primitive to the framebuffer.
- Updates launcher tiles to use rounded geometry and brighter, more expressive colours.
- Adds a boot-time branding sprite/rendering self-test and CI marker.

## Architecture
The HTML concept is used as visual direction only. No browser engine, JavaScript runtime, network dependency, or Godot runtime is added to the kernel. The butterfly asset is embedded at build time and rendered by the existing native framebuffer.

## Current limitations
This is an initial visual foundation, not the complete Orbit Deck redesign. Rounded geometry is software-rendered. The current framebuffer still has no alpha blending, backdrop blur, general image decoder, GPU acceleration, or CSS effects. More advanced panels, dock, launcher layout, animated Aurora environment, and expanded Adaptive Identity visuals are future incremental milestones.

## Verification
The boot-time self-test checks that the embedded sprite has the expected size and that rendering produces visible pixels. GitHub Actions remains responsible for Rust compilation and QEMU boot verification.
