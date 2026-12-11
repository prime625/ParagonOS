# ParagonOS 0.9.8 — Advanced Mouse Interactions

## Included

- Hover target tracking with redraw only when the target changes.
- Visual hover feedback for launcher and desktop app tiles, theme and wallpaper
  controls, window controls, dock shortcuts, and file-list rows.
- VirtIO relative-wheel event translation.
- Mouse-wheel scrolling in the active Files window.
- Existing pointer capture, window dragging, and resizing remain supported.

The implementation is fixed-capacity and allocation-free. Wheel events are
currently routed to the active File Manager only; general desktop zoom and
scrollable panels are outside this milestone.
