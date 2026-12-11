# ParagonOS 1.1.2 — Orbit Deck Launcher

The desktop launcher is upgraded into Orbit Deck, a rounded spatial app
selection surface using the existing native framebuffer component system.

## Included

- Dedicated Orbit Deck overlay with the official butterfly mark.
- Rounded app cards with selected-state highlighting and decorative orbit
  markers.
- Mouse selection and launch for the existing Welcome and Files applications.
- Left/Right keyboard selection and Enter launch; Escape/F4 dismisses the deck.
- Selection state is deterministic and allocation-free.
- Boot self-tests cover keyboard selection, launch, and pointer launch.

This is a native software-rendered launcher, not a browser UI. The current
application set remains Welcome and Files; this milestone does not introduce
new userland applications, GPU compositing, or alpha transparency.
