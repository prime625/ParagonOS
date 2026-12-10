# Desktop Shell & Application Launcher — 0.9.4

ParagonOS 0.9.4 introduces the first interactive application-launcher surface
for the graphical desktop.

## Interaction

- Click the ParagonOS control in the upper-left top bar to open the launcher.
- Press F4 to toggle the launcher.
- Press Escape to dismiss the launcher while it is open.
- Select Welcome or Files to open the corresponding built-in application
  window.
- The existing F1 and F2 shortcuts remain available.

## Implementation

The launcher is part of the fixed-capacity desktop model. It is rendered by the
existing software framebuffer and text renderer, above application windows.
It uses no heap allocation and reuses the existing animated window-opening
path when an application is selected. The boot self-test checks keyboard
opening, overlay rendering, pointer selection, and dismissal.

## Current scope

This milestone launches the two built-in demo windows only. It does not yet
provide independent application processes, a discoverable app manifest,
launcher search, persistent favorites, or a settings application. Those are
separate milestones rather than capabilities claimed by this release.
