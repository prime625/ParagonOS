# ParagonOS 0.8.0 — Graphics Foundation

## Delivered

- Allocation-free framebuffer view over caller-owned `u32` pixel memory.
- Explicit XRGB8888 and XBGR8888 pixel encodings.
- Width, height, and padded stride validation with checked size arithmetic.
- Bounds-checked pixel writes.
- Clear, clipped rectangle fill, and integer Bresenham line drawing.
- Boot-time tests for encoding, clipping, out-of-range coordinates, padded
  scanlines, and invalid framebuffer layouts.

## Deliberate scope boundary

This milestone does not initialize a display controller, discover a firmware
framebuffer, map display MMIO, or present pixels on a physical/QEMU display.
The framebuffer is currently a software rendering target over memory supplied
by a future display backend. Display discovery, hardware memory mapping, and
presentation are reserved for 0.8.1.
