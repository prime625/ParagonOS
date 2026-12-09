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
    mov x0, #42          // exit status expected by the kernel smoke test
    mov x8, #1           // SYS_EXIT
    svc #0
1:  wfe
    b 1b
    .size _start, . - _start
"#);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! { loop { core::hint::spin_loop(); } }
