# ParagonOS

**ParagonOS 0.0.1 — First Boot**

A proprietary, mobile-first operating-system research project targeting ARM64 (AArch64).
This milestone is a tiny freestanding kernel intended to boot under QEMU's `virt` machine.
It is not yet a smartphone-ready operating system.

## Current milestone

- Freestanding Rust kernel (`no_std`, `no_main`)
- AArch64 startup assembly and linker script
- PL011 UART output on QEMU `virt`
- GitHub Actions build and emulator smoke test

## Build locally (optional)

Install Rust and QEMU, then:

```sh
rustup target add aarch64-unknown-none
cargo build --release --target aarch64-unknown-none
qemu-system-aarch64 -M virt -cpu cortex-a57 -nographic -monitor none \
  -kernel target/aarch64-unknown-none/release/paragonos
```

The kernel should print `PARAGONOS KERNEL INITIALIZED`.

## GitHub workflow

The workflow is at `.github/workflows/build.yml`. Push the repository contents to GitHub
and open **Actions** to inspect the build. On success, download the `paragonos-0.0.1`
artifact. It contains the ELF kernel and the emulator boot log.

## Important limitations

This is a first-boot proof of concept, not a complete OS. It does not yet implement
virtual memory, scheduling, userspace, a filesystem, touchscreen, graphics, audio,
networking, power management, or physical-phone boot support.

The first QEMU target is the generic ARM64 `virt` platform. Real phones require
device-specific boot-chain work, device trees, and hardware drivers.

## Project status

Version: `0.0.1`  
Architecture: AArch64  
Kernel approach: planned microkernel; current milestone is a minimal kernel bring-up  
Source license: proprietary; see `LICENSE`.
