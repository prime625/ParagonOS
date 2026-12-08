//! Bounded, per-task kernel message passing for the single-core 0.1.7 kernel.
//!
//! Queue operations are protected by masking local IRQs. This is sufficient
//! for the current single-core QEMU target; SMP requires real spinlocks.

use core::ptr::addr_of_mut;
use crate::scheduler::{self, TaskState, MAX_TASKS};

pub const QUEUE_CAPACITY: usize = 8;
pub const MAX_MESSAGE_WORDS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub sender: usize,
    pub tag: u64,
    pub len: usize,
    pub data: [u64; MAX_MESSAGE_WORDS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcError {
    InvalidTask,
    MessageTooLarge,
    QueueFull,
    NotRunningTask,
}

#[derive(Clone, Copy)]
struct MessageQueue {
    entries: [Option<Message>; QUEUE_CAPACITY],
    head: usize,
    tail: usize,
    len: usize,
}

impl MessageQueue {
    const EMPTY: Self = Self { entries: [None; QUEUE_CAPACITY], head: 0, tail: 0, len: 0 };

    fn push(&mut self, message: Message) -> Result<(), IpcError> {
        if self.len == QUEUE_CAPACITY { return Err(IpcError::QueueFull); }
        self.entries[self.tail] = Some(message);
        self.tail = (self.tail + 1) % QUEUE_CAPACITY;
        self.len += 1;
        Ok(())
    }

    fn pop(&mut self) -> Option<Message> {
        if self.len == 0 { return None; }
        let message = self.entries[self.head].take();
        self.head = (self.head + 1) % QUEUE_CAPACITY;
        self.len -= 1;
        message
    }

    fn clear(&mut self) { *self = Self::EMPTY; }
}

static mut QUEUES: [MessageQueue; MAX_TASKS] = [MessageQueue::EMPTY; MAX_TASKS];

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

/// Clear a task's queue when its scheduler slot is allocated or reused.
/// Scheduler calls this with local IRQs already masked.
pub(crate) fn reset_task_slot(task_id: usize) {
    if task_id >= MAX_TASKS { return; }
    let daif = disable_irq();
    unsafe { (*addr_of_mut!(QUEUES).cast::<MessageQueue>().add(task_id)).clear(); }
    restore_daif(daif);
}

fn queue_empty(task_id: usize) -> bool {
    if task_id >= MAX_TASKS { return true; }
    unsafe { (*addr_of_mut!(QUEUES).cast::<MessageQueue>().add(task_id)).len == 0 }
}

/// Send a message to an allocated task. Messages contain at most four u64 words.
pub fn send(target: usize, tag: u64, data: &[u64]) -> Result<(), IpcError> {
    if target >= MAX_TASKS || data.len() > MAX_MESSAGE_WORDS {
        return Err(if data.len() > MAX_MESSAGE_WORDS { IpcError::MessageTooLarge } else { IpcError::InvalidTask });
    }
    let daif = disable_irq();
    let target_state = scheduler::task_state(target);
    if !matches!(target_state, Some(TaskState::Ready | TaskState::Running | TaskState::Blocked)) {
        restore_daif(daif);
        return Err(IpcError::InvalidTask);
    }
    let mut payload = [0u64; MAX_MESSAGE_WORDS];
    payload[..data.len()].copy_from_slice(data);
    let message = Message { sender: scheduler::current_task_id(), tag, len: data.len(), data: payload };
    let result = unsafe { (*addr_of_mut!(QUEUES).cast::<MessageQueue>().add(target)).push(message) };
    if result.is_ok() {
        // If the receiver is blocked in receive_blocking(), make it runnable.
        scheduler::wake_task(target);
    }
    restore_daif(daif);
    result
}

/// Receive one message without blocking. Returns None when the queue is empty.
pub fn receive() -> Result<Option<Message>, IpcError> {
    let task_id = scheduler::current_task_id();
    if task_id >= MAX_TASKS { return Err(IpcError::NotRunningTask); }
    let daif = disable_irq();
    let message = unsafe { (*addr_of_mut!(QUEUES).cast::<MessageQueue>().add(task_id)).pop() };
    restore_daif(daif);
    Ok(message)
}

/// Receive a message, blocking the calling task until one is available.
pub fn receive_blocking() -> Result<Message, IpcError> {
    let task_id = scheduler::current_task_id();
    if task_id >= MAX_TASKS { return Err(IpcError::NotRunningTask); }
    loop {
        if let Some(message) = receive()? { return Ok(message); }
        // The scheduler evaluates queue_empty while IRQs are masked and marks
        // this task BLOCKED before restoring IRQs, closing the lost-wakeup gap.
        scheduler::block_current_if(|| queue_empty(task_id));
        if scheduler::task_state(task_id) == Some(TaskState::Exited) {
            return Err(IpcError::NotRunningTask);
        }
    }
}
