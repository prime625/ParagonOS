# ParagonOS 0.8.2 — Display Discovery and First Visible Output

ParagonOS 0.8.2 adds a QEMU `virt` display path using the firmware-provided
Flattened Device Tree (FDT), QEMU firmware configuration (`fw_cfg`) DMA, and
QEMU's `ramfb` device.

## Boot-time flow

1. The bare-metal QEMU `virt` boot places its FDT at the beginning of guest RAM.
2. The kernel validates the FDT header and walks its structure block to locate
   the `qemu,fw-cfg-mmio` node and its `reg` address.
3. The driver reads the fw_cfg file directory and locates `etc/ramfb`.
4. A statically reserved 640x480 XRGB8888 front buffer is configured through
   the fw_cfg DMA interface. The back buffer is rendered by the software
   graphics layer and presented through the memory-mapped display driver.
5. A geometric ParagonOS splash is drawn. Text rendering is intentionally left
   for 0.8.3.

The front and back buffers are kernel BSS allocations. Since the frame allocator
starts after `__kernel_end`, their physical pages remain reserved for the life
of the kernel. The fw_cfg MMIO base is discovered from the FDT rather than
hard-coded.

## QEMU invocation

The CI boot test adds `-device ramfb`. It uses `-display none` because hosted CI
runners are headless; the device is still configured and receives the rendered
framebuffer. For a local graphical QEMU session, use the same machine, kernel,
disk, and `-device ramfb` arguments but omit `-display none` (and use a graphical
serial console or redirect serial output separately).

This milestone targets QEMU's `ramfb` backend. It is not yet a general-purpose
physical display driver for arbitrary ARM64 boards. Other firmware/display
handoffs can be added behind the display abstraction in later milestones.


### Direct-ELF QEMU boot handoff

QEMU's direct `-kernel` ELF boot path does not provide the board FDT in x0.
The CI workflow therefore loads the generated `virt` DTB at `0x5ff00000`,
the final 1 MiB of the configured 512 MiB RAM. The boot entry uses that
address only when x0 is zero. The physical frame allocator permanently
reserves this top-of-RAM window, so the DTB cannot be handed out as a frame.
The DTB address is deliberately separate from the kernel ELF load region
starting at `0x40080000`.
