# ParagonOS 0.9.0 — Initial Graphical Environment

ParagonOS 0.9.0 turns the 0.8.x framebuffer and text-rendering work into the
first kernel-rendered graphical desktop for the QEMU ARM64 `virt` target.

## Included

- Allocation-free desktop scene rendering into the existing software framebuffer.
- A wallpaper, top status bar, launcher rail, desktop identity strip, and dock.
- A fixed-capacity two-window scene with active-window ordering and visible,
  minimized, and closed states.
- Initial Welcome and Files surfaces using the existing 5x7 bitmap text renderer.
- Pointer press hit testing for launcher tiles, the Welcome action, window title
  bars, close/minimize controls, and dock shortcuts.
- QEMU `ramfb` now presents the desktop scene rather than the 0.8.2/0.8.3 boot
  splash.
- Boot self-tests cover scene rendering, Files launch, close, minimize, restore,
  and rejection of out-of-bounds pointer coordinates.

## Architecture and current limits

The desktop renderer is a software compositor with a fixed window capacity and
no heap allocation. The pointer event API is a UI-side input boundary only;
this milestone does not yet include a physical mouse, touchscreen, keyboard
focus manager, or input polling driver. The Welcome and Files windows are
kernel-rendered demonstration surfaces, not independent user processes. There
is no GPU acceleration, persistent desktop configuration, window dragging,
resize support, or production-grade window manager yet.

The CI display target remains QEMU `virt`, 640x480, XRGB8888, using `ramfb`.
A headless QEMU run can verify framebuffer setup and boot markers, but it does
not provide a human visual inspection of the desktop. Use a graphical QEMU
session to inspect the rendered layout.
