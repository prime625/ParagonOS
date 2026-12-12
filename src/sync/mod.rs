//! Single-core kernel synchronization primitives for ParagonOS 0.1.8.
//!
//! The scheduler's atomic `block_current_if` operation closes the lost-wakeup
//! window between registering a waiter and sleeping. Waiter bitmaps and
//! primitive state use atomics; this implementation is single-core only.
//! SMP support will require inter-CPU locks and scheduler-aware wakeups.

use core::sync::atomic::{AtomicU16, AtomicUsize, Ordering};

use crate::scheduler::{self, MAX_TASKS};
use crate::drivers::uart::Uart;

const NO_OWNER: usize = usize::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncError {
    NotTaskContext,
    RecursiveLock,
    NotOwner,
    SemaphoreFull,
}

/// A bounded wait queue for ordinary kernel tasks.
///
/// `wait_while` evaluates its condition with local IRQs masked as part of the
/// scheduler's atomic condition-check-and-block operation.
pub struct WaitQueue {
    waiters: AtomicU16,
}

impl WaitQueue {
    pub const fn new() -> Self {
        Self { waiters: AtomicU16::new(0) }
    }

    /// Sleep while `condition` is true. Returns true if the task slept and was
    /// subsequently resumed; false if the condition was already false.
    pub fn wait_while(&self, condition: impl FnOnce() -> bool) -> Result<bool, SyncError> {
        let task_id = scheduler::current_task_id();
        if task_id >= MAX_TASKS {
            return Err(SyncError::NotTaskContext);
        }
        let bit = 1u16 << task_id;
        let blocked = scheduler::block_current_if(|| {
            self.waiters.fetch_or(bit, Ordering::AcqRel);
            condition()
        });
        // wake_one clears the bit before making the task runnable. Clearing it
        // again here is harmless and also handles a condition that was false.
        self.waiters.fetch_and(!bit, Ordering::AcqRel);
        Ok(blocked)
    }

    /// Wake one registered blocked task. Stale entries (for exited tasks) are
    /// discarded while searching for a task that can actually be awakened.
    pub fn wake_one(&self) -> bool {
        loop {
            let pending = self.waiters.load(Ordering::Acquire);
            if pending == 0 {
                return false;
            }
            let task_id = pending.trailing_zeros() as usize;
            let bit = 1u16 << task_id;
            if self.waiters.compare_exchange(
                pending,
                pending & !bit,
                Ordering::AcqRel,
                Ordering::Acquire,
            ).is_err() {
                continue;
            }
            if scheduler::wake_task(task_id) {
                return true;
            }
        }
    }

    /// Wake every currently registered waiter. Returns the number awakened.
    pub fn wake_all(&self) -> usize {
        let mut awakened = 0;
        while self.wake_one() {
            awakened += 1;
        }
        awakened
    }

    pub fn waiter_count(&self) -> usize {
        self.waiters.load(Ordering::Acquire).count_ones() as usize
    }
}

impl Default for WaitQueue {
    fn default() -> Self { Self::new() }
}

/// A non-recursive task-owned mutex.
///
/// Lock acquisition is not strictly FIFO. A task must not exit while holding
/// the mutex; owner-death recovery is intentionally outside this milestone.
pub struct Mutex {
    owner: AtomicUsize,
    waiters: WaitQueue,
}

impl Mutex {
    pub const fn new() -> Self {
        Self { owner: AtomicUsize::new(NO_OWNER), waiters: WaitQueue::new() }
    }

    pub fn try_lock(&self) -> Result<bool, SyncError> {
        let task_id = scheduler::current_task_id();
        if task_id >= MAX_TASKS {
            return Err(SyncError::NotTaskContext);
        }

        // Temporary ownership trace for the 2.3.0 scheduler regression.
        // UART output is deliberately performed without allocation or locks.
        let uart = Uart;
        let address = self as *const Self as usize;
        let owner_before = self.owner.load(Ordering::Acquire);
        uart.write_str("[MUTEXDBG] try mutex=");
        uart.write_hex(address as u64);
        uart.write_str(" task=");
        uart.write_dec(task_id);
        uart.write_str(" owner_before=");
        if owner_before == NO_OWNER { uart.write_str("NONE"); }
        else { uart.write_dec(owner_before); }
        uart.write_str("\n");

        match self.owner.compare_exchange(
            NO_OWNER, task_id, Ordering::Acquire, Ordering::Relaxed,
        ) {
            Ok(_) => {
                uart.write_str("[MUTEXDBG] acquired mutex=");
                uart.write_hex(address as u64);
                uart.write_str(" owner=");
                uart.write_dec(task_id);
                uart.write_str("\n");
                Ok(true)
            }
            Err(owner) if owner == task_id => {
                uart.write_str("[MUTEXDBG] RECURSIVE mutex=");
                uart.write_hex(address as u64);
                uart.write_str(" task=");
                uart.write_dec(task_id);
                uart.write_str(" owner=");
                uart.write_dec(owner);
                uart.write_str("\n");
                Err(SyncError::RecursiveLock)
            }
            Err(owner) => {
                uart.write_str("[MUTEXDBG] busy mutex=");
                uart.write_hex(address as u64);
                uart.write_str(" task=");
                uart.write_dec(task_id);
                uart.write_str(" owner=");
                uart.write_dec(owner);
                uart.write_str("\n");
                Ok(false)
            }
        }
    }

    pub fn lock(&self) -> Result<MutexGuard<'_>, SyncError> {
        let task_id = scheduler::current_task_id();
        if task_id >= MAX_TASKS {
            return Err(SyncError::NotTaskContext);
        }
        loop {
            match self.try_lock()? {
                true => return Ok(MutexGuard { mutex: self, owner: task_id }),
                false => {
                    // The waiter is registered and the owner condition is
                    // checked atomically with the scheduler block transition.
                    self.waiters.wait_while(|| self.owner.load(Ordering::Acquire) != NO_OWNER)?;
                }
            }
        }
    }

    pub fn unlock(&self) -> Result<(), SyncError> {
        let task_id = scheduler::current_task_id();
        if task_id >= MAX_TASKS {
            return Err(SyncError::NotTaskContext);
        }
        let address = self as *const Self as usize;
        let owner_before = self.owner.load(Ordering::Acquire);
        let uart = Uart;
        uart.write_str("[MUTEXDBG] unlock mutex=");
        uart.write_hex(address as u64);
        uart.write_str(" task=");
        uart.write_dec(task_id);
        uart.write_str(" owner_before=");
        if owner_before == NO_OWNER { uart.write_str("NONE"); }
        else { uart.write_dec(owner_before); }
        uart.write_str("\n");

        self.owner.compare_exchange(
            task_id, NO_OWNER, Ordering::Release, Ordering::Relaxed,
        ).map_err(|owner| {
            uart.write_str("[MUTEXDBG] UNLOCK_REJECTED owner=");
            uart.write_dec(owner);
            uart.write_str(" task=");
            uart.write_dec(task_id);
            uart.write_str("\n");
            SyncError::NotOwner
        })?;
        uart.write_str("[MUTEXDBG] released mutex=");
        uart.write_hex(address as u64);
        uart.write_str("\n");
        self.waiters.wake_one();
        Ok(())
    }

    /// Diagnostic-only snapshot of the raw owner value. `usize::MAX` means unlocked.
    #[inline(never)]
    pub(crate) fn debug_owner(&self) -> usize {
        self.owner.load(Ordering::Acquire)
    }

    pub fn is_locked(&self) -> bool {
        self.owner.load(Ordering::Acquire) != NO_OWNER
    }
}

impl Default for Mutex {
    fn default() -> Self { Self::new() }
}

/// RAII mutex ownership. Dropping the guard releases the mutex.
#[must_use = "dropping the mutex guard immediately unlocks the mutex"]
pub struct MutexGuard<'a> {
    mutex: &'a Mutex,
    owner: usize,
}

impl Drop for MutexGuard<'_> {
    fn drop(&mut self) {
        // A guard cannot normally migrate between tasks, but validate the
        // recorded owner rather than silently unlocking another task's mutex.
        if scheduler::current_task_id() == self.owner {
            let _ = self.mutex.unlock();
        }
    }
}

/// A bounded counting semaphore with a fixed maximum count.
///
/// Waiting tasks sleep on an internal wait queue. `post` wakes one waiter;
/// scheduling is not FIFO and a newly arriving task may acquire a permit first.
pub struct Semaphore {
    count: AtomicUsize,
    maximum: usize,
    waiters: WaitQueue,
}

impl Semaphore {
    pub const fn new(initial: usize, maximum: usize) -> Self {
        assert!(maximum > 0);
        assert!(initial <= maximum);
        Self {
            count: AtomicUsize::new(initial),
            maximum,
            waiters: WaitQueue::new(),
        }
    }

    pub fn try_wait(&self) -> Result<bool, SyncError> {
        if scheduler::current_task_id() >= MAX_TASKS {
            return Err(SyncError::NotTaskContext);
        }
        let mut count = self.count.load(Ordering::Acquire);
        loop {
            if count == 0 { return Ok(false); }
            match self.count.compare_exchange_weak(
                count, count - 1, Ordering::AcqRel, Ordering::Acquire,
            ) {
                Ok(_) => return Ok(true),
                Err(actual) => count = actual,
            }
        }
    }

    pub fn wait(&self) -> Result<(), SyncError> {
        loop {
            if self.try_wait()? { return Ok(()); }
            self.waiters.wait_while(|| self.count.load(Ordering::Acquire) == 0)?;
        }
    }

    pub fn post(&self) -> Result<(), SyncError> {
        if scheduler::current_task_id() >= MAX_TASKS {
            return Err(SyncError::NotTaskContext);
        }
        let mut count = self.count.load(Ordering::Acquire);
        loop {
            if count >= self.maximum { return Err(SyncError::SemaphoreFull); }
            match self.count.compare_exchange_weak(
                count, count + 1, Ordering::AcqRel, Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.waiters.wake_one();
                    return Ok(());
                }
                Err(actual) => count = actual,
            }
        }
    }

    pub fn count(&self) -> usize {
        self.count.load(Ordering::Acquire)
    }
}
