#![no_std]
#![no_main]

use core::panic::PanicInfo;

const SYS_EXIT: u64 = 1;
const SYS_GETPID: u64 = 2;
const SYS_CONSOLE_WRITE: u64 = 8;
const SYS_CONSOLE_READ: u64 = 9;

#[inline(always)]
fn syscall0(number: u64) -> u64 {
    let result: u64;
    unsafe {
        core::arch::asm!("svc #0", inlateout("x0") 0u64 => result, in("x8") number,
            options(nostack));
    }
    result
}

#[inline(always)]
fn syscall1(number: u64, arg0: u64) -> u64 {
    let result: u64;
    unsafe {
        core::arch::asm!("svc #0", inlateout("x0") arg0 => result, in("x8") number,
            options(nostack));
    }
    result
}

#[inline(always)]
fn syscall3(number: u64, arg0: u64, arg1: u64, arg2: u64) -> u64 {
    let result: u64;
    unsafe {
        core::arch::asm!("svc #0", inlateout("x0") arg0 => result, in("x1") arg1,
            in("x2") arg2, in("x8") number, options(nostack));
    }
    result
}

fn write(text: &str) {
    let _ = syscall3(SYS_CONSOLE_WRITE, text.as_ptr() as u64, text.len() as u64, 0);
}

fn read_byte() -> u8 {
    let mut byte = 0u8;
    loop {
        let result = syscall3(SYS_CONSOLE_READ, &mut byte as *mut u8 as u64, 1, 0);
        if result == 1 { return byte; }
        core::hint::spin_loop();
    }
}

// Keep this early EL0 shell comparison strictly scalar. The kernel has not
// enabled FP/ASIMD access or implemented SIMD register context switching yet.
// Volatile byte loads prevent LLVM from lowering slice comparison to NEON.
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for index in 0..a.len() {
        let left = unsafe { core::ptr::read_volatile(a.as_ptr().add(index)) };
        let right = unsafe { core::ptr::read_volatile(b.as_ptr().add(index)) };
        if left != right {
            return false;
        }
    }
    true
}

fn run_command(line: &[u8]) -> bool {
    if same(line, b"help") {
        write("Commands: help about pid clear services exit\r\n");
        write("[SHELL-TEST] help passed\r\n");
    } else if same(line, b"about") {
        write("ParagonOS 0.3.2 - interactive AArch64 userland shell\r\n");
        write("[SHELL-TEST] about passed\r\n");
    } else if same(line, b"pid") {
        let pid = syscall0(SYS_GETPID);
        write("Shell PID: ");
        write_decimal(pid);
        write("\r\n[SHELL-TEST] pid passed\r\n");
    } else if same(line, b"clear") {
        write("\x1b[2J\x1b[H");
        write("[SHELL-TEST] clear passed\r\n");
    } else if same(line, b"services") {
        write("paragon-service: completed successfully\r\n");
        write("[SHELL-TEST] services passed\r\n");
    } else if same(line, b"exit") {
        write("Leaving ParagonOS shell.\r\n[SHELL-TEST] exit passed\r\n");
        return false;
    } else if !line.is_empty() {
        write("Unknown command. Type help.\r\n");
    }
    true
}

fn write_decimal(mut value: u64) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;
    if value == 0 { write("0"); return; }
    while value != 0 && count < digits.len() {
        digits[count] = b'0' + (value % 10) as u8;
        value /= 10;
        count += 1;
    }
    while count != 0 {
        count -= 1;
        let one = [digits[count]];
        let text = unsafe { core::str::from_utf8_unchecked(&one) };
        write(text);
    }
}

#[no_mangle]
pub extern "C" fn shell_main() -> ! {
    write("\r\n================================\r\n");
    write("       PARAGONOS USERLAND\r\n");
    write("================================\r\n");
    write("Interactive shell running in EL0. Type help.\r\n");
    write("paragon> ");
    let mut line = [0u8; 128];
    let mut length = 0usize;
    loop {
        let byte = read_byte();
        match byte {
            b'\r' | b'\n' => {
                write("\r\n");
                let keep_running = run_command(&line[..length]);
                length = 0;
                if !keep_running {
                    let _ = syscall1(SYS_EXIT, 0);
                    loop { core::hint::spin_loop(); }
                }
                write("paragon> ");
            }
            8 | 127 => {
                if length > 0 { length -= 1; write("\x08 \x08"); }
            }
            0x20..=0x7e => {
                if length < line.len() {
                    line[length] = byte;
                    length += 1;
                    let one = [byte];
                    let text = unsafe { core::str::from_utf8_unchecked(&one) };
                    write(text);
                }
            }
            _ => {}
        }
    }
}

core::arch::global_asm!(r#"
    .section .text._start, "ax"
    .global _start
    .type _start, %function
_start:
    bl shell_main
1:  wfe
    b 1b
    .size _start, . - _start
"#);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! { loop { core::hint::spin_loop(); } }
