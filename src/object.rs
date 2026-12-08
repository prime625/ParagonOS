//! Fixed-capacity kernel object and per-task handle manager.
//!
//! Handles are task-local capabilities. Object slots are reference-counted and
//! generation-tagged so a closed handle cannot accidentally refer to a reused
//! object slot. This implementation is single-core; SMP needs real spinlocks.

use core::ptr::addr_of_mut;
use crate::scheduler::MAX_TASKS;

pub const MAX_OBJECTS: usize = 32;
pub const HANDLES_PER_TASK: usize = 16;
const SLOT_BITS: u32 = 8;
const SLOT_MASK: u32 = (1 << SLOT_BITS) - 1;
const GENERATION_MASK: u32 = 0x00FF_FFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ObjectKind {
    Event = 1,
    Channel = 2,
    Mutex = 3,
    Semaphore = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectError {
    InvalidTask,
    InvalidHandle,
    ObjectTableFull,
    HandleTableFull,
    ReferenceOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle(pub u32);

#[derive(Clone, Copy)]
struct ObjectSlot {
    kind: ObjectKind,
    generation: u32,
    references: u16,
    used: bool,
}

impl ObjectSlot {
    const EMPTY: Self = Self { kind: ObjectKind::Event, generation: 0, references: 0, used: false };
}

#[derive(Clone, Copy)]
struct HandleEntry {
    object_slot: u8,
    generation: u32,
    used: bool,
}

impl HandleEntry {
    const EMPTY: Self = Self { object_slot: 0, generation: 0, used: false };
}

static mut OBJECTS: [ObjectSlot; MAX_OBJECTS] = [ObjectSlot::EMPTY; MAX_OBJECTS];
static mut HANDLES: [[HandleEntry; HANDLES_PER_TASK]; MAX_TASKS] =
    [[HandleEntry::EMPTY; HANDLES_PER_TASK]; MAX_TASKS];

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

fn encode(slot: usize, generation: u32) -> Handle {
    Handle(((generation & GENERATION_MASK) << SLOT_BITS) | (slot as u32 + 1))
}

fn decode(handle: Handle) -> Option<(usize, u32)> {
    let encoded_slot = (handle.0 & SLOT_MASK) as usize;
    if encoded_slot == 0 || encoded_slot > MAX_OBJECTS { return None; }
    Some((encoded_slot - 1, handle.0 >> SLOT_BITS))
}

unsafe fn find_handle(task: usize, handle: Handle) -> Option<(usize, usize)> {
    if task >= MAX_TASKS { return None; }
    let (object_slot, generation) = decode(handle)?;
    let tables = addr_of_mut!(HANDLES) as *mut [HandleEntry; HANDLES_PER_TASK];
    let entries = &mut *tables.add(task);
    for index in 0..HANDLES_PER_TASK {
        let entry = entries[index];
        if entry.used && entry.object_slot as usize == object_slot && entry.generation == generation {
            let objects = addr_of_mut!(OBJECTS) as *mut ObjectSlot;
            let object = *objects.add(object_slot);
            if object.used && object.generation == generation {
                return Some((index, object_slot));
            }
        }
    }
    None
}

unsafe fn install_handle(task: usize, object_slot: usize, generation: u32) -> Result<Handle, ObjectError> {
    if task >= MAX_TASKS { return Err(ObjectError::InvalidTask); }
    let tables = addr_of_mut!(HANDLES) as *mut [HandleEntry; HANDLES_PER_TASK];
    let entries = &mut *tables.add(task);
    for index in 0..HANDLES_PER_TASK {
        if !entries[index].used {
            entries[index] = HandleEntry { object_slot: object_slot as u8, generation, used: true };
            return Ok(encode(object_slot, generation));
        }
    }
    Err(ObjectError::HandleTableFull)
}

/// Create a kernel object and install its first handle in `owner`'s table.
pub fn create(owner: usize, kind: ObjectKind) -> Result<Handle, ObjectError> {
    if owner >= MAX_TASKS { return Err(ObjectError::InvalidTask); }
    let daif = disable_irq();
    let result = unsafe {
        let objects = addr_of_mut!(OBJECTS) as *mut ObjectSlot;
        let mut free_slot = None;
        for index in 0..MAX_OBJECTS {
            if !(*objects.add(index)).used { free_slot = Some(index); break; }
        }
        match free_slot {
            None => Err(ObjectError::ObjectTableFull),
            Some(index) => {
                let generation = ((*objects.add(index)).generation.wrapping_add(1) & GENERATION_MASK).max(1);
                *objects.add(index) = ObjectSlot { kind, generation, references: 1, used: true };
                match install_handle(owner, index, generation) {
                    Ok(handle) => Ok(handle),
                    Err(error) => {
                        (*objects.add(index)).used = false;
                        (*objects.add(index)).references = 0;
                        Err(error)
                    }
                }
            }
        }
    };
    restore_daif(daif);
    result
}

/// Duplicate a task-local handle into another task's handle table.
pub fn duplicate(source_task: usize, handle: Handle, target_task: usize) -> Result<Handle, ObjectError> {
    if source_task >= MAX_TASKS || target_task >= MAX_TASKS { return Err(ObjectError::InvalidTask); }
    let daif = disable_irq();
    let result = unsafe {
        match find_handle(source_task, handle) {
            None => Err(ObjectError::InvalidHandle),
            Some((_, object_slot)) => {
                let objects = addr_of_mut!(OBJECTS) as *mut ObjectSlot;
                let object = &mut *objects.add(object_slot);
                if object.references == u16::MAX {
                    Err(ObjectError::ReferenceOverflow)
                } else {
                    match install_handle(target_task, object_slot, object.generation) {
                        Ok(new_handle) => {
                            object.references += 1;
                            Ok(new_handle)
                        }
                        Err(error) => Err(error),
                    }
                }
            }
        }
    };
    restore_daif(daif);
    result
}

/// Return the type of an object referenced by a task-local handle.
pub fn kind(owner: usize, handle: Handle) -> Result<ObjectKind, ObjectError> {
    if owner >= MAX_TASKS { return Err(ObjectError::InvalidTask); }
    let daif = disable_irq();
    let result = unsafe {
        match find_handle(owner, handle) {
            Some((_, slot)) => Ok((*((addr_of_mut!(OBJECTS) as *mut ObjectSlot).add(slot))).kind),
            None => Err(ObjectError::InvalidHandle),
        }
    };
    restore_daif(daif);
    result
}

/// Close one task-local handle and release its object reference.
pub fn close(owner: usize, handle: Handle) -> Result<(), ObjectError> {
    if owner >= MAX_TASKS { return Err(ObjectError::InvalidTask); }
    let daif = disable_irq();
    let result = unsafe {
        match find_handle(owner, handle) {
            None => Err(ObjectError::InvalidHandle),
            Some((entry_index, object_slot)) => {
                let tables = addr_of_mut!(HANDLES) as *mut [HandleEntry; HANDLES_PER_TASK];
                (*tables.add(owner))[entry_index] = HandleEntry::EMPTY;
                let objects = addr_of_mut!(OBJECTS) as *mut ObjectSlot;
                let object = &mut *objects.add(object_slot);
                object.references -= 1;
                if object.references == 0 { object.used = false; }
                Ok(())
            }
        }
    };
    restore_daif(daif);
    result
}

/// Drop every handle belonging to a task slot before that slot is reused.
pub(crate) fn reset_task_slot(task: usize) {
    if task >= MAX_TASKS { return; }
    let daif = disable_irq();
    unsafe {
        let tables = addr_of_mut!(HANDLES) as *mut [HandleEntry; HANDLES_PER_TASK];
        let entries = &mut *tables.add(task);
        let objects = addr_of_mut!(OBJECTS) as *mut ObjectSlot;
        for index in 0..HANDLES_PER_TASK {
            if entries[index].used {
                let slot = entries[index].object_slot as usize;
                if slot < MAX_OBJECTS {
                    let object = &mut *objects.add(slot);
                    if object.used && object.generation == entries[index].generation {
                        object.references -= 1;
                        if object.references == 0 { object.used = false; }
                    }
                }
                entries[index] = HandleEntry::EMPTY;
            }
        }
    }
    restore_daif(daif);
}

/// Number of currently allocated kernel objects (diagnostic/test helper).
pub fn object_count() -> usize {
    let daif = disable_irq();
    let mut count = 0;
    unsafe {
        let objects = addr_of_mut!(OBJECTS) as *mut ObjectSlot;
        for index in 0..MAX_OBJECTS { if (*objects.add(index)).used { count += 1; } }
    }
    restore_daif(daif);
    count
}

/// Boot-time regression tests for handle isolation, references, and stale handles.
pub fn self_test() -> bool {
    reset_task_slot(0);
    reset_task_slot(1);
    let before = object_count();
    let first = match create(0, ObjectKind::Channel) { Ok(handle) => handle, Err(_) => return false };
    if kind(0, first) != Ok(ObjectKind::Channel) { return false; }
    let second = match duplicate(0, first, 1) { Ok(handle) => handle, Err(_) => return false };
    if kind(1, second) != Ok(ObjectKind::Channel) { return false; }
    if kind(0, second) != Err(ObjectError::InvalidHandle) { return false; }
    if close(0, first).is_err() || kind(1, second) != Ok(ObjectKind::Channel) { return false; }
    if close(1, second).is_err() || kind(1, second) != Err(ObjectError::InvalidHandle) { return false; }
    if object_count() != before { return false; }

    let stale = match create(0, ObjectKind::Event) { Ok(handle) => handle, Err(_) => return false };
    reset_task_slot(0);
    if kind(0, stale) != Err(ObjectError::InvalidHandle) { return false; }
    object_count() == before
}
