# ParagonOS 1.0.0 — First Usable Desktop

ParagonOS 1.0.0 is the first integrated, usable desktop milestone for the
QEMU ARM64 `virt` target. It brings together the kernel, persistent ParagonFS,
RAM framebuffer, desktop compositor, input devices, launcher, file manager,
themes, adaptive identity, and persistent preferences.

## File Manager improvements
- Create a starter text file with `N`. Names are selected from
  `new-file-1.txt` through `new-file-9.txt`.
- Create a directory with `D`. Names are selected from `new-folder-1` through
  `new-folder-9`.
- Delete the selected entry with `Delete`. Files and empty directories can be
  removed; non-empty directories are rejected by ParagonFS.
- Continue to navigate with `Enter` / `Backspace`, select with `Up` / `Down`,
  and preview text files in the right pane.

The File Manager uses the existing persistent filesystem API. Operations are
bounded, allocation-free, and constrained by ParagonFS's current fixed node
and file-size limits. Starter files contain a short initial line; a full text
editor and arbitrary filename entry are not part of this release.

## Desktop capabilities
- Built-in Welcome and Files applications, launcher, dock, and Control Center.
- Window focus, dragging, resizing, maximize/restore, minimize, close, and
  animated transitions.
- Theme, wallpaper, and adaptive identity selection with persistent settings.
- Mouse hover, wheel scrolling, keyboard navigation, and `Alt+Tab`.

## Supported target and limitations
This release targets QEMU `virt`, Cortex-A57, 512 MiB RAM, AArch64, VirtIO
keyboard/mouse/block, and QEMU `ramfb`. It is not yet a production-ready OS or
a physical-device/mobile release. The filesystem is small and fixed-capacity;
there is no full text editor, arbitrary third-party application loader, USB,
audio, network stack, GPU acceleration, SMP, or mobile driver stack yet.
