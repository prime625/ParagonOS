//! Persistent hierarchical ParagonFS backed by the registered block device.
//! Version 2 stores a parent directory index per node. Version 1 flat-root
//! volumes are migrated in place by assigning every existing entry to root.
use core::hint::spin_loop;
use core::sync::atomic::{AtomicBool, Ordering};

const NODES: usize = 32;
const NAME: usize = 32;
const DATA: usize = 512;
const SECTOR: usize = 512;
const DISK_BASE: u64 = 128;
const MAGIC: &[u8; 8] = b"PARAFS01";
const VERSION: u32 = 2;
const KIND_FREE: u8 = 0;
const KIND_DIRECTORY: u8 = 1;
const KIND_FILE: u8 = 2;
const ROOT: u16 = 0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind { Free, Directory, File }

#[derive(Clone, Copy)]
struct Node {
    kind: Kind,
    parent: u16,
    name: [u8; NAME],
    name_len: usize,
    data: [u8; DATA],
    data_len: usize,
}
impl Node {
    const EMPTY: Self = Self {
        kind: Kind::Free, parent: ROOT, name: [0; NAME], name_len: 0,
        data: [0; DATA], data_len: 0,
    };
}
static LOCK: AtomicBool = AtomicBool::new(false);
static mut NODES_TABLE: [Node; NODES] = [Node::EMPTY; NODES];
static mut INITIALIZED: bool = false;
static mut BLOCK_DEVICE: u32 = 0;

fn lock() { while LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() { spin_loop(); } }
fn unlock() { LOCK.store(false, Ordering::Release); }
fn read_disk_sector(sector: u64, out: &mut [u8; SECTOR]) -> Result<(), i64> {
    let id = unsafe { BLOCK_DEVICE };
    let count = crate::drivers::device_read_blocks(id, sector, out)?;
    if count == SECTOR { Ok(()) } else { Err(-5) }
}
fn write_disk_sector(sector: u64, data: &[u8; SECTOR]) -> Result<(), i64> {
    let id = unsafe { BLOCK_DEVICE };
    let count = crate::drivers::device_write_blocks(id, sector, data)?;
    if count == SECTOR { Ok(()) } else { Err(-5) }
}
fn node_meta_sector(index: usize) -> u64 { DISK_BASE + 1 + (index as u64 * 2) }
fn node_data_sector(index: usize) -> u64 { node_meta_sector(index) + 1 }
fn persist_node(index: usize) -> Result<(), i64> {
    let mut meta = [0u8; SECTOR];
    let mut data = [0u8; SECTOR];
    unsafe {
        let node = &NODES_TABLE[index];
        meta[0] = match node.kind { Kind::Free => KIND_FREE, Kind::Directory => KIND_DIRECTORY, Kind::File => KIND_FILE };
        meta[1] = node.name_len as u8;
        meta[2..4].copy_from_slice(&(node.data_len as u16).to_le_bytes());
        meta[4..4 + node.name_len].copy_from_slice(&node.name[..node.name_len]);
        meta[36..38].copy_from_slice(&node.parent.to_le_bytes());
        if node.kind == Kind::File { data[..node.data_len].copy_from_slice(&node.data[..node.data_len]); }
    }
    write_disk_sector(node_data_sector(index), &data)?;
    write_disk_sector(node_meta_sector(index), &meta)
}
fn valid_component(name: &[u8]) -> bool {
    !name.is_empty() && name.len() < NAME && name != b"." && name != b".."
        && name.iter().all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-'))
}
fn find_child(parent: usize, name: &[u8]) -> Option<usize> {
    unsafe {
        for i in 1..NODES {
            let n = &NODES_TABLE[i];
            if n.kind != Kind::Free && n.parent as usize == parent
                && n.name_len == name.len() && &n.name[..n.name_len] == name { return Some(i); }
        }
    }
    None
}
fn free_slot() -> Option<usize> {
    unsafe { (1..NODES).find(|&i| NODES_TABLE[i].kind == Kind::Free) }
}
fn resolve(path: &[u8]) -> Result<usize, i64> {
    if path.is_empty() || path.len() > 127 { return Err(-22); }
    let mut current = 0usize;
    let mut saw_component = false;
    let mut start = 0usize;
    while start < path.len() {
        while start < path.len() && path[start] == b'/' { start += 1; }
        if start == path.len() { break; }
        let mut end = start;
        while end < path.len() && path[end] != b'/' { end += 1; }
        let component = &path[start..end];
        if !valid_component(component) { return Err(-22); }
        let index = find_child(current, component).ok_or(-2)?;
        unsafe { if end < path.len() && NODES_TABLE[index].kind != Kind::Directory { return Err(-20); } }
        current = index;
        saw_component = true;
        start = end;
    }
    if !saw_component && path.iter().all(|b| *b == b'/') { return Ok(0); }
    Ok(current)
}
fn resolve_parent(path: &[u8]) -> Result<(usize, &[u8]), i64> {
    if path.is_empty() || path.len() > 127 { return Err(-22); }
    let mut end = path.len();
    while end > 0 && path[end - 1] == b'/' { end -= 1; }
    if end == 0 { return Err(-22); }
    let start = path[..end].iter().rposition(|b| *b == b'/').map(|i| i + 1).unwrap_or(0);
    let name = &path[start..end];
    if !valid_component(name) { return Err(-22); }
    let parent_path = if start == 0 { &b"/"[..] } else { &path[..start] };
    let parent = resolve(parent_path)?;
    unsafe { if NODES_TABLE[parent].kind != Kind::Directory { return Err(-20); } }
    Ok((parent, name))
}

/// Mount ParagonFS. Blank media is formatted; v1 flat-root media is migrated.
pub fn init() -> Result<(), i64> {
    lock();
    unsafe { INITIALIZED = false; }
    let result = (|| {
        let id = crate::drivers::virtio_blk::device_id();
        if id == 0 { return Err(-19); }
        unsafe { BLOCK_DEVICE = id; }
        let mut header = [0u8; SECTOR];
        read_disk_sector(DISK_BASE, &mut header)?;
        let blank = header.iter().all(|byte| *byte == 0);
        let has_magic = &header[..8] == MAGIC;
        let old_version = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        if has_magic && old_version != 1 && old_version != VERSION { return Err(-95); }
        if !blank && !has_magic { return Err(-5); }
        let formatted = has_magic;
        unsafe { NODES_TABLE = [Node::EMPTY; NODES]; INITIALIZED = false; }
        if formatted {
            for i in 1..NODES {
                let mut meta = [0u8; SECTOR];
                read_disk_sector(node_meta_sector(i), &mut meta)?;
                let kind = match meta[0] { KIND_FREE => continue, KIND_DIRECTORY => Kind::Directory, KIND_FILE => Kind::File, _ => return Err(-5) };
                let name_len = meta[1] as usize;
                let data_len = u16::from_le_bytes([meta[2], meta[3]]) as usize;
                if name_len == 0 || name_len >= NAME || data_len > DATA { return Err(-5); }
                let name = &meta[4..4 + name_len];
                if !valid_component(name) || (kind == Kind::Directory && data_len != 0) { return Err(-5); }
                let parent = if old_version >= 2 { u16::from_le_bytes([meta[36], meta[37]]) } else { ROOT };
                if parent as usize >= NODES { return Err(-5); }
                let mut data = [0u8; SECTOR];
                if kind == Kind::File { read_disk_sector(node_data_sector(i), &mut data)?; }
                unsafe {
                    let node = &mut NODES_TABLE[i];
                    node.kind = kind; node.parent = parent;
                    node.name[..name_len].copy_from_slice(name); node.name_len = name_len;
                    node.data[..data_len].copy_from_slice(&data[..data_len]); node.data_len = data_len;
                }
            }
            // Validate parent references and sibling uniqueness before exposing the volume.
            unsafe {
                for i in 1..NODES {
                    let n = &NODES_TABLE[i];
                    if n.kind == Kind::Free { continue; }
                    if n.parent == i as u16 || (n.parent != ROOT && NODES_TABLE[n.parent as usize].kind != Kind::Directory) { return Err(-5); }
                    let mut cursor = i;
                    let mut reached_root = false;
                    for _ in 0..NODES {
                        if cursor == 0 { reached_root = true; break; }
                        cursor = NODES_TABLE[cursor].parent as usize;
                        if cursor >= NODES { return Err(-5); }
                    }
                    if !reached_root { return Err(-5); }
                    for j in 1..i {
                        let other = &NODES_TABLE[j];
                        if other.kind != Kind::Free && other.parent == n.parent && other.name_len == n.name_len && other.name[..other.name_len] == n.name[..n.name_len] { return Err(-5); }
                    }
                }
            }
            if old_version == 1 {
                for i in 1..NODES { if unsafe { NODES_TABLE[i].kind != Kind::Free } { persist_node(i)?; } }
                header[8..12].copy_from_slice(&VERSION.to_le_bytes());
                write_disk_sector(DISK_BASE, &header)?;
            }
        } else {
            for i in 1..NODES { write_disk_sector(node_meta_sector(i), &[0u8; SECTOR])?; }
            header.fill(0); header[..8].copy_from_slice(MAGIC); header[8..12].copy_from_slice(&VERSION.to_le_bytes());
            write_disk_sector(DISK_BASE, &header)?;
        }
        unsafe { NODES_TABLE[0].kind = Kind::Directory; NODES_TABLE[0].name[0] = b'/'; NODES_TABLE[0].name_len = 1; NODES_TABLE[0].parent = ROOT; INITIALIZED = true; }
        Ok(())
    })();
    unlock(); result
}

pub fn create(path: &[u8], directory: bool) -> Result<(), i64> {
    lock();
    let result = if !unsafe { INITIALIZED } { Err(-19) } else { match resolve_parent(path) {
        Err(e) => Err(e),
        Ok((parent, name)) => if find_child(parent, name).is_some() { Err(-17) } else if let Some(i) = free_slot() {
            unsafe { let n = &mut NODES_TABLE[i]; n.kind = if directory { Kind::Directory } else { Kind::File }; n.parent = parent as u16; n.name[..name.len()].copy_from_slice(name); n.name_len = name.len(); n.data_len = 0; }
            match persist_node(i) { Ok(()) => Ok(()), Err(e) => { unsafe { NODES_TABLE[i] = Node::EMPTY; } Err(e) } }
        } else { Err(-28) }
    }};
    unlock(); result
}
pub fn write(path: &[u8], bytes: &[u8]) -> Result<usize, i64> {
    if bytes.len() > DATA { return Err(-27); }
    lock();
    let result = if !unsafe { INITIALIZED } { Err(-19) } else { match resolve(path) {
        Err(e) => Err(e), Ok(i) => unsafe {
            let old = NODES_TABLE[i];
            if NODES_TABLE[i].kind != Kind::File { Err(-21) } else {
                NODES_TABLE[i].data[..bytes.len()].copy_from_slice(bytes); NODES_TABLE[i].data_len = bytes.len();
                match persist_node(i) { Ok(()) => Ok(bytes.len()), Err(e) => { NODES_TABLE[i] = old; Err(e) } }
            }
        }
    }};
    unlock(); result
}

pub fn read(path: &[u8], out: &mut [u8]) -> Result<usize, i64> {
    lock();
    let result = if !unsafe { INITIALIZED } { Err(-19) } else { match resolve(path) {
        Err(e) => Err(e), Ok(i) => unsafe { let n = &NODES_TABLE[i]; if n.kind != Kind::File { Err(-21) } else { let count = core::cmp::min(out.len(), n.data_len); out[..count].copy_from_slice(&n.data[..count]); Ok(count) } }
    }};
    unlock(); result
}
pub fn list(path: &[u8], out: &mut [u8]) -> Result<usize, i64> {
    lock();
    if !unsafe { INITIALIZED } { unlock(); return Err(-19); }
    let directory = match resolve(path) { Ok(i) => i, Err(e) => { unlock(); return Err(e); } };
    if unsafe { NODES_TABLE[directory].kind != Kind::Directory } { unlock(); return Err(-20); }
    let mut used = 0usize;
    let mut error = false;
    unsafe { for i in 1..NODES {
        let n = &NODES_TABLE[i];
        if n.kind != Kind::Free && n.parent as usize == directory {
            let suffix: &[u8] = if n.kind == Kind::Directory { b"/" } else { b"" };
            let needed = n.name_len + suffix.len() + 1;
            if used + needed > out.len() { error = true; break; }
            out[used..used+n.name_len].copy_from_slice(&n.name[..n.name_len]); used += n.name_len;
            if !suffix.is_empty() { out[used] = b'/'; used += 1; }
            out[used] = b'\n'; used += 1;
        }
    }}
    unlock(); if error { Err(-28) } else { Ok(used) }
}
pub fn remove(path: &[u8]) -> Result<(), i64> {
    lock();
    let result = if !unsafe { INITIALIZED } { Err(-19) } else { match resolve(path) {
        Err(e) => Err(e), Ok(0) => Err(-16), Ok(i) => unsafe {
            if NODES_TABLE[i].kind == Kind::Directory && (1..NODES).any(|j| NODES_TABLE[j].kind != Kind::Free && NODES_TABLE[j].parent as usize == i) { Err(-39) }
            else { let old = NODES_TABLE[i]; NODES_TABLE[i] = Node::EMPTY; match persist_node(i) { Ok(()) => Ok(()), Err(e) => { NODES_TABLE[i] = old; Err(e) } } }
        }
    }};
    unlock(); result
}
/// Checks a file written by the shell on the previous boot.
pub fn reboot_marker_present() -> bool {
    let mut data = [0u8; DATA];
    let root_ok = match read(b"/reboot.txt", &mut data) { Ok(count) => &data[..count] == b"Persistent-ParagonOS", Err(_) => false };
    let nested_ok = match read(b"/documents/projects/persist.txt", &mut data) { Ok(count) => &data[..count] == b"Nested-Persistent", Err(_) => false };
    root_ok && nested_ok
}
pub fn self_test() -> bool {
    let name = b"/vfs-test"; let payload = b"ParagonFS";
    if create(name, false).is_err() { return false; }
    if write(name, payload).ok() != Some(payload.len()) { return false; }
    let mut out = [0u8; 16];
    let read_ok = read(name, &mut out).ok() == Some(payload.len()) && &out[..payload.len()] == payload;
    let removed = remove(name).is_ok();
    read_ok && removed
}
