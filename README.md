# ParagonOS 0.0.4 — Physical Frame Manager

ParagonOS is a proprietary, mobile-first AArch64 operating-system research
project. This incremental milestone builds on the 0.0.3 kernel and introduces
a bitmap-based physical frame allocator.

## What's new in 0.0.4

- Replaces the monotonic bootstrap frame allocator with a 4 KiB bitmap allocator.
- Reserves memory occupied by the kernel image, stack, page tables, and static data.
- Adds physical frame allocation.
- Adds physical frame deallocation with checks for alignment, range, reserved
  kernel memory, and double-free attempts.
- Adds a free-frame counter.
- Adds boot-time tests for allocation, deallocation, and frame reuse.
- Keeps the existing `.github/workflows/` build and QEMU boot-test workflow.

## Expected boot output

The exact frame counts depend on the linked kernel size, but successful output
should include:

```text
[ OK ] Physical frame allocator initialized
Reserved frames: ...
Free frames: ...
[ OK ] Page tables created (identity map)
[ OK ] MMU enabled at EL1
[ OK ] Frame allocation test passed
[ OK ] Frame deallocation test passed
[ OK ] Frame reuse test passed

PARAGONOS KERNEL INITIALIZED
System is running.
```

The workflow intentionally terminates QEMU after its boot-test timeout. The
QEMU timeout termination message is expected after the success markers.

## Current limitations

- The physical memory map is fixed for QEMU `virt` with 512 MiB RAM at
  `0x40000000..0x60000000`.
- Frames are tracked as physical addresses and are not yet mapped dynamically.
- The allocator does not yet zero frames on allocation; callers must initialize
  memory before exposing it to another protection domain.
- There is no kernel heap, virtual address-space manager, userspace, scheduler,
  filesystem, graphics stack, or physical-phone boot support yet.
- The bitmap lock is suitable for the current early-kernel bring-up; later SMP
  work will require carefully designed per-core and interrupt-safe locking.

Do not boot this build on a physical phone. Real devices require a supported
boot chain, device tree, memory map, and device-specific drivers.

## Source policy

The project is proprietary. Review every future third-party dependency and its
license before incorporating it into a closed-source distribution.
