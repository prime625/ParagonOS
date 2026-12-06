# ParagonOS 0.0.5 — Kernel Heap Allocator

ParagonOS is a proprietary, mobile-first AArch64 operating-system research
project. This milestone adds a small dynamic kernel heap on top of the
0.0.4 physical frame allocator.

## What's new in 0.0.5

- Adds a 64 KiB statically reserved kernel heap region.
- Adds a first-fit free-list allocator with 16-byte payload alignment.
- Adds `heap::kmalloc(size)` and `heap::kfree(pointer)`.
- Splits large free blocks and coalesces adjacent free blocks on release.
- Rejects null, unknown/interior, and double-freed pointers.
- Adds allocation, alignment, data-integrity, free, reuse, and coalescing
  boot-time tests.
- Keeps the existing ARM64 QEMU build and boot-test workflow.

## Important implementation detail

The first heap is a fixed 64 KiB region inside the kernel's static BSS image.
It is identity-mapped by the current QEMU memory map and is therefore reserved
from the physical frame allocator as part of the kernel image. It does not yet
grow, request frames dynamically, or manage virtual address spaces.

The allocator is protected by a simple spinlock suitable only for this early
single-core bring-up. Interrupt-safe and SMP-aware synchronization will be
needed before enabling preemptive multitasking.

## Expected boot output

Successful output should include:

```text
[ OK ] Physical frame allocator initialized
[ OK ] MMU enabled at EL1
[ OK ] Frame allocation test passed
[ OK ] Frame deallocation test passed
[ OK ] Frame reuse test passed
[ OK ] Kernel heap initialized (64 KiB fixed region)
[ OK ] Kernel heap alignment test passed
[ OK ] Kernel heap data integrity test passed
[ OK ] Kernel heap free and double-free guard passed
[ OK ] Kernel heap reuse/coalescing test passed

PARAGONOS KERNEL INITIALIZED
System is running.
```

The workflow intentionally terminates QEMU after its boot-test timeout. The
timeout termination message is expected after all success markers.

## Current limitations

- The physical memory map is fixed for QEMU `virt` with 512 MiB RAM at
  `0x40000000..0x60000000`.
- The heap is fixed-size and does not yet grow from physical frames.
- There is no virtual address-space manager, userspace, scheduler, filesystem,
  graphics stack, or physical-phone boot support yet.
- The current lock is not yet designed for interrupt handlers or SMP.
- The current exception handler reports an exception and halts; full interrupt
  dispatch and timer support are planned for a later milestone.

Do not boot this build on a physical phone. Real devices require a supported
boot chain, device tree, memory map, and device-specific drivers.

## Roadmap

- 0.0.5 — Kernel heap allocator
- 0.0.6 — AArch64 interrupts and hardware timer
- 0.0.7 — Task scheduler and multitasking
- 0.0.8 — System calls and user/kernel separation

These are planned milestones, not features already present in this build.

## Source policy

The project is proprietary. Review every future third-party dependency and its
license before incorporating it into a closed-source distribution.
