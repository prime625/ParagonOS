//! Small in-memory VFS/RAM filesystem for the ParagonOS 0.4.0 foundation.
//! The initial backend is a bounded root directory; persistent block storage
//! and mount points are intentionally deferred.
use core::sync::atomic::{AtomicBool, Ordering};
use core::hint::spin_loop;

const NODES: usize = 32;
const NAME: usize = 32;
const DATA: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind { Free, Directory, File }

#[derive(Clone, Copy)]
struct Node {
    kind: Kind,
    name: [u8; NAME],
    name_len: usize,
    data: [u8; DATA],
    data_len: usize,
}
impl Node {
    const EMPTY: Self = Self {
        kind: Kind::Free, name: [0; NAME], name_len: 0,
        data: [0; DATA], data_len: 0,
    };
}
static LOCK: AtomicBool = AtomicBool::new(false);
static mut NODES_TABLE: [Node; NODES] = [Node::EMPTY; NODES];
static mut INITIALIZED: bool = false;

fn lock() { while LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() { spin_loop(); } }
fn unlock() { LOCK.store(false, Ordering::Release); }

fn valid_name(name: &[u8]) -> bool {
    !name.is_empty() && name.len() < NAME &&
    name.iter().all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-'))
}
fn find(name: &[u8]) -> Option<usize> {
    unsafe {
        for i in 0..NODES {
            let n = &NODES_TABLE[i];
            if n.kind != Kind::Free && n.name_len == name.len() && &n.name[..n.name_len] == name { return Some(i); }
        }
    }
    None
}
fn free_slot() -> Option<usize> {
    unsafe { (0..NODES).find(|&i| NODES_TABLE[i].kind == Kind::Free) }
}
pub fn init() {
    lock();
    unsafe {
        if !INITIALIZED {
            NODES_TABLE[0].kind = Kind::Directory;
            NODES_TABLE[0].name[..1].copy_from_slice(b"/");
            NODES_TABLE[0].name_len = 1;
            INITIALIZED = true;
        }
    }
    unlock();
}
pub fn create(name: &[u8], directory: bool) -> Result<(), i64> {
    if !valid_name(name) { return Err(-22); }
    lock();
    let result = if find(name).is_some() { Err(-17) } else if let Some(i) = free_slot() {
        unsafe {
            let n = &mut NODES_TABLE[i];
            n.kind = if directory { Kind::Directory } else { Kind::File };
            n.name[..name.len()].copy_from_slice(name);
            n.name_len = name.len();
            n.data_len = 0;
        }
        Ok(())
    } else { Err(-28) };
    unlock(); result
}
pub fn write(name: &[u8], bytes: &[u8]) -> Result<usize, i64> {
    lock();
    let result = match find(name) {
        None => Err(-2),
        Some(i) => unsafe {
            let n = &mut NODES_TABLE[i];
            if n.kind != Kind::File { Err(-21) }
            else if bytes.len() > DATA { Err(-27) }
            else {
                n.data[..bytes.len()].copy_from_slice(bytes);
                n.data_len = bytes.len();
                Ok(bytes.len())
            }
        }
    };
    unlock(); result
}
pub fn read(name: &[u8], out: &mut [u8]) -> Result<usize, i64> {
    lock();
    let result = match find(name) {
        None => Err(-2),
        Some(i) => unsafe {
            let n = &NODES_TABLE[i];
            if n.kind != Kind::File { Err(-21) }
            else {
                let count = core::cmp::min(out.len(), n.data_len);
                out[..count].copy_from_slice(&n.data[..count]);
                Ok(count)
            }
        }
    };
    unlock(); result
}
pub fn list(out: &mut [u8]) -> Result<usize, i64> {
    lock();
    let mut used = 0usize;
    let mut error = false;
    unsafe {
        for i in 1..NODES {
            let n = &NODES_TABLE[i];
            if n.kind != Kind::Free {
                if used + n.name_len + 1 > out.len() { error = true; break; }
                out[used..used+n.name_len].copy_from_slice(&n.name[..n.name_len]);
                used += n.name_len;
                out[used] = b'\n'; used += 1;
            }
        }
    }
    unlock();
    if error { Err(-28) } else { Ok(used) }
}
pub fn remove(name: &[u8]) -> Result<(), i64> {
    lock();
    let result = match find(name) {
        None => Err(-2),
        Some(i) => unsafe {
            if NODES_TABLE[i].kind == Kind::Directory { Err(-21) }
            else { NODES_TABLE[i] = Node::EMPTY; Ok(()) }
        }
    };
    unlock(); result
}
pub fn self_test() -> bool {
    init();
    let name = b"vfs-test";
    let payload = b"ParagonFS";
    if create(name, false).is_err() { return false; }
    if write(name, payload).ok() != Some(payload.len()) { return false; }
    let mut out = [0u8; 16];
    let read_ok = read(name, &mut out).ok() == Some(payload.len()) && &out[..payload.len()] == payload;
    let removed = remove(name).is_ok();
    read_ok && removed
}
