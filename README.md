# ParagonOS 0.1.0 — Process Address-Space Foundations

This milestone introduces separate AArch64 TTBR0 page-table roots for two
demonstration processes and validates switching between them.

## New in 0.1.0
- Two independent L1 page-table roots.
- Private L2 tables for the low and RAM regions in each address space.
- Bootstrap mappings cloned into each process table set.
- TTBR0_EL1 switching with translation invalidation barriers.
- Tests for Process A, Process B, and restoring the kernel root.

## Important limitations
This is an address-space switching foundation, not complete process isolation.
The L1 roots and L2 tables are distinct, but their current leaf/block mappings
are cloned from the bootstrap map. The existing protection L3 table and
physical RAM mappings remain shared. User code, stacks and kernel memory have
not yet been placed into properly separated per-process mappings. Do not run
untrusted code or describe this milestone as secure isolation.

Next work must add per-process L3 tables, user-only code/data/stack pages,
privileged-only kernel mappings, page-fault handling, syscall pointer checks,
and scheduler integration so each task restores its own TTBR0 root.

## Expected new boot markers
```text
[ OK ] Two independent process page-table roots created
[ OK ] Process A TTBR0 address-space switch passed
[ OK ] Process B TTBR0 address-space switch passed
[ OK ] Kernel address-space restored
[ OK ] Address-space switching test passed
```

Target: QEMU virt, Cortex-A57, 512 MiB RAM, AArch64 EL1, 4 KiB granule.
No physical-phone or production-workload support is claimed.
