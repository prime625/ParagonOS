#![no_std]
#![no_main]

use core::panic::PanicInfo;

// Init launches the built-in service, reaps it, then starts the interactive
// shell. The shell owns the console session and exits through SYS_EXIT.
core::arch::global_asm!(r#"
    .section .text._start, "ax"
    .global _start
    .type _start, %function
_start:
    sub sp, sp, #16

    mov x8, #6              // SYS_SPAWN
    mov x0, #1              // image selector: paragon-service
    svc #0
    cmp x0, #0
    b.le init_failed
    str x0, [sp]

    ldr x0, [sp]
    mov x8, #7              // SYS_WAIT: reap service
    svc #0
    cbnz x0, init_failed

    mov x8, #6              // SYS_SPAWN
    mov x0, #2              // image selector: paragon-shell
    svc #0
    cmp x0, #0
    b.le init_failed
    str x0, [sp]

    ldr x0, [sp]
    mov x8, #7              // SYS_WAIT: wait for shell exit
    svc #0
    cbnz x0, init_failed

    mov x0, #0
    b init_exit
init_failed:
    mov x0, #1
init_exit:
    add sp, sp, #16
    mov x8, #1              // SYS_EXIT
    svc #0
1:  wfe
    b 1b
    .size _start, . - _start
"#);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! { loop { core::hint::spin_loop(); } }
