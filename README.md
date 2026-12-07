# ParagonOS 0.0.7 — Kernel Task Scheduler

ParagonOS is a proprietary, mobile-first AArch64 operating-system research
project. Version 0.0.7 builds on the verified 0.0.4 physical frame allocator,
0.0.5 kernel heap, and 0.0.6 GICv2/ARM Generic Timer interrupt path.

## What's new in 0.0.7

- Adds three fixed kernel task control blocks (TCBs).
- Gives each task an independent 16 KiB EL1 stack.
- Adds initial CPU contexts for newly created tasks.
- Extends the IRQ frame to preserve x0-x30, ELR_EL1, and SPSR_EL1.
- Adds an assembly context restore path for first task launch.
- Uses the 100 Hz ARM Generic Timer interrupt for preemptive round-robin
  task switching.
- Adds READY/RUNNING task states and a context-switch counter.
- Boot-tests two worker tasks and a scheduled monitor task.

## Scheduler design and current scope

This is an early single-core, kernel-only scheduler for QEMU `virt`. It uses
three statically allocated tasks and fixed 16 KiB stacks. On each physical
timer IRQ, the assembly entry saves the interrupted CPU context, the Rust IRQ
handler acknowledges the GIC interrupt, and the scheduler selects the next
READY task. The assembly epilogue restores that task's registers and exception
return state.

The timer is armed while IRQs remain masked. The first task context restore
unmasks IRQ only after the CPU has switched to a dedicated task stack. This
avoids taking the first scheduler interrupt on the boot stack.

The scheduler is not yet a general process manager. It does not provide task
creation from arbitrary runtime code, blocking/wakeup queues, priorities,
SMP, userspace, process address spaces, or synchronization primitives for
concurrent tasks. The kernel heap is not yet used for dynamic TCB allocation.

## Expected boot output

The successful boot log should include these markers:

```text
[ OK ] Physical frame allocator initialized
[ OK ] MMU enabled at EL1
[ OK ] Kernel heap initialized (64 KiB fixed region)
[ OK ] GICv2 interrupt controller initialized
[ OK ] Three kernel task contexts initialized
[ OK ] Independent task stacks allocated
[ OK ] ARM generic physical timer configured (100 Hz)
[ OK ] Preemptive round-robin scheduler starting
[ OK ] Timer IRQ preempted running kernel tasks
[ OK ] Round-robin context switching passed
[ OK ] Task A executed
[ OK ] Task B executed

PARAGONOS KERNEL INITIALIZED
System is running.
```

QEMU is intentionally stopped by the workflow timeout after the boot markers.
That timeout termination is expected and is not itself a kernel failure.

## Platform limitations

- Target: QEMU `virt`, AArch64, Cortex-A57, 512 MiB RAM.
- Interrupt controller: QEMU virt GICv2 memory map.
- Timer: EL1 physical timer, PPI interrupt ID 30.
- The implementation is single-core and does not yet support real phones.
- Real hardware requires a compatible boot chain, device tree, memory map,
  interrupt-controller description, and device-specific drivers.
- IRQ handling currently assumes the timer is the only enabled interrupt
  source used by the scheduler test.

## Roadmap

- 0.0.4 — Physical frame allocator and MMU
- 0.0.5 — Kernel heap allocator
- 0.0.6 — AArch64 interrupts and hardware timer
- 0.0.7 — Task scheduler and multitasking
- 0.0.8 — System calls and user/kernel separation

These milestones describe the planned development sequence; later features
are not implied to be implemented yet.

## Source policy

The project is proprietary. Review third-party dependency licenses before
incorporating external code into a closed-source distribution.
