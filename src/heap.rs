//! Fixed-region kernel heap for the early ParagonOS QEMU virt kernel.
//!
//! This is a small first-fit free-list allocator over a statically reserved,
//! identity-mapped 64 KiB region. It is deliberately not a growing virtual
//! heap yet. Returned payloads are aligned to 16 bytes.

use core::hint::spin_loop;
use core::mem::{align_of, size_of};
use core::ptr::{addr_of_mut, null_mut};
use core::sync::atomic::{AtomicBool, Ordering};

const HEAP_BYTES: usize = 64 * 1024;
const ALIGNMENT: usize = 16;

#[repr(C, align(16))]
struct HeapStorage([u8; HEAP_BYTES]);

static mut HEAP_STORAGE: HeapStorage = HeapStorage([0; HEAP_BYTES]);

#[repr(C, align(16))]
struct Block {
    total_size: usize,
    next: *mut Block,
    is_free: bool,
}

static HEAP_LOCK: AtomicBool = AtomicBool::new(false);
static HEAP_READY: AtomicBool = AtomicBool::new(false);
static mut FIRST_BLOCK: *mut Block = null_mut();

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HeapError {
    NotInitialized,
    NullPointer,
    InvalidPointer,
    AlreadyFreed,
}

fn lock() {
    while HEAP_LOCK
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        spin_loop();
    }
}

fn unlock() {
    HEAP_LOCK.store(false, Ordering::Release);
}

#[inline]
fn align_up(value: usize) -> Option<usize> {
    value.checked_add(ALIGNMENT - 1).map(|v| v & !(ALIGNMENT - 1))
}

const HEADER_SIZE: usize = size_of::<Block>();

/// Initialize the fixed kernel heap. Call once after BSS initialization and
/// after the identity map is active.
pub fn init() -> bool {
    if HEAP_READY.load(Ordering::Acquire) {
        return false;
    }
    if ALIGNMENT < align_of::<Block>() || HEAP_BYTES <= HEADER_SIZE {
        return false;
    }

    lock();
    unsafe {
        let start = addr_of_mut!(HEAP_STORAGE.0) as *mut u8;
        let first = start as *mut Block;
        (*first).total_size = HEAP_BYTES;
        (*first).next = null_mut();
        (*first).is_free = true;
        FIRST_BLOCK = first;
    }
    HEAP_READY.store(true, Ordering::Release);
    unlock();
    true
}

/// Allocate `size` bytes with 16-byte alignment. Returns None for zero bytes
/// or when the fixed heap has no sufficiently large free block.
pub fn kmalloc(size: usize) -> Option<*mut u8> {
    if size == 0 || !HEAP_READY.load(Ordering::Acquire) {
        return None;
    }

    let payload_size = align_up(size)?;
    let required = HEADER_SIZE.checked_add(payload_size)?;

    lock();
    let mut current: *mut Block;
    unsafe { current = FIRST_BLOCK; }

    while !current.is_null() {
        unsafe {
            if (*current).is_free && (*current).total_size >= required {
                let original_size = (*current).total_size;
                let remainder = original_size - required;

                // Split only if the remainder can hold a header and one
                // minimum-sized aligned payload.
                if remainder >= HEADER_SIZE + ALIGNMENT {
                    let split = (current as *mut u8).add(required) as *mut Block;
                    (*split).total_size = remainder;
                    (*split).next = (*current).next;
                    (*split).is_free = true;
                    (*current).next = split;
                    (*current).total_size = required;
                }

                (*current).is_free = false;
                let result = (current as *mut u8).add(HEADER_SIZE);
                unlock();
                return Some(result);
            }
            current = (*current).next;
        }
    }

    unlock();
    None
}

/// Free a pointer previously returned by `kmalloc`.
///
/// The allocator searches its block list before dereferencing caller-provided
/// memory, so arbitrary and interior pointers are rejected safely.
pub fn kfree(pointer: *mut u8) -> Result<(), HeapError> {
    if !HEAP_READY.load(Ordering::Acquire) {
        return Err(HeapError::NotInitialized);
    }
    if pointer.is_null() {
        return Err(HeapError::NullPointer);
    }

    lock();

    let mut current: *mut Block;
    let mut previous: *mut Block = null_mut();
    let mut found: *mut Block = null_mut();

    unsafe { current = FIRST_BLOCK; }
    while !current.is_null() {
        unsafe {
            let expected = (current as *mut u8).add(HEADER_SIZE);
            if expected == pointer {
                found = current;
                break;
            }
            previous = current;
            current = (*current).next;
        }
    }

    if found.is_null() {
        unlock();
        return Err(HeapError::InvalidPointer);
    }

    unsafe {
        if (*found).is_free {
            unlock();
            return Err(HeapError::AlreadyFreed);
        }

        (*found).is_free = true;

        // Merge with the following free block.
        let next = (*found).next;
        if !next.is_null() && (*next).is_free {
            (*found).total_size += (*next).total_size;
            (*found).next = (*next).next;
        }

        // Merge into the preceding block when it is free.
        if !previous.is_null() && (*previous).is_free {
            (*previous).total_size += (*found).total_size;
            (*previous).next = (*found).next;
        }
    }

    unlock();
    Ok(())
}

/// Number of free payload bytes currently represented by free blocks.
/// Header overhead is excluded.
pub fn free_bytes() -> usize {
    if !HEAP_READY.load(Ordering::Acquire) {
        return 0;
    }

    lock();
    let mut total = 0usize;
    let mut current: *mut Block;
    unsafe { current = FIRST_BLOCK; }
    while !current.is_null() {
        unsafe {
            if (*current).is_free {
                total += (*current).total_size - HEADER_SIZE;
            }
            current = (*current).next;
        }
    }
    unlock();
    total
}

/// Total capacity of the fixed heap region, including allocator headers.
pub const fn capacity() -> usize {
    HEAP_BYTES
}
