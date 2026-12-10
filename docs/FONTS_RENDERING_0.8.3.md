# ParagonOS 0.8.3 — Fonts and Rendering Engine

## Included

- Compact built-in 5x7 bitmap glyph set for A-Z, digits, and common punctuation.
- Lowercase ASCII maps to uppercase glyphs; unsupported characters render as `?`.
- Allocation-free text measurement and drawing over the existing framebuffer.
- Configurable foreground, optional cell background, integer scaling, and glyph spacing.
- Newline handling and clipping through the framebuffer's bounds-checked pixel API.
- QEMU ramfb splash now renders the product name and boot status as text.

## Scope and limitations

This is the first typography layer for boot graphics. It does not provide Unicode,
font files, kerning, bidirectional text, shaping, anti-aliasing, or a general UI
layout engine. Those belong in later graphical-environment milestones.

## Boot checks

The boot self-test checks glyph drawing, measurement, multiline layout, scaling,
and safe clipping. CI still needs to compile and boot-test the AArch64 target.
