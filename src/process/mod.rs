//! Fixed-capacity process table for ParagonOS user processes.
//!
//! This module owns process identity, parent relationships, address-space-root
//! association, lifecycle transitions, exit status, and reaping. The scheduler
//! can bind process records to saved EL0 execution contexts. The memory module
//! still supplies a bounded user-page window rather than a general VM manager.

pub mod elf;

use core::ptr::addr_of_mut;

pub const MAX_PROCESSES: usize = 8;
const SLOT_BITS: u32 = 3;
const SLOT_MASK: u32 = (1 << SLOT_BITS) - 1;
const GENERATION_MASK: u32 = (1 << (32 - SLOT_BITS)) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ProcessState {
    Unused = 0,
    Created = 1,
    Ready = 2,
    Running = 3,
    Exited = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessError {
    InvalidId,
    InvalidAddressSpace,
    TableFull,
    InvalidTransition,
    NotExited,
    ParentNotFound,
}

#[derive(Clone, Copy)]
struct ProcessRecord {
    generation: u32,
    state: ProcessState,
    address_space_root: usize,
    parent: u32,
    exit_code: i32,
}

impl ProcessRecord {
    const EMPTY: Self = Self {
        generation: 0,
        state: ProcessState::Unused,
        address_space_root: 0,
        parent: 0,
        exit_code: 0,
    };
}

static mut PROCESSES: [ProcessRecord; MAX_PROCESSES] =
    [ProcessRecord::EMPTY; MAX_PROCESSES];

fn disable_irq() -> u64 {
    let daif: u64;
    unsafe {
        core::arch::asm!("mrs {0}, DAIF", out(reg) daif, options(nomem, nostack, preserves_flags));
        core::arch::asm!("msr DAIFSet, #2", options(nomem, nostack, preserves_flags));
    }
    daif
}

fn restore_daif(daif: u64) {
    unsafe {
        core::arch::asm!("msr DAIF, {0}", in(reg) daif, options(nomem, nostack, preserves_flags));
    }
}

fn encode(slot: usize, generation: u32) -> ProcessId {
    ProcessId(((generation & GENERATION_MASK) << SLOT_BITS) | slot as u32)
}

fn decode(id: ProcessId) -> Option<(usize, u32)> {
    let slot = (id.0 & SLOT_MASK) as usize;
    let generation = id.0 >> SLOT_BITS;
    if slot >= MAX_PROCESSES || generation == 0 { None } else { Some((slot, generation)) }
}

unsafe fn find_slot(id: ProcessId) -> Option<usize> {
    let (slot, generation) = decode(id)?;
    let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
    let record = &*records.add(slot);
    if record.state != ProcessState::Unused && record.generation == generation {
        Some(slot)
    } else {
        None
    }
}

/// Create a process record bound to an already-created page-table root.
/// `parent` is optional; a supplied parent must still be present in the table.
pub fn create(address_space_root: usize, parent: Option<ProcessId>) -> Result<ProcessId, ProcessError> {
    if address_space_root == 0 || address_space_root % 4096 != 0 {
        return Err(ProcessError::InvalidAddressSpace);
    }
    let daif = disable_irq();
    let result = unsafe {
        let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
        let parent_raw = match parent {
            Some(id) => {
                if find_slot(id).is_none() { restore_daif(daif); return Err(ProcessError::ParentNotFound); }
                id.0
            }
            None => 0,
        };
        let mut free_slot = None;
        for index in 0..MAX_PROCESSES {
            if (*records.add(index)).state == ProcessState::Unused {
                free_slot = Some(index);
                break;
            }
        }
        match free_slot {
            None => Err(ProcessError::TableFull),
            Some(slot) => {
                let generation = ((*records.add(slot)).generation.wrapping_add(1) & GENERATION_MASK).max(1);
                *records.add(slot) = ProcessRecord {
                    generation,
                    state: ProcessState::Created,
                    address_space_root,
                    parent: parent_raw,
                    exit_code: 0,
                };
                Ok(encode(slot, generation))
            }
        }
    };
    restore_daif(daif);
    result
}

pub fn mark_ready(id: ProcessId) -> Result<(), ProcessError> {
    transition(id, ProcessState::Created, ProcessState::Ready)
}

pub fn mark_running(id: ProcessId) -> Result<(), ProcessError> {
    transition(id, ProcessState::Ready, ProcessState::Running)
}

/// Scheduler-only lifecycle update. A bound process may move between Ready
/// and Running as its associated task is selected or preempted.
pub fn set_scheduled_state(id: ProcessId, next: ProcessState) -> Result<(), ProcessError> {
    if next != ProcessState::Ready && next != ProcessState::Running {
        return Err(ProcessError::InvalidTransition);
    }
    let daif = disable_irq();
    let result = unsafe {
        match find_slot(id) {
            None => Err(ProcessError::InvalidId),
            Some(slot) => {
                let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
                let record = &mut *records.add(slot);
                if record.state != ProcessState::Ready && record.state != ProcessState::Running {
                    Err(ProcessError::InvalidTransition)
                } else {
                    record.state = next;
                    Ok(())
                }
            }
        }
    };
    restore_daif(daif);
    result
}

fn transition(id: ProcessId, expected: ProcessState, next: ProcessState) -> Result<(), ProcessError> {
    let daif = disable_irq();
    let result = unsafe {
        match find_slot(id) {
            None => Err(ProcessError::InvalidId),
            Some(slot) => {
                let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
                let record = &mut *records.add(slot);
                if record.state != expected { Err(ProcessError::InvalidTransition) }
                else { record.state = next; Ok(()) }
            }
        }
    };
    restore_daif(daif);
    result
}

/// Abort a process that has not started running (Created or Ready).
/// Used to roll back a partially completed spawn transaction.
pub fn abort_create(id: ProcessId) -> Result<(), ProcessError> {
    let daif = disable_irq();
    let result = unsafe {
        match find_slot(id) {
            None => Err(ProcessError::InvalidId),
            Some(slot) => {
                let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
                let record = &mut *records.add(slot);
                if record.state != ProcessState::Created && record.state != ProcessState::Ready {
                    Err(ProcessError::InvalidTransition)
                } else {
                    record.exit_code = -1;
                    record.state = ProcessState::Exited;
                    Ok(())
                }
            }
        }
    };
    restore_daif(daif);
    result
}

pub fn exit(id: ProcessId, code: i32) -> Result<(), ProcessError> {
    let daif = disable_irq();
    let result = unsafe {
        match find_slot(id) {
            None => Err(ProcessError::InvalidId),
            Some(slot) => {
                let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
                let record = &mut *records.add(slot);
                if record.state != ProcessState::Running { Err(ProcessError::InvalidTransition) }
                else { record.exit_code = code; record.state = ProcessState::Exited; Ok(()) }
            }
        }
    };
    restore_daif(daif);
    result
}

/// Return a process's exit code only after it has exited; does not reap it.
pub fn wait_status(id: ProcessId) -> Result<i32, ProcessError> {
    let daif = disable_irq();
    let result = unsafe {
        match find_slot(id) {
            None => Err(ProcessError::InvalidId),
            Some(slot) => {
                let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
                let record = &*records.add(slot);
                if record.state != ProcessState::Exited { Err(ProcessError::NotExited) }
                else { Ok(record.exit_code) }
            }
        }
    };
    restore_daif(daif);
    result
}

/// Reap an exited process record. The generation is retained and incremented
/// on the next allocation, making the old ProcessId stale after slot reuse.
pub fn reap(id: ProcessId) -> Result<(), ProcessError> {
    let daif = disable_irq();
    let result = unsafe {
        match find_slot(id) {
            None => Err(ProcessError::InvalidId),
            Some(slot) => {
                let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
                let record = &mut *records.add(slot);
                if record.state != ProcessState::Exited { Err(ProcessError::NotExited) }
                else {
                    record.state = ProcessState::Unused;
                    record.address_space_root = 0;
                    record.parent = 0;
                    record.exit_code = 0;
                    Ok(())
                }
            }
        }
    };
    restore_daif(daif);
    result
}

pub fn state(id: ProcessId) -> Option<ProcessState> {
    let daif = disable_irq();
    let result = unsafe {
        find_slot(id).map(|slot| {
            let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
            (*records.add(slot)).state
        })
    };
    restore_daif(daif);
    result
}

pub fn address_space_root(id: ProcessId) -> Option<usize> {
    let daif = disable_irq();
    let result = unsafe {
        find_slot(id).map(|slot| {
            let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
            (*records.add(slot)).address_space_root
        })
    };
    restore_daif(daif);
    result
}

pub fn parent(id: ProcessId) -> Option<ProcessId> {
    let daif = disable_irq();
    let result = unsafe {
        find_slot(id).and_then(|slot| {
            let records = addr_of_mut!(PROCESSES) as *mut ProcessRecord;
            let raw = (*records.add(slot)).parent;
            if raw == 0 { None } else { Some(ProcessId(raw)) }
        })
    };
    restore_daif(daif);
    result
}

/// Boot-time lifecycle test using the two address-space roots prepared by
/// memory.rs. This tests process metadata and lifecycle, not EL0 execution.
pub fn self_test(root_a: usize, root_b: usize) -> bool {
    let parent_id = match create(root_a, None) { Ok(id) => id, Err(_) => return false };
    let child_id = match create(root_b, Some(parent_id)) { Ok(id) => id, Err(_) => { let _ = reap(parent_id); return false; } };
    let roots_ok = address_space_root(parent_id) == Some(root_a)
        && address_space_root(child_id) == Some(root_b)
        && root_a != root_b
        && parent(child_id) == Some(parent_id);
    let transitions_ok = mark_ready(parent_id).is_ok()
        && mark_running(parent_id).is_ok()
        && mark_ready(child_id).is_ok()
        && mark_running(child_id).is_ok()
        && state(parent_id) == Some(ProcessState::Running)
        && state(child_id) == Some(ProcessState::Running);
    let exit_ok = exit(child_id, 42).is_ok()
        && wait_status(child_id) == Ok(42)
        && state(child_id) == Some(ProcessState::Exited);
    let reap_ok = reap(child_id).is_ok()
        && wait_status(child_id) == Err(ProcessError::InvalidId);
    let replacement = create(root_b, None);
    let reuse_ok = match replacement {
        Ok(new_id) => {
            let valid = new_id != child_id && state(child_id).is_none()
                && state(new_id) == Some(ProcessState::Created);
            let _ = mark_ready(new_id);
            let _ = mark_running(new_id);
            let _ = exit(new_id, 0);
            let _ = reap(new_id);
            valid
        }
        Err(_) => false,
    };
    let _ = mark_ready(parent_id);
    let _ = mark_running(parent_id);
    let _ = exit(parent_id, 0);
    let _ = reap(parent_id);
    roots_ok && transitions_ok && exit_ok && reap_ok && reuse_ok
}
