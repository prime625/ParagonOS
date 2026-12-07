# ParagonOS 0.0.6 — ARM64 Interrupts and Hardware Timer

ParagonOS is a proprietary, mobile-first AArch64 operating-system research project. This milestone carries forward the 0.0.4 physical frame allocator and the 0.0.5 kernel heap, then adds the first working interrupt-driven timer path for the QEMU `virt` machine.

## Included milestones

- 0.0.4: bitmap-based 4 KiB physical frame allocator and identity-mapped MMU.
- 0.0.5: 64 KiB fixed-region kernel heap with `kmalloc`/`kfree`, block splitting, coalescing, alignment and double-free checks.
- 0.0.6: AArch64 EL1 IRQ entry/return path, GICv2 setup for QEMU `virt`, and the ARM generic physical timer at 100 Hz.

## 0.0.6 details

- The current-EL/SPx IRQ vector now enters a dedicated assembly routine.
- The routine saves x0-x30 in a 16-byte-aligned 256-byte stack frame, calls the Rust IRQ dispatcher, restores registers, and returns with `eret`.
- The QEMU `virt` GICv2 distributor and CPU interface are initialized; their 0x08000000 MMIO region is mapped as Device memory in the identity map.
- Physical timer PPI interrupt ID 30 is enabled.
- `CNTFRQ_EL0` determines the timer frequency; `CNTP_TVAL_EL0` schedules a 100 Hz periodic interrupt.
- The IRQ handler acknowledges the GIC, rearms the timer, increments an atomic tick counter, and sends end-of-interrupt.
- The boot test waits for at least three actual timer interrupts before reporting success.

## Target and limitations

This is specifically for QEMU `virt` with the current GICv2-compatible configuration and 512 MiB RAM map. It is not yet a portable interrupt-controller layer and is not ready for physical phones or arbitrary ARM64 boards. Other exception classes still report and halt. The IRQ path is a foundation for scheduling, not yet a preemptive task scheduler. The heap remains a fixed 64 KiB region.

The simple spinlocks in the frame and heap allocators are not yet IRQ-safe or SMP-safe. Do not call those allocator functions from interrupt context. The timer IRQ handler deliberately avoids heap operations and UART printing.

## Expected additional boot markers

```text
[ OK ] GICv2 interrupt controller initialized
[ OK ] ARM generic physical timer started
[ OK ] IRQ exceptions enabled
[ OK ] Timer interrupt handler fired
Timer ticks received: 3
```

QEMU is intentionally stopped by the GitHub Actions timeout after the boot markers. Its timeout termination message is expected.

## Roadmap

- 0.0.7 — Task scheduler and multitasking
- 0.0.8 — System calls and user/kernel separation

These are planned milestones, not implemented features in 0.0.6.
