# ParagonOS 1.1.1 — Playful native UI components

This milestone introduces a small, allocation-free component layer in
`src/graphics/ui.rs` for native software-rendered panels, buttons, application
cards, and icon containers. The desktop's application tiles now use the shared
`AppCard` component rather than drawing their background and icon separately.

The components use opaque framebuffer colors and rounded geometry. The visual
language is glass-inspired, but this milestone does not implement alpha
compositing, blur, shadows with fractional opacity, CSS, or GPU acceleration.
All component drawing is clipped by the framebuffer's existing primitives.
A boot-time self-test exercises each component on a padded framebuffer.

## Scope

- `Panel`: rounded surface, border and optional accent strip.
- `Button`: normal/hovered fill and top edge highlight.
- `AppCard`: reusable app tile with icon container and label.
- `IconContainer`: rounded icon background with a subtle top highlight.
- No heap allocation or runtime browser dependency.
