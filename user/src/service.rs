#![no_std]
#![no_main]

use core::panic::PanicInfo;

// First independently compiled userland service. It validates that the
// executable was launched as a child process, then exits cleanly.
core::arch::global_asm!(r#"
    .section .text._start, "ax"
    .global _start
    .type _start, %function
_start:
    mov x8, #2              // SYS_GETPID
    svc #0
    cbz x0, service_failed

    mov x8, #3              // SYS_GETPPID
    svc #0
    cbz x0, service_failed

    mov x0, #0
    b service_exit
service_failed:
    mov x0, #1
service_exit:
    mov x8, #1              // SYS_EXIT
    svc #0
1:  wfe
    b 1b
    .size _start, . - _start
"#);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! { loop { core::hint::spin_loop(); } }
