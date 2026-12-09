#![no_std]
#![no_main]

use core::panic::PanicInfo;

// 0.2.8 integration workload:
// - parent (initial x0=0) spawns a separately scheduled child with SYS_SPAWN;
// - parent polls SYS_WAIT until the child exits, then reaps it;
// - child (initial x0=1) exits with status 42.
// Both execute as independent EL0 scheduler contexts.
core::arch::global_asm!(r#"
    .section .text._start, "ax"
    .global _start
    .type _start, %function
_start:
    sub sp, sp, #16
    str xzr, [sp]

    cbnz x0, child_entry

parent_entry:
    mov x8, #6              // SYS_SPAWN
    mov x0, #0              // embedded ELF selector (reserved)
    svc #0
    cmp x0, #0
    b.le parent_fail
    str x0, [sp]

parent_wait:
    ldr x0, [sp]
    mov x8, #7              // SYS_WAIT (non-blocking wait + reap)
    svc #0
    cmn x0, #11             // -EAGAIN: child has not exited yet
    b.eq parent_wait
    cmp x0, #42
    b.ne parent_fail
    mov x0, #42
    b exit_process

parent_fail:
    mov x0, #43
    b exit_process

child_entry:
    // Remain in EL0 long enough for the timer to preempt this process.
    mov x9, xzr
    mov x10, #0x1000000
1:
    add x9, x9, #1
    cmp x9, x10
    b.lo 1b
    mov x0, #42

exit_process:
    mov x8, #1              // SYS_EXIT
    svc #0
2:  wfe
    b 2b
    .size _start, . - _start
"#);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! { loop { core::hint::spin_loop(); } }
