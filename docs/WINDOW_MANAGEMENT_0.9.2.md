# ParagonOS 0.9.2 — Interactive Window Management

## Included

- Focus the window under the pointer; the focused window is composited above the other window.
- Drag a window by its title bar while holding the left mouse button.
- Resize a non-maximized window using its lower-right grip, with minimum dimensions and screen bounds.
- Maximize and restore a window while preserving its previous geometry.
- Minimize, restore from the dock, and close windows.
- Release pointer capture when the mouse button is released.
- Boot-time self-tests cover drag, resize, maximize/restore, minimize/restore, focus and close.

## Input

The existing VirtIO relative mouse driver supplies pointer motion and left-button
press/release events. The desktop loop tracks the held-button state and routes
movement to the active drag or resize operation. Keyboard shortcuts from 0.9.1
remain available.

## Scope and limitations

The window manager remains allocation-free and has a fixed capacity of two
built-in demo windows. It does not yet provide a general application surface
protocol, arbitrary window count, text-entry widgets, persistent geometry,
keyboard-driven window movement, or multi-monitor support. Those require
additional userland and display architecture.
