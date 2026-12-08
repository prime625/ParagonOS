//! Fixed-capacity, single-core preemptive scheduler for the QEMU virt target.
//!
//! This milestone adds task lifecycle states and an internal idle context.
//! Tasks still use statically allocated EL1 stacks; dynamic task creation,
//! reclamation, SMP, and user-process scheduling are not implemented yet.

use core::mem::size_of;
use core::ptr::{addr_of_mut, null_mut};
use core::sync::atomic::{AtomicU64, Ordering};

/// Number of externally visible kernel tasks supplied to `init`.
pub const TASK_COUNT: usize = 3;
const IDLE_TASK_ID: usize = TASK_COUNT;
const INTERNAL_TASK_COUNT: usize = TASK_COUNT + 1;
const STACK_SIZE: usize = 16 * 1024;

/// Must exactly match the frame layout saved/restored by `vectors.s`.
#[repr(C, align(16))]
pub struct InterruptContext {
    pub x: [u64; 31],
    pub elr: u64,
    pub spsr: u64,
    pub reserved: u64,
}

const _: () = assert!(size_of::<InterruptContext>() == 272);

pub type TaskEntry = extern "C" fn() -> !;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TaskState {
    Ready = 0,
    Running = 1,
    Blocked = 2,
    Exited = 3,
}

#[derive(Clone, Copy)]
struct TaskControlBlock {
    context: *mut InterruptContext,
    state: TaskState,
}

impl TaskControlBlock {
    const EMPTY: Self = Self { context: null_mut(), state: TaskState::Ready };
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
static TASK_TICKS: [AtomicU64; TASK_COUNT] =
    [const { AtomicU64::new(0) }; TASK_COUNT];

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
        reserved: 0,
    });
    (*context).x[30] = task_returned_trap as usize as u64;
    context
}

/// Initialize the fixed kernel tasks and the private internal idle task.
pub fn init(entries: [TaskEntry; TASK_COUNT]) -> bool {
    let daif = disable_irq();
    let result = unsafe {
        if INITIALIZED {
            restore_daif(daif);
            return false;
        }
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        for index in 0..TASK_COUNT {
            tasks.add(index).write(TaskControlBlock {
                context: build_context(index, entries[index]),
                state: TaskState::Ready,
            });
        }
        tasks.add(IDLE_TASK_ID).write(TaskControlBlock {
            context: build_context(IDLE_TASK_ID, idle_task),
            state: TaskState::Ready,
        });
        CURRENT_TASK = 0;
        ACTIVE = false;
        SWITCH_COUNT.store(0, Ordering::Release);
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
        ACTIVE = true;
        start_task_context((*tasks).context)
    }
}

/// Called from the timer IRQ after the interrupted context has been saved.
pub fn on_timer_tick(context: *mut InterruptContext) -> *mut InterruptContext {
    if context.is_null() { return context; }
    unsafe {
        if !ACTIVE { return context; }
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        let current = CURRENT_TASK;
        (*tasks.add(current)).context = context;
        if (*tasks.add(current)).state == TaskState::Running {
            if current < TASK_COUNT {
                TASK_TICKS[current].fetch_add(1, Ordering::AcqRel);
            }
            (*tasks.add(current)).state = TaskState::Ready;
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
        (*tasks.add(selected)).state = TaskState::Running;
        SWITCH_COUNT.fetch_add(1, Ordering::AcqRel);
        (*tasks.add(selected)).context
    }
}

/// Block the calling task until another task calls `wake_task` for its ID.
/// This function does not return until that task is scheduled again.
pub fn block_current() {
    let daif = disable_irq();
    let task_id = unsafe { CURRENT_TASK };
    unsafe {
        if ACTIVE && task_id < TASK_COUNT {
            let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
            (*tasks.add(task_id)).state = TaskState::Blocked;
        }
    }
    restore_daif(daif);
    // The saved context resumes here only after this task has been selected
    // again and its state changed back to RUNNING.
    while task_state(task_id) != Some(TaskState::Running) {
        core::hint::spin_loop();
    }
}

/// Wake a blocked ordinary task. Returns false for invalid/non-blocked IDs.
pub fn wake_task(task_id: usize) -> bool {
    if task_id >= TASK_COUNT { return false; }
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
        if ACTIVE && CURRENT_TASK < TASK_COUNT {
            let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
            (*tasks.add(CURRENT_TASK)).state = TaskState::Exited;
        }
    }
    restore_daif(daif);
    loop { core::hint::spin_loop(); }
}

pub fn switch_count() -> u64 { SWITCH_COUNT.load(Ordering::Acquire) }

pub fn task_state(index: usize) -> Option<TaskState> {
    if index >= TASK_COUNT { return None; }
    unsafe {
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        Some((*tasks.add(index)).state)
    }
}

pub fn current_task_id() -> usize { unsafe { CURRENT_TASK } }

pub fn task_ticks(index: usize) -> Option<u64> {
    if index >= TASK_COUNT { None } else { Some(TASK_TICKS[index].load(Ordering::Acquire)) }
}

pub const fn task_count() -> usize { TASK_COUNT }
