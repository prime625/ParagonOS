# ParagonOS 0.5.0 — Device Driver Framework

This milestone adds a bounded device registry and a common byte-I/O interface.

- A fixed-capacity registry stores device ID, name, class, capability flags,
  and read/write operation callbacks.
- The registry is populated during single-core boot and becomes read-only
  before the scheduler starts.
- The QEMU PL011 UART is registered as `pl011-uart0`, class `serial`, with
  console/read/write capabilities.
- Device lookup is available by ID or name.
- Kernel device I/O dispatches through registered operations.
- EL0 console read/write syscalls now use the registered device interface
  instead of calling the PL011 implementation directly.
- The UART read callback is non-blocking and returns at most one input line
  per call, preserving the shell's line-oriented behavior.
- CI checks registration metadata, operation dispatch, invalid-device
  rejection, and all existing boot/userland/filesystem regressions.

## Scope limits

This is an initial single-core driver framework, not a hot-plug or SMP-safe
driver model. Registration is boot-only; there is no dynamic unload, interrupt
subscription API, DMA API, power management, device tree enumeration, driver
matching/binding, ioctl configuration ABI, or block/input/display driver yet.
The PL011 remains the only registered device. Kernel boot diagnostics still
use the low-level UART helper directly; EL0 console I/O uses the registry.
