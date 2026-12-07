# ParagonOS 0.0.8 — System Calls & EL0 Privilege Transition

This incremental milestone builds on the 0.0.7 scheduler foundation.

## What's new
- Lower-EL AArch64 synchronous exception vector for SVC.
- Saved exception context and Rust syscall dispatcher.
- Minimal syscall ABI: x8 = syscall number, x0 = argument/result.
- SYS_PING and SYS_EXIT.
- EL0 entry through ERET with a dedicated user stack.
- Controlled return to the EL1 caller through SYS_EXIT.
- Lower-EL IRQ vector routed through the IRQ context-save path.
- CI checks now match the actual boot output instead of stale 0.0.6 markers.

## Critical security limitation
This is an EL0 privilege-transition and syscall-dispatch foundation, NOT
complete user/kernel memory isolation. The current early identity map uses
coarse 2 MiB RAM blocks. To execute the EL0 test program, UXN is cleared for
RAM blocks; existing AP attributes also allow EL0 data access. Therefore EL0
can still access kernel RAM and execute mapped RAM. Do not run untrusted code.

A later memory-protection milestone must add page-granular mappings, separate
user/kernel regions, user-accessible code/data pages, privileged kernel pages,
and guarded user/kernel stacks before claiming process isolation.

## Syscall ABI
- x8 = 0: SYS_PING; returns 0x50415241 in x0.
- x8 = 1: SYS_EXIT; x0 = 1 marks success and returns to EL1; x0 = 0 fails.
- SVC #0 enters the dispatcher.
- Unknown syscall numbers return -38 (-ENOSYS).

## Expected new boot markers
```text
[ OK ] EL0 user stack prepared
[ OK ] EL0 user mode entered
[ OK ] SVC syscall dispatcher responded
[ OK ] User task returned to EL1 via exit syscall
[ OK ] User/kernel privilege transition test passed
```

## Current limitations
- QEMU virt / Cortex-A57 / 512 MiB target only.
- No page-granular address spaces or memory isolation.
- No syscall pointer validation, process loader, file descriptors, or dynamic
  process creation.
- User task scheduling is not integrated with the fixed kernel-task scheduler.
- No SMP or physical-phone boot support.

The CI workflow evaluates captured boot markers. QEMU's timeout shutdown is
expected and its exit status is not treated as the kernel test result.
