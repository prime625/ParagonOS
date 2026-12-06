# ParagonOS

**Version 0.0.2 — Exception and Memory Foundations**

ParagonOS is a proprietary, mobile-first operating-system research project targeting ARM64 (AArch64).
This milestone continues the freestanding Rust kernel that successfully booted on QEMU's generic
ARM64 `virt` machine in version 0.0.1.

## What's new in 0.0.2

- Installs an AArch64 exception vector table in `VBAR_EL1`.
- Adds a fatal exception reporter for exceptions routed to the vector table.
- Reports basic CPU state (`CurrentEL`, `MIDR_EL1`, and `MPIDR_EL1`).
- Adds a bootstrap 4 KiB physical-frame bump allocator for the QEMU `virt` RAM map.
- Keeps the GitHub Actions workflow under `.github/workflows/`.

## Build and test

GitHub Actions builds the `aarch64-unknown-none` kernel and boots it in QEMU.
Open the repository's **Actions** tab after pushing the files.

Expected serial output includes:

```text
PARAGONOS KERNEL INITIALIZED
[ OK ] Exception vectors installed
[ OK ] CPU information read
[ OK ] Bootstrap physical memory allocator ready
[ OK ] Allocated bootstrap frame
```

The QEMU smoke test intentionally terminates the emulator after a short timeout.
A timeout message from QEMU is expected if the success marker appeared first.

## Important scope and limitations

This remains a kernel bring-up project, not a usable phone OS.

- The allocator is a simple monotonic bootstrap allocator: it does not free frames.
- The memory map is specifically for QEMU `virt` with 512 MiB RAM (`0x40000000` through `0x60000000`).
- The kernel currently assumes entry at EL1 with the MMU disabled, matching the tested QEMU direct-kernel boot configuration.
- The exception table is installed at EL1. It is not yet a complete context-switching exception subsystem.
- No MMU page tables, userspace, scheduler, filesystem, graphics, touchscreen, cellular, audio, networking, or physical-phone boot support exists yet.

Do not treat this build as safe to boot on a physical phone. Real devices need a supported boot chain,
device tree, memory map, and device-specific drivers.

## Source policy

The project is proprietary. See `LICENSE`. Review every future third-party dependency and its license
before incorporating it into a closed-source distribution.
