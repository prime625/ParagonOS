//! Fixed-capacity, single-core preemptive scheduler for the QEMU virt target.
//!
//! Runtime task creation uses a bounded pool of statically reserved EL1 stacks.
//! EL0 processes use the same scheduler with independent saved user SP state.
//! SMP and dynamically allocated process stacks remain future work.

use core::mem::size_of;
use core::ptr::{addr_of_mut, null_mut};
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Number of externally visible kernel tasks supplied to `init`.
pub const INITIAL_TASK_COUNT: usize = 3;
pub const MAX_TASKS: usize = 8;
const IDLE_TASK_ID: usize = MAX_TASKS;
const INTERNAL_TASK_COUNT: usize = MAX_TASKS + 1;
const STACK_SIZE: usize = 16 * 1024;

/// Must exactly match the frame layout saved/restored by `vectors.s`.
#[repr(C, align(16))]
pub struct InterruptContext {
    pub x: [u64; 31],
    pub elr: u64,
    pub spsr: u64,
    pub sp_el0: u64,
    pub reserved: [u64; 2],
    /// Complete AArch64 Advanced SIMD register bank (Q0-Q31).
    pub q: [u128; 32],
    /// Floating-point control and status registers.
    pub fpcr: u64,
    pub fpsr: u64,
}

const _: () = assert!(size_of::<InterruptContext>() == 816);

pub type TaskEntry = extern "C" fn() -> !;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TaskState {
    Ready = 0,
    Running = 1,
    Blocked = 2,
    Exited = 3,
    Unused = 4,
}

#[derive(Clone, Copy)]
struct TaskControlBlock {
    context: *mut InterruptContext,
    state: TaskState,
    process_id: u32,
    address_space_root: usize,
}

impl TaskControlBlock {
    const EMPTY: Self = Self { context: null_mut(), state: TaskState::Unused, process_id: 0, address_space_root: 0 };
}

#[derive(Clone, Copy)]
#[repr(align(16))]
struct TaskStack([u8; STACK_SIZE]);

static mut TASK_STACKS: [TaskStack; INTERNAL_TASK_COUNT] =
    [TaskStack([0; STACK_SIZE]); INTERNAL_TASK_COUNT];
static mut TASKS: [TaskControlBlock; INTERNAL_TASK_COUNT] =
    [TaskControlBlock::EMPTY; INTERNAL_TASK_COUNT];
static mut CURRENT_TASK: usize = 0;
static mut INITIALIZED: bool = false;
static mut ACTIVE: bool = false;
static SWITCH_COUNT: AtomicU64 = AtomicU64::new(0);
// Temporary 0.3.2 bring-up tracing: only the first eight scheduler IRQs.
static TIMER_TRACE_COUNT: AtomicUsize = AtomicUsize::new(0);
static REUSED_TASK_SLOTS: AtomicU64 = AtomicU64::new(0);
static EL0_PREEMPTIONS: AtomicU64 = AtomicU64::new(0);
static TASK_TICKS: [AtomicU64; MAX_TASKS] =
    [const { AtomicU64::new(0) }; MAX_TASKS];

extern "C" {
    fn start_task_context(context: *mut InterruptContext) -> !;
}

fn disable_irq() -> u64 {
    let daif: u64;
    unsafe {
        core::arch::asm!("mrs {0}, DAIF", out(reg) daif, options(nomem, nostack, preserves_flags));
        core::arch::asm!("msr DAIFSet, #2", options(nomem, nostack, preserves_flags));
    }
    daif
}

fn restore_daif(daif: u64) {
    unsafe { core::arch::asm!("msr DAIF, {0}", in(reg) daif, options(nomem, nostack, preserves_flags)); }
}

extern "C" fn task_returned_trap() -> ! {
    // A task that returns is treated as exited, never resumed.
    exit_current()
}

extern "C" fn idle_task() -> ! {
    loop {
        unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)); }
    }
}

unsafe fn build_context(stack_index: usize, entry: TaskEntry) -> *mut InterruptContext {
    let stacks = addr_of_mut!(TASK_STACKS) as *mut TaskStack;
    let stack_start = stacks.add(stack_index) as *mut u8;
    let stack_end = (stack_start.add(STACK_SIZE) as usize) & !0xFusize;
    let context = (stack_end - size_of::<InterruptContext>()) as *mut InterruptContext;
    context.write(InterruptContext {
        x: [0; 31],
        elr: entry as usize as u64,
        // EL1h; mask debug, SError and FIQ, leave IRQ unmasked.
        spsr: 0x5 | (1 << 9) | (1 << 8) | (1 << 6),
        sp_el0: 0,
        reserved: [0; 2],
        q: [0; 32],
        fpcr: 0,
        fpsr: 0,
    });
    (*context).x[30] = task_returned_trap as usize as u64;
    context
}

/// Build an initial exception frame that enters an AArch64 EL0 program.
/// The frame lives on the task's private EL1 kernel stack; SP_EL0 points at
/// the process's separately mapped user stack.
unsafe fn build_user_context(
    stack_index: usize,
    entry: usize,
    user_stack_top: usize,
    initial_arg: u64,
) -> *mut InterruptContext {
    let stacks = addr_of_mut!(TASK_STACKS) as *mut TaskStack;
    let stack_start = stacks.add(stack_index) as *mut u8;
    let stack_end = (stack_start.add(STACK_SIZE) as usize) & !0xFusize;
    let context = (stack_end - size_of::<InterruptContext>()) as *mut InterruptContext;
    context.write(InterruptContext {
        x: {
            let mut registers = [0; 31];
            registers[0] = initial_arg;
            registers
        },
        elr: entry as u64,
        // EL0t, with IRQ unmasked. FIQ/SError/debug remain masked.
        spsr: (1 << 9) | (1 << 8) | (1 << 6),
        sp_el0: user_stack_top as u64,
        reserved: [0; 2],
        q: [0; 32],
        fpcr: 0,
        fpsr: 0,
    });
    context
}

/// Initialize the fixed kernel tasks and the private internal idle task.
pub fn init(entries: [TaskEntry; INITIAL_TASK_COUNT]) -> bool {
    let daif = disable_irq();
    let result = unsafe {
        if INITIALIZED {
            restore_daif(daif);
            return false;
        }
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        // Reset the complete task table before installing the boot-time
        // kernel tasks. User slots must start as Unused; relying only on the
        // static initializer can preserve stale entries if init is reused
        // during early bring-up or a future scheduler restart path.
        for index in 0..INTERNAL_TASK_COUNT {
            tasks.add(index).write(TaskControlBlock::EMPTY);
        }
        for index in 0..INITIAL_TASK_COUNT {
            tasks.add(index).write(TaskControlBlock {
                context: build_context(index, entries[index]),
                state: TaskState::Ready,
                process_id: 0,
                address_space_root: 0,
            });
        }
        tasks.add(IDLE_TASK_ID).write(TaskControlBlock {
            context: build_context(IDLE_TASK_ID, idle_task),
            state: TaskState::Ready,
            process_id: 0,
            address_space_root: 0,
        });
        CURRENT_TASK = 0;
        ACTIVE = false;
        SWITCH_COUNT.store(0, Ordering::Release);
        TIMER_TRACE_COUNT.store(0, Ordering::Release);
        REUSED_TASK_SLOTS.store(0, Ordering::Release);
        EL0_PREEMPTIONS.store(0, Ordering::Release);
        for ticks in TASK_TICKS.iter() { ticks.store(0, Ordering::Release); }
        INITIALIZED = true;
        true
    };
    restore_daif(daif);
    result
}

/// Enter the first task. Does not return.
pub fn start() -> ! {
    unsafe {
        if !INITIALIZED {
            loop { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)); }
        }
        CURRENT_TASK = 0;
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        (*tasks).state = TaskState::Running;
        if (*tasks).process_id != 0 {
            let pid = crate::process::ProcessId((*tasks).process_id);
            let _ = crate::process::set_scheduled_state(pid, crate::process::ProcessState::Running);
            let _ = crate::memory::switch_address_space((*tasks).address_space_root);
        }
        ACTIVE = true;
        start_task_context((*tasks).context)
    }
}

/// Called from the timer IRQ after the interrupted context has been saved.
pub fn on_timer_tick(context: *mut InterruptContext) -> *mut InterruptContext {
    if context.is_null() { return context; }
    unsafe {
        if !ACTIVE { return context; }
        let trace_id = TIMER_TRACE_COUNT.fetch_add(1, Ordering::Relaxed);
        let trace = trace_id < 8;
        let uart = crate::drivers::uart::Uart;
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        let current = CURRENT_TASK;
        crate::trace_sync_mutex_owner(0, current);
        if trace {
            uart.write_str("[CTXDBG] enter current="); uart.write_dec(current);
            uart.write_str(" context="); uart.write_hex(context as usize as u64);
            uart.write_str(" spsr="); uart.write_hex((*context).spsr);
            uart.write_str(" ttbr0="); uart.write_hex(crate::memory::current_address_space_root() as u64);
            uart.write_str("\n");
        }
        (*tasks.add(current)).context = context;
        if ((*context).spsr & 0xF) == 0 {
            EL0_PREEMPTIONS.fetch_add(1, Ordering::AcqRel);
        }
        if (*tasks.add(current)).state == TaskState::Running {
            if current < MAX_TASKS {
                TASK_TICKS[current].fetch_add(1, Ordering::AcqRel);
            }
            (*tasks.add(current)).state = TaskState::Ready;
            if (*tasks.add(current)).process_id != 0 {
                let pid = crate::process::ProcessId((*tasks.add(current)).process_id);
                let _ = crate::process::set_scheduled_state(pid, crate::process::ProcessState::Ready);
            }
        }

        // Prefer runnable application/kernel tasks. The idle task is selected
        // only when every ordinary task is BLOCKED or EXITED.
        let mut selected = IDLE_TASK_ID;
        for offset in 1..=INTERNAL_TASK_COUNT {
            let candidate = (current + offset) % INTERNAL_TASK_COUNT;
            if candidate != IDLE_TASK_ID && (*tasks.add(candidate)).state == TaskState::Ready {
                selected = candidate;
                break;
            }
        }
        if selected != IDLE_TASK_ID && (*tasks.add(selected)).state != TaskState::Ready {
            selected = IDLE_TASK_ID;
        }
        CURRENT_TASK = selected;
        crate::trace_sync_mutex_owner(1, selected);
        (*tasks.add(selected)).state = TaskState::Running;
        let selected_pid = (*tasks.add(selected)).process_id;
        let selected_root = (*tasks.add(selected)).address_space_root;
        if trace {
            uart.write_str("[CTXDBG] selected task="); uart.write_dec(selected);
            uart.write_str(" state=RUNNING pid="); uart.write_dec(selected_pid as usize);
            uart.write_str(" task_context="); uart.write_hex((*tasks.add(selected)).context as usize as u64);
            uart.write_str(" target_root="); uart.write_hex(selected_root as u64);
            uart.write_str("\n");
        }
        if selected_pid != 0 {
            let pid = crate::process::ProcessId(selected_pid);
            if trace { uart.write_str("[CTXDBG] process state update begin\n"); }
            let state_ok = crate::process::set_scheduled_state(pid, crate::process::ProcessState::Running);
            if trace {
                uart.write_str("[CTXDBG] process state update done ok=");
                uart.write_dec(if state_ok.is_ok() { 1 } else { 0 }); uart.write_str("\n");
                uart.write_str("[CTXDBG] address-space switch begin\n");
            }
            let switch_ok = crate::memory::switch_address_space(selected_root);
            if trace {
                uart.write_str("[CTXDBG] address-space switch done ok=");
                uart.write_dec(switch_ok as usize);
                uart.write_str(" ttbr0=");
                uart.write_hex(crate::memory::current_address_space_root() as u64);
                uart.write_str("\n");
            }
        } else {
            let kernel_root = crate::memory::current_address_space_root();
            let bootstrap_root = crate::memory::bootstrap_address_space_root();
            if trace {
                uart.write_str("[CTXDBG] kernel target current_root="); uart.write_hex(kernel_root as u64);
                uart.write_str(" bootstrap_root="); uart.write_hex(bootstrap_root as u64);
                uart.write_str("\n");
            }
            if kernel_root != bootstrap_root {
                if trace { uart.write_str("[CTXDBG] kernel address-space restore begin\n"); }
                let switch_ok = crate::memory::switch_address_space(bootstrap_root);
                if trace {
                    uart.write_str("[CTXDBG] kernel address-space restore done ok=");
                    uart.write_dec(switch_ok as usize);
                    uart.write_str(" ttbr0=");
                    uart.write_hex(crate::memory::current_address_space_root() as u64);
                    uart.write_str("\n");
                }
            }
        }
        SWITCH_COUNT.fetch_add(1, Ordering::AcqRel);
        let next_context = (*tasks.add(selected)).context;
        if trace {
            uart.write_str("[CTXDBG] returning task="); uart.write_dec(selected);
            uart.write_str(" context="); uart.write_hex(next_context as usize as u64);
            uart.write_str("\n");
        }
        next_context
    }
}

/// Block the calling task until another task calls `wake_task` for its ID.
/// This function does not return until that task is scheduled again.
pub fn block_current() {
    let daif = disable_irq();
    let task_id = unsafe { CURRENT_TASK };
    unsafe {
        if ACTIVE && task_id < MAX_TASKS {
            let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
            (*tasks.add(task_id)).state = TaskState::Blocked;
            if (*tasks.add(task_id)).process_id != 0 {
                let pid = crate::process::ProcessId((*tasks.add(task_id)).process_id);
                let _ = crate::process::set_scheduled_state(pid, crate::process::ProcessState::Ready);
            }
        }
    }
    restore_daif(daif);
    // The saved context resumes here only after this task has been selected
    // again and its state changed back to RUNNING.
    while task_state(task_id) != Some(TaskState::Running) {
        // Keep the proven 0.2.8 polling wait here: the timer IRQ performs the
        // actual context switch, and WFI in this trampoline has caused the
        // QEMU synchronization test to stop making forward progress.
        core::hint::spin_loop();
    }
}

/// Atomically test a condition and block the current task if it is true.
///
/// The condition executes with local IRQs masked. This is intended for wait
/// queues such as IPC: a receiver checks that its queue is empty and becomes
/// BLOCKED in one critical section, preventing a lost wakeup between the check
/// and the state transition. Returns true if the task blocked and later resumed.
pub fn block_current_if(condition: impl FnOnce() -> bool) -> bool {
    let daif = disable_irq();
    let task_id = unsafe { CURRENT_TASK };
    let mut blocked = false;
    unsafe {
        if ACTIVE && task_id < MAX_TASKS && (*addr_of_mut!(TASKS).cast::<TaskControlBlock>().add(task_id)).state == TaskState::Running {
            if condition() {
                let task = &mut *addr_of_mut!(TASKS).cast::<TaskControlBlock>().add(task_id);
                task.state = TaskState::Blocked;
                if task.process_id != 0 {
                    let pid = crate::process::ProcessId(task.process_id);
                    let _ = crate::process::set_scheduled_state(pid, crate::process::ProcessState::Ready);
                }
                blocked = true;
            }
        }
    }
    restore_daif(daif);
    if blocked {
        // Preserve the 0.2.8 scheduler wait trampoline. The timer IRQ selects
        // runnable tasks; this loop only waits for this task to be selected.
        while task_state(task_id) != Some(TaskState::Running) {
            core::hint::spin_loop();
        }
    }
    blocked
}

/// Wake a blocked EL0 task associated with `process_id`.
/// Used by child exit to release a parent sleeping in SYS_WAIT.
pub fn wake_process(process_id: crate::process::ProcessId) -> bool {
    let daif = disable_irq();
    let woke = unsafe {
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        let mut found = false;
        for index in 0..MAX_TASKS {
            let task = &mut *tasks.add(index);
            if task.process_id == process_id.0 && task.state == TaskState::Blocked {
                task.state = TaskState::Ready;
                let _ = crate::process::set_scheduled_state(
                    process_id,
                    crate::process::ProcessState::Ready,
                );
                found = true;
                break;
            }
        }
        found
    };
    restore_daif(daif);
    woke
}

/// Wake a blocked ordinary task. Returns false for invalid/non-blocked IDs.
pub fn wake_task(task_id: usize) -> bool {
    if task_id >= MAX_TASKS { return false; }
    let daif = disable_irq();
    let woke = unsafe {
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        if (*tasks.add(task_id)).state == TaskState::Blocked {
            (*tasks.add(task_id)).state = TaskState::Ready;
            true
        } else { false }
    };
    restore_daif(daif);
    woke
}

/// Mark the calling task exited and permanently stop executing its body.
pub fn exit_current() -> ! {
    let daif = disable_irq();
    unsafe {
        if ACTIVE && CURRENT_TASK < MAX_TASKS {
            let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
            let task = &mut *tasks.add(CURRENT_TASK);
            task.state = TaskState::Exited;
            if task.process_id != 0 {
                let _ = crate::process::exit(crate::process::ProcessId(task.process_id), 0);
            }
        }
    }
    restore_daif(daif);
    loop { core::hint::spin_loop(); }
}

pub fn switch_count() -> u64 { SWITCH_COUNT.load(Ordering::Acquire) }

pub fn task_state(index: usize) -> Option<TaskState> {
    if index >= MAX_TASKS { return None; }
    unsafe {
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        let state = (*tasks.add(index)).state;
        if state == TaskState::Unused { None } else { Some(state) }
    }
}

pub fn current_task_id() -> usize { unsafe { CURRENT_TASK } }

/// Return the process currently associated with the running scheduler task.
/// Kernel-only tasks return None.
pub fn current_process_id() -> Option<crate::process::ProcessId> {
    let daif = disable_irq();
    let result = unsafe {
        if !ACTIVE || CURRENT_TASK >= MAX_TASKS { None } else {
            let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
            let raw = (*tasks.add(CURRENT_TASK)).process_id;
            if raw == 0 { None } else { Some(crate::process::ProcessId(raw)) }
        }
    };
    restore_daif(daif);
    result
}

pub fn task_ticks(index: usize) -> Option<u64> {
    if index >= MAX_TASKS { None } else { Some(TASK_TICKS[index].load(Ordering::Acquire)) }
}

/// Bind an initialized scheduler task to a process and its private address space.
/// Binding is permitted only before the scheduler starts.
pub fn bind_process(task_id: usize, process_id: crate::process::ProcessId) -> bool {
    if task_id >= MAX_TASKS { return false; }
    let root = match crate::process::address_space_root(process_id) { Some(root) => root, None => return false };
    if crate::process::state(process_id) != Some(crate::process::ProcessState::Ready) { return false; }
    let daif = disable_irq();
    let bound = unsafe {
        if ACTIVE { false } else {
            let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
            let task = &mut *tasks.add(task_id);
            if task.state != TaskState::Ready || task.process_id != 0 { false } else {
                task.process_id = process_id.0;
                task.address_space_root = root;
                true
            }
        }
    };
    restore_daif(daif);
    bound
}

/// Add a schedulable EL0 process using one of the fixed task slots.
/// The process record must already be in Ready state and its user stack must
/// already be mapped in `address_space_root`.
pub fn create_user_task(
    entry: usize,
    user_stack_top: usize,
    process_id: crate::process::ProcessId,
    address_space_root: usize,
) -> Option<usize> {
    create_user_task_with_arg(entry, user_stack_top, process_id, address_space_root, 0)
}

/// Add a schedulable EL0 process. This is safe both before scheduler start and
/// from an EL0 SVC handler while the single-core scheduler is active: local IRQs
/// are masked while a task slot and its reserved kernel stack are initialized.
pub fn create_user_task_with_arg(
    entry: usize,
    user_stack_top: usize,
    process_id: crate::process::ProcessId,
    address_space_root: usize,
    initial_arg: u64,
) -> Option<usize> {
    let uart = crate::drivers::uart::Uart;
    if entry == 0 { uart.write_str("[ TASK-DBG ] rejected: zero ELF entry\n"); return None; }
    if user_stack_top == 0 { uart.write_str("[ TASK-DBG ] rejected: zero user stack\n"); return None; }
    if address_space_root == 0 { uart.write_str("[ TASK-DBG ] rejected: zero address-space root\n"); return None; }
    if address_space_root % crate::memory::FRAME_SIZE != 0 { uart.write_str("[ TASK-DBG ] rejected: unaligned address-space root\n"); return None; }
    if crate::process::state(process_id) != Some(crate::process::ProcessState::Ready) { uart.write_str("[ TASK-DBG ] rejected: process is not Ready\n"); return None; }
    if crate::process::address_space_root(process_id) != Some(address_space_root) { uart.write_str("[ TASK-DBG ] rejected: process/root mismatch\n"); return None; }
    let daif = disable_irq();
    let created = unsafe {
        if !INITIALIZED {
            uart.write_str("[ TASK-DBG ] rejected: scheduler not initialized\n");
            None
        } else {
            let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
            // Inspect the discriminant as a raw byte before constructing or
            // matching TaskState. Reading an invalid Rust enum discriminant is
            // undefined behavior, so diagnostics must not load it as an enum.
            let mut states_valid = true;
            uart.write_str("[ TASK-DBG ] user slots 3..7 raw states:");
            for index in INITIAL_TASK_COUNT..MAX_TASKS {
                let task = tasks.add(index);
                let raw_state = core::ptr::addr_of!((*task).state)
                    .cast::<u8>()
                    .read_volatile();
                uart.write_str(" [");
                uart.write_dec(index);
                uart.write_str("]=");
                uart.write_hex(raw_state as u64);
                uart.write_str(match raw_state {
                    0 => " READY",
                    1 => " RUNNING",
                    2 => " BLOCKED",
                    3 => " EXITED",
                    4 => " UNUSED",
                    _ => {
                        states_valid = false;
                        " INVALID"
                    }
                });
            }
            uart.write_str("\n");
            if !states_valid {
                uart.write_str("[ TASK-DBG ] invalid task-state byte detected; refusing enum access\n");
                None
            } else {
            let mut slot = None;
            let mut reused_exited = false;
            // User processes must never recycle the three boot-time kernel
            // task slots. The scheduler monitor uses those stable IDs while
            // collecting the kernel-task lifecycle/accounting regression
            // results. A concurrently spawned EL0 service could otherwise
            // reuse an exited Task A slot before the monitor snapshots it,
            // making the monitor wait forever for Task A to become Exited.
            // Keep all EL0 task allocation inside the user-task portion of
            // the fixed pool; generic kernel create_task() retains its normal
            // reuse policy after the monitor has captured the kernel tests.
            for index in INITIAL_TASK_COUNT..MAX_TASKS {
                if (*tasks.add(index)).state == TaskState::Exited {
                    slot = Some(index);
                    reused_exited = true;
                    break;
                }
            }
            if slot.is_none() {
                for index in INITIAL_TASK_COUNT..MAX_TASKS {
                    if (*tasks.add(index)).state == TaskState::Unused {
                        slot = Some(index);
                        break;
                    }
                }
            }
            if let Some(index) = slot {
                crate::ipc::reset_task_slot(index);
                crate::object::reset_task_slot(index);
                (*tasks.add(index)).context = build_user_context(index, entry, user_stack_top, initial_arg);
                (*tasks.add(index)).state = TaskState::Ready;
                (*tasks.add(index)).process_id = process_id.0;
                (*tasks.add(index)).address_space_root = address_space_root;
                TASK_TICKS[index].store(0, Ordering::Release);
                if reused_exited {
                    REUSED_TASK_SLOTS.fetch_add(1, Ordering::AcqRel);
                }
            }
            if slot.is_none() { uart.write_str("[ TASK-DBG ] no reusable user task slot found\n"); }
            slot
            }
        }
    };
    restore_daif(daif);
    created
}

/// Number of timer interrupts that arrived while an EL0 context was running.
pub fn el0_preemption_count() -> u64 {
    EL0_PREEMPTIONS.load(Ordering::Acquire)
}

/// Complete SYS_EXIT for the currently scheduled EL0 task and select another
/// task without returning to the exited user context.
pub fn exit_user_current(context: *mut InterruptContext, code: i32) -> *mut InterruptContext {
    if context.is_null() { return context; }
    unsafe {
        if !ACTIVE || CURRENT_TASK >= MAX_TASKS { return context; }
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        let current = CURRENT_TASK;
        let task = &mut *tasks.add(current);
        task.context = context;
        task.state = TaskState::Exited;
        if task.process_id != 0 {
            let exiting_pid = crate::process::ProcessId(task.process_id);
            let parent = crate::process::parent(exiting_pid);
            let _ = crate::process::exit(exiting_pid, code);
            // The parent may be sleeping inside SYS_WAIT. Wake it only after
            // publishing the child's Exited state, so it cannot miss the exit.
            if let Some(parent_pid) = parent {
                let _ = wake_process(parent_pid);
            }
        }
        let mut selected = IDLE_TASK_ID;
        for offset in 1..=INTERNAL_TASK_COUNT {
            let candidate = (current + offset) % INTERNAL_TASK_COUNT;
            if candidate != IDLE_TASK_ID && (*tasks.add(candidate)).state == TaskState::Ready {
                selected = candidate;
                break;
            }
        }
        CURRENT_TASK = selected;
        (*tasks.add(selected)).state = TaskState::Running;
        if (*tasks.add(selected)).process_id != 0 {
            let next_pid = crate::process::ProcessId((*tasks.add(selected)).process_id);
            let _ = crate::process::set_scheduled_state(next_pid, crate::process::ProcessState::Running);
            let _ = crate::memory::switch_address_space((*tasks.add(selected)).address_space_root);
        } else {
            let bootstrap = crate::memory::bootstrap_address_space_root();
            let _ = crate::memory::switch_address_space(bootstrap);
        }
        SWITCH_COUNT.fetch_add(1, Ordering::AcqRel);
        (*tasks.add(selected)).context
    }
}

/// Create a task at runtime using a bounded, statically reserved task stack.
///
/// Exited slots are reusable because this function can only run in task context:
/// an exited task has already yielded to another task before its slot is reused.
/// Do not call this function from an IRQ handler. Stack storage is reserved at
/// boot; this version reinitializes/reuses it rather than allocating heap memory.
pub fn create_task(entry: TaskEntry) -> Option<usize> {
    let daif = disable_irq();
    let created = unsafe {
        if !INITIALIZED {
            None
        } else {
            let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
            // Prefer an exited slot, then an unused slot. This keeps the pool
            // bounded and allows a workload to create/exit tasks indefinitely.
            let mut reusable_slot = None;
            for index in 0..MAX_TASKS {
                if (*tasks.add(index)).state == TaskState::Exited {
                    reusable_slot = Some((index, true));
                    break;
                }
            }
            if reusable_slot.is_none() {
                for index in 0..MAX_TASKS {
                    if (*tasks.add(index)).state == TaskState::Unused {
                        reusable_slot = Some((index, false));
                        break;
                    }
                }
            }
            if let Some((index, was_exited)) = reusable_slot {
                // A reused task ID represents a new task: discard messages
                // left in the previous occupant's IPC queue.
                crate::ipc::reset_task_slot(index);
                crate::object::reset_task_slot(index);
                (*tasks.add(index)).context = build_context(index, entry);
                (*tasks.add(index)).state = TaskState::Ready;
                (*tasks.add(index)).process_id = 0;
                (*tasks.add(index)).address_space_root = 0;
                TASK_TICKS[index].store(0, Ordering::Release);
                if was_exited {
                    REUSED_TASK_SLOTS.fetch_add(1, Ordering::AcqRel);
                }
                Some(index)
            } else {
                None
            }
        }
    };
    restore_daif(daif);
    created
}

/// Number of task slots reclaimed and reused since scheduler initialization.
pub fn reused_task_slots() -> u64 {
    REUSED_TASK_SLOTS.load(Ordering::Acquire)
}

/// Number of task slots that have been allocated, including exited tasks.
pub fn task_count() -> usize {
    let daif = disable_irq();
    let count = unsafe {
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        let mut count = 0;
        for index in 0..MAX_TASKS {
            if (*tasks.add(index)).state != TaskState::Unused { count += 1; }
        }
        count
    };
    restore_daif(daif);
    count
}
