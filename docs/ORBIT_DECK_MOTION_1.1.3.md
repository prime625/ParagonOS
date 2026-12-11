# ParagonOS 1.1.3 — Orbit Deck Motion

Orbit Deck now has a continuously animated native presentation while the
launcher is open.

## Included

- Three orbit markers travel around a spatial path.
- Marker positions are interpolated using bounded integer arithmetic.
- The selected application card gently floats to reinforce selection.
- Animation advances from the existing desktop timer; no busy-wait or heap
  allocation is introduced.
- Launcher motion participates in the desktop animation lifecycle.
- Self-tests verify that the phase advances, orbit positions change, and the
  animated launcher still renders.

The animation uses the existing software framebuffer and native UI components.
It does not add a browser runtime, GPU dependency, alpha compositing, or new
application binaries. The launcher remains responsive to keyboard and mouse
input while its motion is active.
