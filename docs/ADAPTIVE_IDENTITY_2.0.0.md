# ParagonOS 2.0.0 — Adaptive Identity

## Goal

ParagonOS 2.0.0 promotes Adaptive Identity from a small accent selector into
the first version of the Living Operating System experience.

## Identity modes

- **Adaptive** — automatically follows desktop context and inactivity.
- **Explore** — energetic mint identity for general desktop exploration.
- **Focus** — cyan identity selected while the Files application is active.
- **Unwind** — soft violet identity for a quieter environment.
- **Play** — vivid pink identity for a playful environment.
- **Creative** — warm orange identity.
- **Calm** — lavender identity.

The existing Calm, Focus, and Creative preference indices remain unchanged.
Explore, Unwind, and Play are stored at new indices 6, 4, and 5 respectively,
so existing version 1.x preference records remain readable.

## Visual behavior

The identity accent continues to tint interface accents. The software
wallpaper compositor also blends a restrained amount of the current identity
colour into the selected wallpaper. The blend is intentionally subtle so the
wallpaper and theme remain recognizable. Accent transitions use the existing
900 ms easing tweens.

## Engineering constraints

- Fixed-capacity state; no heap allocation.
- Existing framebuffer and software compositor.
- No browser, GPU, or external runtime dependency.
- Existing 1.x preference indices 0–3 are preserved.

## Verification

The identity self-test covers all explicit modes, mode-index compatibility,
adaptive Files context, inactivity fallback, and smooth colour transitions.
GitHub Actions remains the authority for AArch64 compilation and QEMU boot
verification; this patch must not be described as build-verified until that
workflow completes.
