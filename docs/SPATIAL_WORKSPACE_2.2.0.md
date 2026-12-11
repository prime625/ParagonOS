# ParagonOS 2.2.0 — Spatial Workspace

## Overview

ParagonOS now provides three independent desktop spaces:

- **Home** — the default everyday space.
- **Create** — a separate space for creative work.
- **Explore** — a separate space for discovery and experimentation.

A window is associated with the workspace in which its application is opened. Switching spaces hides windows belonging to the other spaces without closing them. Returning to a space restores its visible windows and their existing window state.

## Interaction

- Select Home, Make, or Go in the workspace strip at the top of the desktop.
- Press **Ctrl+Alt+Left** or **Ctrl+Alt+Right** to travel between spaces.
- Press **F8** to open the spatial overview.
- Select one of the three overview cards to enter that space.
- Press **F8** or **Escape** to dismiss the overview.

Workspace transitions carry bounded time-based state through the desktop animation update path. The overview is rendered with the existing native software framebuffer; no browser, GPU, or heap allocation is required.

## Implementation notes

- Three fixed workspace descriptors; no dynamic allocation.
- Each desktop window stores a workspace identifier.
- Active workspace filtering is applied to window rendering and pointer targeting.
- Workspace selection and transition timing have boot-time self-tests.
- Existing application state, window bounds, theme, wallpaper, and Adaptive Identity settings remain owned by their existing subsystems.

## Scope

This milestone establishes desktop spatial organization. It does not introduce multi-monitor support, 3D scene rendering, arbitrary virtual desktops, cross-device workspace sync, or a general application-surface protocol. Workspace animation currently uses the existing 2D software compositor and is not a GPU-accelerated 3D transition.
