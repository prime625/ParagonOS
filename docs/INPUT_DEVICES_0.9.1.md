# ParagonOS 0.9.1 — Keyboard and Mouse Input

## Delivered

- Discovers VirtIO-MMIO input devices (VirtIO device ID 18) on the QEMU ARM64 `virt` machine.
- Identifies one keyboard and one relative mouse from their advertised event-code bitmaps.
- Configures the event queue using VirtIO-MMIO version 2 and `VIRTIO_F_VERSION_1`.
- Uses a small polling split virtqueue; input IRQ routing is intentionally deferred.
- Converts key, relative motion, and left-button events into desktop input events.
- Adds a software cursor and re-presents the desktop after interactions.
- Keyboard shortcuts: F1 = Welcome, F2 = Files, Escape = close active window, arrows = move cursor, Enter = click.

## QEMU configuration

The smoke-test VM includes `virtio-keyboard-device` and `virtio-mouse-device` alongside `ramfb` and `virtio-blk-device`. Both the primary boot and persistent-storage reboot tests provide these devices because the kernel currently requires both input devices during initialization.

## Current limitations

This is an initial QEMU-specific input implementation. It does not yet provide text-field editing, keyboard layouts, key composition, wheel scrolling, absolute tablet coordinates, USB HID, touchscreens, interrupt-driven input, hotplug, or real-device support. The UI loop runs on the single core after the boot-time scheduler/userland smoke tests complete; it is not yet a separately scheduled user-space input service.
