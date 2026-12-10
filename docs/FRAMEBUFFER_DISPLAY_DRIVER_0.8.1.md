# ParagonOS 0.8.1 — Framebuffer and Display Driver

## Delivered

- `DisplayConfig` describes width, height, stride (in 32-bit pixels), and
  XRGB8888/XBGR8888 pixel format.
- Checked pixel-count arithmetic rejects zero dimensions, undersized stride,
  and multiplication overflow.
- `DisplayDevice::attach` accepts a platform-mapped framebuffer pointer and
  rejects null or unaligned addresses.
- Pixel writes and clears use volatile stores so writes reach device-visible
  memory rather than being optimized away.
- `present` copies a completed software framebuffer to the display and checks
  dimensions and pixel-format compatibility. Padding at the end of each scanline
  is not overwritten.
- Boot-time tests cover geometry validation, pixel writes, clipping by bounds,
  scanline padding, and presentation from the 0.8.0 software framebuffer.

## Platform contract and scope boundary

The platform layer must discover the framebuffer, map its physical range into
the kernel address space, and reserve the backing pages so the physical frame
allocator cannot reuse them. The unsafe `attach` call is only valid after those
steps have succeeded. This milestone intentionally does not guess a physical
address or write to an arbitrary RAM range.

The current QEMU `virt` direct-kernel boot path does not hand the kernel a
framebuffer descriptor, and the existing QEMU smoke test is serial-only. CI
therefore tests the driver against ordinary memory. Device-tree/firmware
framebuffer discovery, physical mapping/reservation, and visible QEMU display
output are not claimed as complete in 0.8.1.
