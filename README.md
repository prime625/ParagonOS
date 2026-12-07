# ParagonOS 0.0.9 — Page-Grained Memory Protection Foundations

ParagonOS is a mobile-first AArch64 operating-system research project. This
incremental milestone builds on the 0.0.8 EL0/SVC and 0.0.7 scheduler work.

## What's new

- Adds a level-3 page table for a dedicated 2 MiB virtual-memory window.
- Installs 4 KiB page descriptors rather than a single 2 MiB block descriptor
  in that window.
- Adds an EL0-accessible read/write, execute-never data-page descriptor.
- Adds an EL1-only read/write, execute-never data-page descriptor.
- Verifies the physical-address, AP, PXN and UXN descriptor fields.
- Exercises read/write access through both mapped virtual pages.
- Keeps the existing kernel identity map and EL0/SVC demonstration intact.

## Important scope and security note

This milestone establishes and tests page-granular mapping and permission
metadata. It does **not** yet provide complete process isolation.

The two test pages live in a dedicated, otherwise-unused 2 MiB window at
0x5FE00000. The first page is mapped EL0/EL1 read-write and non-executable;
the second is mapped EL1-only read-write and non-executable. The kernel still
runs using the existing identity-mapped address space, and the existing EL0
test routine has not yet been relocated into a separately protected user
address space. Do not treat this build as secure for untrusted applications.

The next stages must build per-process page-table roots, map user code/data and
stacks into those roots, keep kernel mappings privileged-only, validate syscall
pointers, and switch TTBR0 safely during process context switches.

## Expected new boot markers

```text
[ OK ] 4 KiB page-granular mapping installed
[ OK ] EL0-accessible page descriptor verified
[ OK ] Kernel-only page descriptor verified
[ OK ] User/kernel page execute-never permissions verified
[ OK ] Page mapping read/write test passed
```

## Current target and limitations

- QEMU `virt`, Cortex-A57, 512 MiB RAM.
- AArch64 EL1, 4 KiB translation granule, 39-bit TTBR0 address space.
- One dedicated L3 mapping window; not a general-purpose virtual-memory
  manager.
- No per-process page-table roots or address-space switching yet.
- No user-mode fault isolation test or syscall pointer validation yet.
- No SMP, real-phone boot support, or production security claim.

## Roadmap

- 0.0.4 — Physical frame allocator
- 0.0.5 — Kernel heap allocator
- 0.0.6 — ARM64 interrupts and hardware timer
- 0.0.7 — Kernel task scheduler
- 0.0.8 — SVC system calls and EL0 entry
- 0.0.9 — Page-granular memory mapping and permission foundations
- 0.1.0 — Per-process address spaces and actual user/kernel isolation

QEMU is stopped after the CI observation window. Its timeout exit status is
not used as the kernel test result; the workflow checks captured boot markers.
