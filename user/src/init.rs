#![no_std]
#![no_main]

use core::panic::PanicInfo;

// Minimal first userspace process. It queries its PID through the syscall ABI,
// then exits cleanly; later 0.3.x work adds service launching and a shell.
core::arch::global_asm!(r#"
    .section .text._start, "ax"
    .global _start
    .type _start, %function
_start:
    mov x8, #2              // SYS_GETPID
    svc #0
    cbz x0, init_failed
    mov x0, #0
    b init_exit
init_failed:
    mov x0, #1
init_exit:
    mov x8, #1              // SYS_EXIT
    svc #0
1:  wfe
    b 1b
    .size _start, . - _start
"#);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! { loop { core::hint::spin_loop(); } }
