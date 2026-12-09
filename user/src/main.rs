#![no_std]
#![no_main]

use core::panic::PanicInfo;

// A standalone ELF executable. It proves that code compiled independently
// from the kernel can execute at EL0 and return through the SVC ABI.
core::arch::global_asm!(r#"
    .section .text._start, "ax"
    .global _start
    .type _start, %function
_start:
    // Exercise the mapped EL0 stack while remaining in user mode.
    sub sp, sp, #16
    str xzr, [sp]

    // Stay in EL0 long enough for the 100 Hz timer to preempt this task.
    mov x9, xzr
    mov x10, #0x1000000
1:
    add x9, x9, #1
    cmp x9, x10
    b.lo 1b

    ldr x11, [sp]
    add sp, sp, #16
    cbz x11, 2f
    mov x0, #43          // fail if the EL0 stack value was not preserved
    b 3f
2:
    mov x0, #42          // expected successful exit status
3:
    mov x8, #1           // SYS_EXIT
    svc #0
2:  wfe
    b 2b
    .size _start, . - _start
"#);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! { loop { core::hint::spin_loop(); } }
