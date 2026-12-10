#![no_std]
#![no_main]

use core::panic::PanicInfo;

// A separately linked EL0 application used to verify the userland launch path.
core::arch::global_asm!(r#"
    .section .text._start, "ax"
    .global _start
    .type _start, %function
_start:
    mov x8, #8              // SYS_CONSOLE_WRITE
    adr x0, hello_message
    mov x1, #(hello_message_end - hello_message)
    mov x2, #0
    svc #0
    mov x0, #0
    mov x8, #1              // SYS_EXIT
    svc #0
1:  wfe
    b 1b
hello_message:
    .ascii "Hello from an independent ParagonOS program!\r\n"
hello_message_end:
    .size _start, . - _start
"#);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! { loop { core::hint::spin_loop(); } }
