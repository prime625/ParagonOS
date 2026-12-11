//! AArch64 EL0 system-call boundary for ParagonOS 0.7.3.
//! SYS_WAIT now blocks atomically until a child exits.
//!
//! ABI: x8 = syscall number, x0 = argument/result, SVC #0.
//! This proves EL0 entry, SVC dispatch, and controlled return to EL1.
//! Process roots expose private EL0 mappings and keep kernel identity mappings
//! supervisor-only. General user-pointer copy/validation and a security-complete
//! syscall boundary are not implemented yet.

use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, Ordering};
use crate::scheduler::InterruptContext;

const SYS_PING: u64 = 0;
const SYS_EXIT: u64 = 1;
const SYS_GETPID: u64 = 2;
const SYS_GETPPID: u64 = 3;
const SYS_GETSTATE: u64 = 4;
const SYS_WAIT_STATUS: u64 = 5;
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
const ERR_NO_PROCESS: i64 = -3; // ESRCH
const ERR_INVALID: i64 = -22; // EINVAL
const PING_RESULT: u64 = 0x5041_5241;
const USER_STACK_VA: usize = crate::memory::PROCESS_USER_VA + crate::memory::PROCESS_USER_WINDOW_SIZE - crate::memory::FRAME_SIZE;
static USER_EXIT_STATUS: core::sync::atomic::AtomicI64 = core::sync::atomic::AtomicI64::new(i64::MIN);
static USER_ELF_RAN: AtomicBool = AtomicBool::new(false);
static SPAWNED_CHILD_PID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static SPAWNED_CHILD_REAPED: AtomicBool = AtomicBool::new(false);
static SPAWNED_CHILD_BLOCKED: AtomicBool = AtomicBool::new(false);
static SPAWNED_CHILD_STATUS: core::sync::atomic::AtomicI64 = core::sync::atomic::AtomicI64::new(i64::MIN);
static USER_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/user_program.elf"));
static INIT_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/init.elf"));
static SERVICE_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/service.elf"));
static SHELL_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shell.elf"));
static HELLO_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hello.elf"));
static INIT_PROCESS_PID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static INIT_PROCESS_EXITED: AtomicBool = AtomicBool::new(false);
static SERVICE_PROCESS_PID: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
static SERVICE_PROCESS_REAPED: AtomicBool = AtomicBool::new(false);
static SERVICE_PROCESS_STATUS: core::sync::atomic::AtomicI64 = core::sync::atomic::AtomicI64::new(i64::MIN);

#[repr(align(16))]
struct UserStack([u8; 4096]);
static mut USER_STACK: UserStack = UserStack([0; 4096]);

#[no_mangle]
pub static mut USER_RETURN_SP: u64 = 0;
#[no_mangle]
pub static mut USER_RETURN_LR: u64 = 0;

static USER_TEST_OK: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn enter_user_mode(entry: usize, user_stack_top: usize);
    fn user_test_entry() -> !;
    fn user_return_trampoline() -> !;
}

pub fn run_user_test() -> bool {
    USER_TEST_OK.store(false, Ordering::Release);
    let stack_top = unsafe {
        let stack = addr_of_mut!(USER_STACK.0) as *mut u8;
        stack.add(4096) as usize
    };
    unsafe { enter_user_mode(user_test_entry as usize, stack_top); }
    USER_TEST_OK.load(Ordering::Acquire)
}


/// Load and execute the independently compiled user ELF in EL0. This is a
/// single-shot bootstrap path; it intentionally does not claim EL0 preemption.
pub fn run_independent_user_program(root: usize) -> Result<i64, crate::process::elf::ElfError> {
    USER_EXIT_STATUS.store(i64::MIN, Ordering::Release);
    USER_ELF_RAN.store(false, Ordering::Release);
    let loaded = crate::process::elf::load(root, USER_ELF)?;
    let stack_frame = crate::memory::allocate_frame().ok_or(crate::process::elf::ElfError::OutOfMemory)?;
    unsafe {
        for offset in 0..crate::memory::FRAME_SIZE {
            core::ptr::write_volatile((stack_frame as *mut u8).add(offset), 0);
        }
        if !crate::memory::map_process_user_page(root, USER_STACK_VA, stack_frame) {
            let _ = crate::memory::free_frame(stack_frame);
            return Err(crate::process::elf::ElfError::MappingFailed);
        }
    }
    let previous_root = crate::memory::current_address_space_root();
    if !unsafe { crate::memory::switch_address_space(root) } {
        return Err(crate::process::elf::ElfError::MappingFailed);
    }
    let stack_top = USER_STACK_VA + crate::memory::FRAME_SIZE;
    unsafe { enter_user_mode(loaded.entry, stack_top); }
    unsafe { let _ = crate::memory::switch_address_space(previous_root); }
    let status = USER_EXIT_STATUS.load(Ordering::Acquire);
    if !USER_ELF_RAN.load(Ordering::Acquire) || status == i64::MIN {
        return Err(crate::process::elf::ElfError::InvalidEntry);
    }
    Ok(status)
}

/// Load the independently compiled ELF into a process address space, create a
/// mapped EL0 stack, and register it as a scheduler-owned user process.
pub fn stage_scheduled_user_process(
    root: usize,
) -> Result<crate::process::ProcessId, crate::process::elf::ElfError> {
    stage_scheduled_user_process_with_parent(root, None)
}

/// Stage the first ParagonOS init executable as an independently scheduled EL0 process.
pub fn stage_init_process(
    root: usize,
) -> Result<crate::process::ProcessId, crate::process::elf::ElfError> {
    let loaded = crate::process::elf::load(root, INIT_ELF)?;
    let stack_frame = crate::memory::allocate_frame().ok_or(crate::process::elf::ElfError::OutOfMemory)?;
    unsafe {
        for offset in 0..crate::memory::FRAME_SIZE {
            core::ptr::write_volatile((stack_frame as *mut u8).add(offset), 0);
        }
        if !crate::memory::map_process_user_page(root, USER_STACK_VA, stack_frame) {
            let _ = crate::memory::free_frame(stack_frame);
            return Err(crate::process::elf::ElfError::MappingFailed);
        }
    }
    let pid = crate::process::create(root, None)
        .map_err(|_| crate::process::elf::ElfError::MappingFailed)?;
    if crate::process::mark_ready(pid).is_err() {
        let _ = crate::process::abort_create(pid);
        let _ = crate::process::reap(pid);
        return Err(crate::process::elf::ElfError::MappingFailed);
    }
    INIT_PROCESS_PID.store(pid.0, Ordering::Release);
    INIT_PROCESS_EXITED.store(false, Ordering::Release);
    if crate::scheduler::create_user_task(loaded.entry, USER_STACK_VA + crate::memory::FRAME_SIZE, pid, root).is_none() {
        let _ = crate::process::abort_create(pid);
        let _ = crate::process::reap(pid);
        return Err(crate::process::elf::ElfError::MappingFailed);
    }
    Ok(pid)
}

/// Stage another independently address-spaced EL0 instance, optionally linked
/// to a parent process. Each invocation loads the ELF into a distinct root,
/// allocates a private user stack, creates a PID, and reserves a scheduler slot.
pub fn stage_scheduled_user_process_with_parent(
    root: usize,
    parent: Option<crate::process::ProcessId>,
) -> Result<crate::process::ProcessId, crate::process::elf::ElfError> {
    let uart = crate::drivers::uart::Uart;
    let loaded = match crate::process::elf::load(root, USER_ELF) {
        Ok(image) => image,
        Err(error) => {
            uart.write_str("[ STAGE-DBG ] ELF load failed: ");
            uart.write_str(match error {
                crate::process::elf::ElfError::Truncated => "Truncated",
                crate::process::elf::ElfError::BadMagic => "BadMagic",
                crate::process::elf::ElfError::UnsupportedFormat => "UnsupportedFormat",
                crate::process::elf::ElfError::InvalidHeader => "InvalidHeader",
                crate::process::elf::ElfError::TooManyHeaders => "TooManyHeaders",
                crate::process::elf::ElfError::InvalidSegment => "InvalidSegment",
                crate::process::elf::ElfError::SegmentOutOfRange => "SegmentOutOfRange",
                crate::process::elf::ElfError::OverlappingSegments => "OverlappingSegments",
                crate::process::elf::ElfError::NoLoadableSegments => "NoLoadableSegments",
                crate::process::elf::ElfError::InvalidEntry => "InvalidEntry",
                crate::process::elf::ElfError::OutOfMemory => "OutOfMemory",
                crate::process::elf::ElfError::MappingFailed => "MappingFailed",
            });
            uart.write_str("\n");
            return Err(error);
        }
    };
    let stack_frame = match crate::memory::allocate_frame() {
        Some(frame) => frame,
        None => {
            uart.write_str("[ STAGE-DBG ] User stack frame allocation failed\n");
            return Err(crate::process::elf::ElfError::OutOfMemory);
        }
    };
    unsafe {
        for offset in 0..crate::memory::FRAME_SIZE {
            core::ptr::write_volatile((stack_frame as *mut u8).add(offset), 0);
        }
        if !crate::memory::map_process_user_page(root, USER_STACK_VA, stack_frame) {
            let _ = crate::memory::free_frame(stack_frame);
            uart.write_str("[ STAGE-DBG ] User stack page mapping failed\n");
            return Err(crate::process::elf::ElfError::MappingFailed);
        }
    }
    let pid = match crate::process::create(root, parent) {
        Ok(pid) => pid,
        Err(error) => {
            uart.write_str("[ STAGE-DBG ] Process record creation failed: ");
            uart.write_str(match error {
                crate::process::ProcessError::InvalidId => "InvalidId",
                crate::process::ProcessError::InvalidAddressSpace => "InvalidAddressSpace",
                crate::process::ProcessError::TableFull => "TableFull",
                crate::process::ProcessError::InvalidTransition => "InvalidTransition",
                crate::process::ProcessError::NotExited => "NotExited",
                crate::process::ProcessError::ParentNotFound => "ParentNotFound",
            });
            uart.write_str("\n");
            return Err(crate::process::elf::ElfError::MappingFailed);
        }
    };
    if crate::process::mark_ready(pid).is_err() {
        let _ = crate::process::abort_create(pid);
        let _ = crate::process::reap(pid);
        uart.write_str("[ STAGE-DBG ] Process Ready transition failed\n");
        return Err(crate::process::elf::ElfError::MappingFailed);
    }
    let stack_top = USER_STACK_VA + crate::memory::FRAME_SIZE;
    // Parent-linked processes receive a non-zero startup argument. The tiny
    // integration ELF uses it to distinguish the spawned child from its parent.
    let initial_arg = if parent.is_some() { 1 } else { 0 };
    if crate::scheduler::create_user_task_with_arg(
        loaded.entry, stack_top, pid, root, initial_arg
    ).is_none() {
        let _ = crate::process::abort_create(pid);
        let _ = crate::process::reap(pid);
        uart.write_str("[ STAGE-DBG ] Scheduler user-task slot allocation failed\n");
        return Err(crate::process::elf::ElfError::MappingFailed);
    }
    uart.write_str("[ STAGE-DBG ] EL0 process staged successfully\n");
    Ok(pid)
}

/// True after the init executable has reached SYS_EXIT from EL0.
pub fn init_process_completed() -> bool {
    INIT_PROCESS_EXITED.load(Ordering::Acquire)
}

/// Spawn the kernel-embedded, independently compiled ELF as a child of `parent`.
/// The current milestone uses built-in image selectors; arbitrary user-provided
/// executable paths remain deferred until a VFS and executable registry exist.
fn spawn_embedded_image(
    parent: crate::process::ProcessId,
    image: &[u8],
    initial_arg: u64,
) -> Result<crate::process::ProcessId, i64> {
    let root = unsafe { crate::memory::create_process_address_space() }
        .ok_or(-12i64)?; // ENOMEM / bounded address-space pool exhausted
    let loaded = match crate::process::elf::load(root, image) {
        Ok(loaded) => loaded,
        Err(_) => {
            let _ = unsafe { crate::memory::release_process_address_space(root) };
            return Err(-8i64); // ENOEXEC
        }
    };
    let stack_frame = match crate::memory::allocate_frame() {
        Some(frame) => frame,
        None => {
            let _ = unsafe { crate::memory::release_process_address_space(root) };
            return Err(-12i64);
        }
    };
    unsafe {
        for offset in 0..crate::memory::FRAME_SIZE {
            core::ptr::write_volatile((stack_frame as *mut u8).add(offset), 0);
        }
        if !crate::memory::map_process_user_page(root, USER_STACK_VA, stack_frame) {
            let _ = crate::memory::free_frame(stack_frame);
            let _ = crate::memory::release_process_address_space(root);
            return Err(-12i64);
        }
    }
    let pid = match crate::process::create(root, Some(parent)) {
        Ok(pid) => pid,
        Err(_) => {
            let _ = unsafe { crate::memory::release_process_address_space(root) };
            return Err(-11i64); // EAGAIN / process table full
        }
    };
    if crate::process::mark_ready(pid).is_err()
        || crate::scheduler::create_user_task_with_arg(
            loaded.entry, USER_STACK_VA + crate::memory::FRAME_SIZE, pid, root, initial_arg
        ).is_none()
    {
        let _ = crate::process::abort_create(pid);
        let _ = crate::process::reap(pid);
        let _ = unsafe { crate::memory::release_process_address_space(root) };
        return Err(-11i64);
    }
    Ok(pid)
}

fn spawn_embedded_user(parent: crate::process::ProcessId) -> Result<crate::process::ProcessId, i64> {
    // The regression image uses x0=1 to enter its child path rather than
    // recursively attempting another spawn.
    let pid = spawn_embedded_image(parent, USER_ELF, 1)?;
    SPAWNED_CHILD_PID.store(pid.0, Ordering::Release);
    Ok(pid)
}

fn spawn_embedded_service(parent: crate::process::ProcessId) -> Result<crate::process::ProcessId, i64> {
    let pid = spawn_embedded_image(parent, SERVICE_ELF, 0)?;
    SERVICE_PROCESS_PID.store(pid.0, Ordering::Release);
    SERVICE_PROCESS_REAPED.store(false, Ordering::Release);
    SERVICE_PROCESS_STATUS.store(i64::MIN, Ordering::Release);
    Ok(pid)
}

fn spawn_embedded_shell(parent: crate::process::ProcessId) -> Result<crate::process::ProcessId, i64> {
    spawn_embedded_image(parent, SHELL_ELF, 0)
}

fn spawn_embedded_hello(parent: crate::process::ProcessId) -> Result<crate::process::ProcessId, i64> {
    spawn_embedded_image(parent, HELLO_ELF, 0)
}

/// Service lifecycle results used by the kernel's boot regression gate.
pub fn service_process_reaped() -> bool {
    SERVICE_PROCESS_REAPED.load(Ordering::Acquire)
}

pub fn service_process_status() -> i64 {
    SERVICE_PROCESS_STATUS.load(Ordering::Acquire)
}

/// Blocking wait-and-reap. The condition check and BLOCKED transition are
/// atomic with respect to local IRQs, preventing a lost child-exit wakeup.
/// Once the child exits, its parent is made runnable by the scheduler.
fn wait_reap_child(parent: crate::process::ProcessId, child_raw: u64) -> u64 {
    if child_raw == 0 || child_raw > u32::MAX as u64 {
        return ERR_INVALID as u64;
    }
    let child = crate::process::ProcessId(child_raw as u32);
    if crate::process::parent(child) != Some(parent) {
        return ERR_NO_PROCESS as u64;
    }

    // If the child has already exited, this returns immediately. Otherwise
    // the current parent task sleeps until exit_user_current wakes its PID.
    let blocked = crate::scheduler::block_current_if(|| {
        matches!(crate::process::wait_status(child), Err(crate::process::ProcessError::NotExited))
    });
    if blocked {
        SPAWNED_CHILD_BLOCKED.store(true, Ordering::Release);
    }

    let status = match crate::process::wait_status(child) {
        Ok(code) => code,
        Err(_) => return ERR_NO_PROCESS as u64,
    };
    let root = match crate::process::address_space_root(child) {
        Some(root) => root,
        None => return ERR_NO_PROCESS as u64,
    };
    if !unsafe { crate::memory::release_process_address_space(root) } {
        return ERR_INVALID as u64;
    }
    if crate::process::reap(child).is_err() {
        return ERR_INVALID as u64;
    }
    if SPAWNED_CHILD_PID.load(Ordering::Acquire) == child.0 {
        SPAWNED_CHILD_STATUS.store(status as i64, Ordering::Release);
        SPAWNED_CHILD_REAPED.store(true, Ordering::Release);
    }
    if SERVICE_PROCESS_PID.load(Ordering::Acquire) == child.0 {
        SERVICE_PROCESS_STATUS.store(status as i64, Ordering::Release);
        SERVICE_PROCESS_REAPED.store(true, Ordering::Release);
    }
    status as i64 as u64
}

/// True once the integration child has been successfully waited for and reaped.
pub fn spawned_child_reaped() -> bool {
    SPAWNED_CHILD_REAPED.load(Ordering::Acquire)
}

/// True when the integration parent actually slept in SYS_WAIT.
pub fn spawned_child_blocked() -> bool {
    SPAWNED_CHILD_BLOCKED.load(Ordering::Acquire)
}

/// Exit status returned by SYS_WAIT for the integration child.
pub fn spawned_child_status() -> i64 {
    SPAWNED_CHILD_STATUS.load(Ordering::Acquire)
}

/// Process-aware syscall implementation shared by the SVC path and boot tests.
/// Arguments/results follow the AArch64 ABI: x0 carries the first argument/result.
fn dispatch_process_call(pid: crate::process::ProcessId, number: u64, arg0: u64) -> u64 {
    use crate::process::{self, ProcessState};
    match number {
        SYS_GETPID => pid.0 as u64,
        SYS_GETPPID => process::parent(pid).map(|parent| parent.0 as u64).unwrap_or(0),
        SYS_GETSTATE => match process::state(pid) {
            Some(state) => state as u64,
            None => (ERR_NO_PROCESS as u64),
        },
        SYS_WAIT_STATUS => {
            if arg0 == 0 || arg0 > u32::MAX as u64 { return ERR_INVALID as u64; }
            let target = crate::process::ProcessId(arg0 as u32);
            if process::parent(target) != Some(pid) { return ERR_NO_PROCESS as u64; }
            match process::wait_status(target) {
                Ok(code) => code as i64 as u64,
                Err(process::ProcessError::NotExited) => ERR_INVALID as u64,
                Err(_) => ERR_NO_PROCESS as u64,
            }
        },
        SYS_WAIT => wait_reap_child(pid, arg0),
        SYS_SPAWN => {
            match arg0 {
                0 => match spawn_embedded_user(pid) {
                    Ok(child) => child.0 as u64,
                    Err(error) => error as u64,
                },
                1 => match spawn_embedded_service(pid) {
                    Ok(child) => child.0 as u64,
                    Err(error) => error as u64,
                },
                2 => match spawn_embedded_shell(pid) {
                    Ok(child) => child.0 as u64,
                    Err(error) => error as u64,
                },
                3 => match spawn_embedded_hello(pid) {
                    Ok(child) => child.0 as u64,
                    Err(error) => error as u64,
                },
                _ => ERR_INVALID as u64,
            }
        },
        _ => { let _ = ProcessState::Unused; (-(38i64)) as u64 }
    }
}

/// Validate process-aware syscall semantics without entering EL0. The actual
/// SVC dispatcher uses the scheduler's current process identity at runtime.
pub fn process_syscall_self_test(root_a: usize, root_b: usize) -> bool {
    use crate::process::{self, ProcessState};
    let parent = match process::create(root_a, None) { Ok(id) => id, Err(_) => return false };
    let child = match process::create(root_b, Some(parent)) {
        Ok(id) => id,
        Err(_) => { let _ = process::reap(parent); return false; }
    };
    let ready = process::mark_ready(parent).is_ok()
        && process::mark_running(parent).is_ok()
        && process::mark_ready(child).is_ok()
        && process::mark_running(child).is_ok();
    let identity = dispatch_process_call(child, SYS_GETPID, 0) == child.0 as u64
        && dispatch_process_call(child, SYS_GETPPID, 0) == parent.0 as u64
        && dispatch_process_call(child, SYS_GETSTATE, 0) == ProcessState::Running as u64;
    let exited = process::exit(child, 73).is_ok();
    let wait = dispatch_process_call(parent, SYS_WAIT_STATUS, child.0 as u64) == 73u64;
    let rejects_zero_pid = dispatch_process_call(parent, SYS_WAIT_STATUS, 0) == ERR_INVALID as u64;
    let rejects_wide_pid = dispatch_process_call(parent, SYS_WAIT_STATUS, u32::MAX as u64 + 1) == ERR_INVALID as u64;
    let rejects_non_child = dispatch_process_call(child, SYS_WAIT_STATUS, parent.0 as u64) == ERR_NO_PROCESS as u64;
    let rejects_unknown_image = dispatch_process_call(parent, SYS_SPAWN, 4) == ERR_INVALID as u64;
    let cleanup = process::reap(child).is_ok();
    let _ = process::exit(parent, 0);
    let parent_cleanup = process::reap(parent).is_ok();
    ready && identity && exited && wait && rejects_zero_pid && rejects_wide_pid
        && rejects_non_child && rejects_unknown_image && cleanup && parent_cleanup
}

fn dispatch_console_call(
    pid: crate::process::ProcessId, number: u64, user_buffer: u64, length: u64,
) -> u64 {
    const MAX_CONSOLE_IO: usize = 256;
    const ERR_FAULT: i64 = -14;
    const ERR_AGAIN: i64 = -11;
    if length == 0 { return 0; }
    if length as usize > MAX_CONSOLE_IO { return ERR_INVALID as u64; }
    let root = match crate::process::address_space_root(pid) {
        Some(root) => root,
        None => return ERR_NO_PROCESS as u64,
    };
    let writable = number == SYS_CONSOLE_READ;
    if !unsafe { crate::memory::process_user_range_valid(root, user_buffer as usize, length as usize, writable) } {
        return ERR_FAULT as u64;
    }
    let console = match crate::drivers::find_by_name("pl011-uart0") {
        Some(info) => info.id,
        None => return (-19i64) as u64, // ENODEV
    };
    let mut buffer = [0u8; MAX_CONSOLE_IO];
    match number {
        SYS_CONSOLE_WRITE => {
            for offset in 0..length as usize {
                buffer[offset] = unsafe {
                    core::ptr::read_volatile((user_buffer as usize + offset) as *const u8)
                };
            }
            match crate::drivers::device_write(console, &buffer[..length as usize]) {
                Ok(count) => count as u64,
                Err(error) => error as u64,
            }
        }
        SYS_CONSOLE_READ => {
            match crate::drivers::device_read(console, &mut buffer[..length as usize]) {
                Ok(0) => ERR_AGAIN as u64,
                Ok(count) => {
                    for offset in 0..count {
                        unsafe {
                            core::ptr::write_volatile(
                                (user_buffer as usize + offset) as *mut u8,
                                buffer[offset],
                            );
                        }
                    }
                    count as u64
                }
                Err(error) => error as u64,
            }
        }
        _ => ERR_INVALID as u64,
    }
}


fn dispatch_fs_call(pid: crate::process::ProcessId, frame: &InterruptContext) -> u64 {
    const MAX_PATH: usize = 127;
    const MAX_DATA: usize = 512;
    const ERR_FAULT: i64 = -14;
    let root = match crate::process::address_space_root(pid) {
        Some(root) => root,
        None => return ERR_NO_PROCESS as u64,
    };
    let number = frame.x[8];
    let path_ptr = frame.x[0] as usize;
    let path_len = frame.x[1] as usize;
    if path_len == 0 || path_len > MAX_PATH { return ERR_INVALID as u64; }
    if !unsafe { crate::memory::process_user_range_valid(root, path_ptr, path_len, false) } {
        return ERR_FAULT as u64;
    }
    let mut path = [0u8; MAX_PATH];
    for i in 0..path_len { path[i] = unsafe { core::ptr::read_volatile((path_ptr+i) as *const u8) }; }
    let name = &path[..path_len];
    if number == SYS_FS_LIST {
        let out_ptr = frame.x[2] as usize;
        let capacity = frame.x[3] as usize;
        if capacity > MAX_DATA { return ERR_INVALID as u64; }
        if capacity == 0 { return 0; }
        if !unsafe { crate::memory::process_user_range_valid(root, out_ptr, capacity, true) } {
            return ERR_FAULT as u64;
        }
        let mut buffer = [0u8; MAX_DATA];
        return match crate::fs::list(name, &mut buffer[..capacity]) {
            Ok(count) => {
                for i in 0..count { unsafe { core::ptr::write_volatile((out_ptr+i) as *mut u8, buffer[i]); } }
                count as u64
            },
            Err(e) => e as u64,
        };
    }
    match number {
        SYS_FS_MKDIR => crate::fs::create(name, true).map(|_| 0).unwrap_or_else(|e| e) as u64,
        SYS_FS_CREATE => crate::fs::create(name, false).map(|_| 0).unwrap_or_else(|e| e) as u64,
        SYS_FS_REMOVE => crate::fs::remove(name).map(|_| 0).unwrap_or_else(|e| e) as u64,
        SYS_FS_WRITE | SYS_FS_READ => {
            let buffer_ptr = frame.x[2] as usize;
            let length = frame.x[3] as usize;
            if length > MAX_DATA { return ERR_INVALID as u64; }
            if length == 0 {
                if number == SYS_FS_WRITE {
                    return crate::fs::write(name, &[]).map(|n| n as u64)
                        .unwrap_or_else(|error| error as u64);
                }
                return crate::fs::read(name, &mut []).map(|n| n as u64)
                    .unwrap_or_else(|error| error as u64);
            }
            let writable = number == SYS_FS_READ;
            if !unsafe { crate::memory::process_user_range_valid(root, buffer_ptr, length, writable) } {
                return ERR_FAULT as u64;
            }
            let mut buffer = [0u8; MAX_DATA];
            if number == SYS_FS_WRITE {
                for i in 0..length { buffer[i] = unsafe { core::ptr::read_volatile((buffer_ptr+i) as *const u8) }; }
                crate::fs::write(name, &buffer[..length]).map(|n| n as u64).unwrap_or_else(|e| e as u64)
            } else {
                match crate::fs::read(name, &mut buffer[..length]) {
                    Ok(count) => {
                        for i in 0..count { unsafe { core::ptr::write_volatile((buffer_ptr+i) as *mut u8, buffer[i]); } }
                        count as u64
                    },
                    Err(e) => e as u64,
                }
            }
        },
        _ => (-38i64) as u64,
    }
}

#[no_mangle]
pub extern "C" fn sync_handler(context: *mut InterruptContext) -> *mut InterruptContext {
    if context.is_null() {
        crate::exception_handler(8);
    }

    let esr: u64;
    unsafe {
        core::arch::asm!("mrs {0}, ESR_EL1", out(reg) esr, options(nomem, nostack, preserves_flags));
    }
    let exception_class = (esr >> 26) & 0x3F;
    let immediate = esr & 0xFFFF;
    if exception_class != 0x15 || immediate != 0 {
        crate::exception_handler(8);
    }

    unsafe {
        let frame = &mut *context;
        match frame.x[8] {
            SYS_PING => frame.x[0] = PING_RESULT,
            SYS_GETPID | SYS_GETPPID | SYS_GETSTATE | SYS_WAIT_STATUS | SYS_WAIT | SYS_SPAWN => {
                // Exception entry masks IRQs at EL1. A blocking SYS_WAIT must
                // explicitly allow timer IRQ preemption while its SVC handler
                // sleeps; otherwise block_current_if would wait forever with
                // IRQs masked. Restore the exception-handler mask before ERET.
                let blocking_wait = frame.x[8] == SYS_WAIT;
                if blocking_wait {
                    core::arch::asm!("msr DAIFClr, #2", options(nomem, nostack, preserves_flags));
                }
                let result = match crate::scheduler::current_process_id() {
                    Some(pid) => dispatch_process_call(pid, frame.x[8], frame.x[0]),
                    None => ERR_NO_PROCESS as u64,
                };
                if blocking_wait {
                    core::arch::asm!("msr DAIFSet, #2", options(nomem, nostack, preserves_flags));
                }
                frame.x[0] = result;
            }
            SYS_CONSOLE_WRITE | SYS_CONSOLE_READ => {
                let result = match crate::scheduler::current_process_id() {
                    Some(pid) => dispatch_console_call(pid, frame.x[8], frame.x[0], frame.x[1]),
                    None => ERR_NO_PROCESS as u64,
                };
                frame.x[0] = result;
            }
            SYS_FS_MKDIR | SYS_FS_CREATE | SYS_FS_WRITE | SYS_FS_READ | SYS_FS_LIST | SYS_FS_REMOVE => {
                frame.x[0] = match crate::scheduler::current_process_id() {
                    Some(pid) => dispatch_fs_call(pid, frame),
                    None => ERR_NO_PROCESS as u64,
                };
            }
            SYS_EXIT => {
                USER_TEST_OK.store(frame.x[0] == 1, Ordering::Release);
                USER_EXIT_STATUS.store(frame.x[0] as i64, Ordering::Release);
                USER_ELF_RAN.store(true, Ordering::Release);
                if let Some(current_pid) = crate::scheduler::current_process_id() {
                    if current_pid.0 == INIT_PROCESS_PID.load(Ordering::Acquire) && frame.x[0] == 0 {
                        INIT_PROCESS_EXITED.store(true, Ordering::Release);
                    }
                    return crate::scheduler::exit_user_current(context, frame.x[0] as i32);
                }
                frame.elr = user_return_trampoline as usize as u64;
                frame.spsr = 0x3C5; // EL1h with D/A/I/F masked.
            }
            _ => frame.x[0] = (-38i64) as u64, // -ENOSYS
        }
    }
    context
}
