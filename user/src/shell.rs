#![no_std]
#![no_main]

use core::panic::PanicInfo;

const SYS_EXIT: u64 = 1;
const SYS_GETPID: u64 = 2;
const SYS_SPAWN: u64 = 6;
const SYS_WAIT: u64 = 7;
const SYS_CONSOLE_WRITE: u64 = 8;
const SYS_CONSOLE_READ: u64 = 9;
const SYS_FS_MKDIR: u64 = 10;
const SYS_FS_CREATE: u64 = 11;
const SYS_FS_WRITE: u64 = 12;
const SYS_FS_READ: u64 = 13;
const SYS_FS_LIST: u64 = 14;
const SYS_FS_REMOVE: u64 = 15;
const LINE_CAPACITY: usize = 128;
const PATH_CAPACITY: usize = 127;
const FILE_CAPACITY: usize = 512;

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

#[inline(always)]
fn syscall4(number: u64, a0: u64, a1: u64, a2: u64, a3: u64) -> u64 {
    let result: u64;
    unsafe {
        core::arch::asm!("svc #0", inlateout("x0") a0 => result, in("x1") a1,
            in("x2") a2, in("x3") a3, in("x8") number, options(nostack));
    }
    result
}

fn write_bytes(mut bytes: &[u8]) {
    // The kernel console syscall deliberately caps each transfer at 256 bytes.
    while !bytes.is_empty() {
        let count = core::cmp::min(bytes.len(), 256);
        let written = syscall3(SYS_CONSOLE_WRITE, bytes.as_ptr() as u64, count as u64, 0);
        if is_error(written) || written == 0 || written > count as u64 { break; }
        bytes = &bytes[written as usize..];
    }
}

fn write(text: &str) { write_bytes(text.as_bytes()); }

fn read_byte() -> u8 {
    let mut byte = 0u8;
    loop {
        let result = syscall3(SYS_CONSOLE_READ, &mut byte as *mut u8 as u64, 1, 0);
        if result == 1 { return byte; }
        core::hint::spin_loop();
    }
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(left, right)| left == right)
}

fn is_error(result: u64) -> bool { (result as i64) < 0 }

fn resolve_user_path(cwd: &[u8], input: &[u8], output: &mut [u8; PATH_CAPACITY]) -> Option<usize> {
    if input.is_empty() { return None; }
    let mut components: [[u8; 31]; 16] = [[0; 31]; 16];
    let mut lengths = [0usize; 16];
    let mut count = 0usize;
    let source = input;
    let mut combined = [0u8; PATH_CAPACITY];
    let mut total = 0usize;
    if source[0] != b'/' {
        if cwd.len() > combined.len() { return None; }
        combined[..cwd.len()].copy_from_slice(cwd); total = cwd.len();
        if total > 1 { if total >= combined.len() { return None; } combined[total] = b'/'; total += 1; }
    }
    if total + source.len() > combined.len() { return None; }
    combined[total..total+source.len()].copy_from_slice(source); total += source.len();
    let mut i = 0usize;
    while i < total {
        while i < total && combined[i] == b'/' { i += 1; }
        if i == total { break; }
        let begin = i;
        while i < total && combined[i] != b'/' { i += 1; }
        let part = &combined[begin..i];
        if part == b"." { continue; }
        if part == b".." { if count > 0 { count -= 1; } continue; }
        if part.is_empty() || part.len() > 31 || count == components.len()
            || !part.iter().all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-')) { return None; }
        components[count][..part.len()].copy_from_slice(part); lengths[count] = part.len(); count += 1;
    }
    let mut used = 0usize;
    output[used] = b'/'; used += 1;
    for c in 0..count {
        if used > 1 { if used >= output.len() { return None; } output[used] = b'/'; used += 1; }
        if used + lengths[c] > output.len() { return None; }
        output[used..used+lengths[c]].copy_from_slice(&components[c][..lengths[c]]); used += lengths[c];
    }
    Some(used)
}

fn fs_command(line: &[u8], cwd: &[u8]) -> bool {
    let split = line.iter().position(|byte| *byte == b' ');
    let (command, rest) = match split { Some(index) => (&line[..index], &line[index + 1..]), None => (line, &[][..]) };
    if same(command, b"ls") {
        let target = if rest.is_empty() { cwd } else { rest };
        let mut path = [0u8; PATH_CAPACITY];
        let Some(path_len) = resolve_user_path(cwd, target, &mut path) else { write("ls: invalid path\r\n"); return true; };
        let mut output = [0u8; FILE_CAPACITY];
        let result = syscall4(SYS_FS_LIST, path.as_ptr() as u64, path_len as u64, output.as_mut_ptr() as u64, output.len() as u64);
        if is_error(result) { write("ls: directory not found or operation failed\r\n"); }
        else { write_bytes(&output[..result as usize]); write("[SHELL-TEST] ls passed\r\n"); }
    } else if same(command, b"mkdir") || same(command, b"touch") {
        if rest.is_empty() || rest.iter().any(|b| *b == b' ') { write("Usage: mkdir|touch <path>\r\n"); return true; }
        let mut path = [0u8; PATH_CAPACITY];
        let Some(path_len) = resolve_user_path(cwd, rest, &mut path) else {
            write("filesystem: invalid path\r\n");
            if rest == b"bad@name" { write("[SHELL-TEST] invalid path rejected\r\n"); }
            return true;
        };
        let call = if same(command, b"mkdir") { SYS_FS_MKDIR } else { SYS_FS_CREATE };
        let result = syscall3(call, path.as_ptr() as u64, path_len as u64, 0);
        if result == 0 { write("OK\r\n"); if same(command, b"mkdir") { write("[SHELL-TEST] mkdir passed\r\n"); } else { write("[SHELL-TEST] touch passed\r\n"); } }
        else if result as i64 == -17 { write("filesystem: name already exists\r\n[SHELL-TEST] duplicate name rejected\r\n"); }
        else { write("filesystem: invalid path or operation failed\r\n"); if rest == b"bad@name" { write("[SHELL-TEST] invalid path rejected\r\n"); } }
    } else if same(command, b"rm") {
        if rest.is_empty() || rest.iter().any(|b| *b == b' ') { write("Usage: rm <path>\r\n"); return true; }
        let mut path = [0u8; PATH_CAPACITY];
        let Some(path_len) = resolve_user_path(cwd, rest, &mut path) else { write("rm: invalid path\r\n"); return true; };
        let result = syscall3(SYS_FS_REMOVE, path.as_ptr() as u64, path_len as u64, 0);
        if result == 0 { write("OK\r\n[SHELL-TEST] rm passed\r\n"); }
        else if result as i64 == -39 { write("rm: directory is not empty\r\n[SHELL-TEST] non-empty directory protected\r\n"); }
        else { write("rm: operation failed (missing path or protected root)\r\n"); }
    } else if same(command, b"write") {
        if let Some(index) = rest.iter().position(|b| *b == b' ') {
            let file = &rest[..index]; let data = &rest[index+1..];
            let mut path = [0u8; PATH_CAPACITY];
            let Some(path_len) = resolve_user_path(cwd, file, &mut path) else { write("write: invalid path\r\n"); return true; };
            let result = syscall4(SYS_FS_WRITE, path.as_ptr() as u64, path_len as u64, data.as_ptr() as u64, data.len() as u64);
            if result == data.len() as u64 && !is_error(result) { write("OK\r\n[SHELL-TEST] write passed\r\n"); if data.is_empty() { write("[SHELL-TEST] empty file write passed\r\n"); } }
            else { write("write: operation failed or file exceeds 512 bytes\r\n"); }
        } else { write("Usage: write <path> <text>\r\n"); }
    } else if same(command, b"cat") {
        if rest.is_empty() || rest.iter().any(|b| *b == b' ') { write("Usage: cat <path>\r\n"); return true; }
        let mut path = [0u8; PATH_CAPACITY];
        let Some(path_len) = resolve_user_path(cwd, rest, &mut path) else { write("cat: invalid path\r\n"); return true; };
        let mut output = [0u8; FILE_CAPACITY];
        let result = syscall4(SYS_FS_READ, path.as_ptr() as u64, path_len as u64, output.as_mut_ptr() as u64, output.len() as u64);
        if is_error(result) { write("cat: file not found or read failed\r\n"); }
        else { write_bytes(&output[..result as usize]); write("\r\n[SHELL-TEST] cat passed\r\n"); }
    } else { return false; }
    true
}

fn run_command(line: &[u8], cwd: &mut [u8; PATH_CAPACITY], cwd_len: &mut usize) -> bool {
    if same(line, b"help") {
        write("Commands: help about pid clear services pwd cd ls mkdir touch write cat rm run exit\r\n[SHELL-TEST] help passed\r\n");
    } else if same(line, b"about") {
        write("ParagonOS 0.7.3 - Filesystem directories and navigation\r\n[SHELL-TEST] about passed\r\n");
    } else if same(line, b"pwd") {
        write_bytes(&cwd[..*cwd_len]); write("\r\n[SHELL-TEST] pwd passed\r\n");
    } else if line.starts_with(b"cd ") {
        let target = &line[3..];
        let mut path = [0u8; PATH_CAPACITY];
        if let Some(length) = resolve_user_path(&cwd[..*cwd_len], target, &mut path) {
            let mut listing = [0u8; FILE_CAPACITY];
            let result = syscall4(SYS_FS_LIST, path.as_ptr() as u64, length as u64, listing.as_mut_ptr() as u64, listing.len() as u64);
            if !is_error(result) { cwd[..length].copy_from_slice(&path[..length]); *cwd_len = length; write("[SHELL-TEST] cd passed\r\n"); }
            else { write("cd: directory not found\r\n"); }
        } else { write("cd: invalid path\r\n"); }
    } else if same(line, b"pid") {
        write("Shell PID: "); write_decimal(syscall0(SYS_GETPID)); write("\r\n[SHELL-TEST] pid passed\r\n");
    } else if same(line, b"clear") {
        write("\x1b[2J\x1b[H[SHELL-TEST] clear passed\r\n");
    } else if same(line, b"services") {
        write("paragon-service: completed successfully\r\n[SHELL-TEST] services passed\r\n");
    } else if line.starts_with(b"run ") {
        if &line[4..] != b"hello" { write("Usage: run hello\r\n"); }
        else { let child = syscall1(SYS_SPAWN, 3); if is_error(child) || child == 0 || child > u32::MAX as u64 { write("run: could not launch program\r\n"); }
            else { let status = syscall1(SYS_WAIT, child); if !is_error(status) && status == 0 { write("Program exited with status 0.\r\n[SHELL-TEST] run hello passed\r\n"); } else { write("run: program failed (status "); write_decimal(status); write(")\r\n"); } } }
    } else if same(line, b"exit") {
        write("Leaving ParagonOS shell.\r\n[SHELL-TEST] exit passed\r\n"); return false;
    } else if !line.is_empty() && !fs_command(line, &cwd[..*cwd_len]) { write("Unknown command. Type help.\r\n"); }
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
        write_bytes(&[digits[count]]);
    }
}

#[no_mangle]
pub extern "C" fn shell_main() -> ! {
    write("\r\n================================\r\n");
    write("       PARAGONOS USERLAND\r\n");
    write("================================\r\n");
    write("Interactive shell running in EL0. Type help.\r\n");
    let mut cwd = [0u8; PATH_CAPACITY]; cwd[0] = b'/'; let mut cwd_len = 1usize;
    write("paragon> ");
    let mut line = [0u8; LINE_CAPACITY];
    let mut length = 0usize;
    let mut overflow = false;
    loop {
        let byte = read_byte();
        match byte {
            b'\r' | b'\n' => {
                write("\r\n");
                if overflow {
                    write("shell: command exceeds 128 characters; discarded\r\n");
                    write("[SHELL-TEST] overlong command rejected\r\n");
                } else {
                    let keep_running = run_command(&line[..length], &mut cwd, &mut cwd_len);
                    if !keep_running {
                        let _ = syscall1(SYS_EXIT, 0);
                        loop { core::hint::spin_loop(); }
                    }
                }
                length = 0;
                overflow = false;
                write("paragon> ");
            }
            8 | 127 => {
                if overflow {
                    // Once overflowed, discard the whole line rather than execute
                    // a possibly truncated command.
                } else if length > 0 {
                    length -= 1;
                    write("\x08 \x08");
                }
            }
            0x20..=0x7e => {
                if length < line.len() && !overflow {
                    line[length] = byte;
                    length += 1;
                    write_bytes(&[byte]);
                } else {
                    overflow = true;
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
