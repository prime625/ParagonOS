//! Small fixed-task, preemptive round-robin scheduler for the QEMU virt bring-up.
//!
//! Tasks execute at EL1 using independent static stacks. The 100 Hz physical
//! timer IRQ saves the interrupted register context, selects the next READY
//! task, and returns its saved context to the assembly exception epilogue.
//! This is an early single-core scheduler, not yet an SMP scheduler or userspace
//! process manager.

use core::mem::size_of;
use core::ptr::{addr_of_mut, null_mut};
use core::sync::atomic::{AtomicU64, Ordering};

pub const TASK_COUNT: usize = 3;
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
}

#[derive(Clone, Copy)]
struct TaskControlBlock {
    context: *mut InterruptContext,
    state: TaskState,
}

impl TaskControlBlock {
    const EMPTY: Self = Self {
        context: null_mut(),
        state: TaskState::Ready,
    };
}

#[derive(Clone, Copy)]
#[repr(align(16))]
struct TaskStack([u8; STACK_SIZE]);

static mut TASK_STACKS: [TaskStack; TASK_COUNT] = [TaskStack([0; STACK_SIZE]); TASK_COUNT];
static mut TASKS: [TaskControlBlock; TASK_COUNT] = [TaskControlBlock::EMPTY; TASK_COUNT];
static mut CURRENT_TASK: usize = 0;
static mut INITIALIZED: bool = false;
static mut ACTIVE: bool = false;
static SWITCH_COUNT: AtomicU64 = AtomicU64::new(0);
static TASK_TICKS: [AtomicU64; TASK_COUNT] =
    [const { AtomicU64::new(0) }; TASK_COUNT];

extern "C" {
    fn start_task_context(context: *mut InterruptContext) -> !;
}

extern "C" fn task_returned_trap() -> ! {
    // Task entry points are required to be non-returning. If one violates that
    // contract, stop the timer and park rather than returning through junk LR.
    crate::timer::stop();
    loop {
        unsafe { core::arch::asm!("wfi", options(nomem, nostack, preserves_flags)); }
    }
}

/// Build one TCB and private stack for each fixed kernel task.
pub fn init(entries: [TaskEntry; TASK_COUNT]) -> bool {
    unsafe {
        if INITIALIZED {
            return false;
        }

        for index in 0..TASK_COUNT {
            let stacks = addr_of_mut!(TASK_STACKS) as *mut TaskStack;
            // TaskStack is repr(align(16)) and its byte array begins at offset 0.
            let stack_start = stacks.add(index) as *mut u8;
            let stack_end = (stack_start.add(STACK_SIZE) as usize) & !0xFusize;
            let context_address = stack_end - size_of::<InterruptContext>();
            let context = context_address as *mut InterruptContext;

            context.write(InterruptContext {
                x: [0; 31],
                elr: entries[index] as usize as u64,
                // EL1h; mask debug, SError and FIQ, but leave IRQ unmasked.
                // The boot code keeps IRQ masked until this SPSR is loaded by eret.
                spsr: 0x5 | (1 << 9) | (1 << 8) | (1 << 6),
                reserved: 0,
            });
            (*context).x[30] = task_returned_trap as usize as u64;
            let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
            tasks.add(index).write(TaskControlBlock {
                context,
                state: TaskState::Ready,
            });
        }

        CURRENT_TASK = 0;
        ACTIVE = false;
        SWITCH_COUNT.store(0, Ordering::Release);
        for ticks in TASK_TICKS.iter() {
            ticks.store(0, Ordering::Release);
        }
        INITIALIZED = true;
    }
    true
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

/// Called only for a real timer IRQ, after the interrupted context is saved.
/// Returns the context that the assembly IRQ epilogue must restore.
pub fn on_timer_tick(context: *mut InterruptContext) -> *mut InterruptContext {
    if context.is_null() {
        return context;
    }

    unsafe {
        if !ACTIVE {
            return context;
        }

        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        (*tasks.add(CURRENT_TASK)).context = context;
        (*tasks.add(CURRENT_TASK)).state = TaskState::Ready;
        TASK_TICKS[CURRENT_TASK].fetch_add(1, Ordering::AcqRel);

        let next = (CURRENT_TASK + 1) % TASK_COUNT;
        CURRENT_TASK = next;
        (*tasks.add(next)).state = TaskState::Running;
        SWITCH_COUNT.fetch_add(1, Ordering::AcqRel);
        (*tasks.add(next)).context
    }
}

pub fn switch_count() -> u64 {
    SWITCH_COUNT.load(Ordering::Acquire)
}

pub fn task_state(index: usize) -> Option<TaskState> {
    if index >= TASK_COUNT {
        return None;
    }
    unsafe {
        let tasks = addr_of_mut!(TASKS) as *mut TaskControlBlock;
        Some((*tasks.add(index)).state)
    }
}


/// Return the index of the task currently executing on the CPU.
pub fn current_task_id() -> usize {
    unsafe { CURRENT_TASK }
}

/// Number of timer scheduling quanta received by a task since scheduler init.
/// A quantum is counted when that task is preempted by the scheduler timer.
pub fn task_ticks(index: usize) -> Option<u64> {
    if index >= TASK_COUNT {
        None
    } else {
        Some(TASK_TICKS[index].load(Ordering::Acquire))
    }
}

/// Number of statically configured kernel tasks.
pub const fn task_count() -> usize {
    TASK_COUNT
}
