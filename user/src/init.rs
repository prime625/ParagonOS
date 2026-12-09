#![no_std]
#![no_main]

use core::panic::PanicInfo;

// Minimal init/service-manager bootstrap: launch the built-in service image,
// wait for it to exit, and propagate failure through init's exit status.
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
    mov x8, #7              // SYS_WAIT: block and reap service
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
