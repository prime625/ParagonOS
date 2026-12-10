//! Persistent flat-root VFS backed by the registered block device.
//! The first on-disk format is deliberately small and bounded: 31 entries,
//! 32-byte names, and up to 512 bytes per file. It is a foundation, not yet
//! a journaling or crash-consistent general-purpose filesystem.
use core::hint::spin_loop;
use core::sync::atomic::{AtomicBool, Ordering};

const NODES: usize = 32;
const NAME: usize = 32;
const DATA: usize = 512;
const SECTOR: usize = 512;
const DISK_BASE: u64 = 128;
const MAGIC: &[u8; 8] = b"PARAFS01";
const VERSION: u32 = 1;
const KIND_FREE: u8 = 0;
const KIND_DIRECTORY: u8 = 1;
const KIND_FILE: u8 = 2;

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
        if node.name_len > 0 { meta[4..4 + node.name_len].copy_from_slice(&node.name[..node.name_len]); }
        if node.kind == Kind::File { data[..node.data_len].copy_from_slice(&node.data[..node.data_len]); }
    }
    // Data reaches disk before metadata makes the entry visible.
    write_disk_sector(node_data_sector(index), &data)?;
    write_disk_sector(node_meta_sector(index), &meta)
}

fn valid_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() < NAME
        && name != b"."
        && name != b".."
        && name.iter().all(|b| {
            b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-')
        })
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
    unsafe { (1..NODES).find(|&i| NODES_TABLE[i].kind == Kind::Free) }
}

/// Mount the on-disk ParagonFS volume. A blank disk is formatted automatically.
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
        let version = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        if has_magic && version != VERSION { return Err(-95); }
        if !blank && !has_magic { return Err(-5); }
        let formatted = has_magic && version == VERSION;
        unsafe {
            NODES_TABLE = [Node::EMPTY; NODES];
            INITIALIZED = false;
        }
        if formatted {
            for i in 1..NODES {
                let mut meta = [0u8; SECTOR];
                read_disk_sector(node_meta_sector(i), &mut meta)?;
                let kind = match meta[0] {
                    KIND_FREE => continue,
                    KIND_DIRECTORY => Kind::Directory,
                    KIND_FILE => Kind::File,
                    _ => return Err(-5),
                };
                let name_len = meta[1] as usize;
                let data_len = u16::from_le_bytes([meta[2], meta[3]]) as usize;
                if name_len == 0 || name_len >= NAME || data_len > DATA { return Err(-5); }
                let name = &meta[4..4 + name_len];
                if !valid_name(name) || (kind == Kind::Directory && data_len != 0) {
                    return Err(-5);
                }
                if find(name).is_some() { return Err(-5); }
                let mut data = [0u8; SECTOR];
                if kind == Kind::File { read_disk_sector(node_data_sector(i), &mut data)?; }
                unsafe {
                    let node = &mut NODES_TABLE[i];
                    node.kind = kind;
                    node.name[..name_len].copy_from_slice(name);
                    node.name_len = name_len;
                    node.data[..data_len].copy_from_slice(&data[..data_len]);
                    node.data_len = data_len;
                }
            }
        } else {
            // Write the format signature last, after clearing all entry metadata.
            for i in 1..NODES {
                let empty = [0u8; SECTOR];
                write_disk_sector(node_meta_sector(i), &empty)?;
            }
            header.fill(0);
            header[..8].copy_from_slice(MAGIC);
            header[8..12].copy_from_slice(&VERSION.to_le_bytes());
            write_disk_sector(DISK_BASE, &header)?;
        }
        unsafe {
            NODES_TABLE[0].kind = Kind::Directory;
            NODES_TABLE[0].name[0] = b'/';
            NODES_TABLE[0].name_len = 1;
            INITIALIZED = true;
        }
        Ok(())
    })();
    unlock();
    result
}

pub fn create(name: &[u8], directory: bool) -> Result<(), i64> {
    if !valid_name(name) { return Err(-22); }
    lock();
    let result = if !unsafe { INITIALIZED } { Err(-19) }
    else if find(name).is_some() { Err(-17) } else if let Some(i) = free_slot() {
        unsafe {
            let n = &mut NODES_TABLE[i];
            n.kind = if directory { Kind::Directory } else { Kind::File };
            n.name[..name.len()].copy_from_slice(name);
            n.name_len = name.len();
            n.data_len = 0;
        }
        match persist_node(i) {
            Ok(()) => Ok(()),
            Err(error) => { unsafe { NODES_TABLE[i] = Node::EMPTY; } Err(error) }
        }
    } else { Err(-28) };
    unlock(); result
}
pub fn write(name: &[u8], bytes: &[u8]) -> Result<usize, i64> {
    if !valid_name(name) { return Err(-22); }
    if bytes.len() > DATA { return Err(-27); }
    lock();
    let result = if !unsafe { INITIALIZED } { Err(-19) } else { match find(name) {
        None => Err(-2),
        Some(i) => unsafe {
            let old = NODES_TABLE[i];
            let n = &mut NODES_TABLE[i];
            if n.kind != Kind::File { Err(-21) }
            else {
                n.data[..bytes.len()].copy_from_slice(bytes);
                n.data_len = bytes.len();
                match persist_node(i) {
                    Ok(()) => Ok(bytes.len()),
                    Err(error) => { NODES_TABLE[i] = old; Err(error) }
                }
            }
        }
    }};
    unlock(); result
}
pub fn read(name: &[u8], out: &mut [u8]) -> Result<usize, i64> {
    if !valid_name(name) { return Err(-22); }
    lock();
    let result = if !unsafe { INITIALIZED } { Err(-19) } else { match find(name) {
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
    }};
    unlock(); result
}
pub fn list(out: &mut [u8]) -> Result<usize, i64> {
    lock();
    if !unsafe { INITIALIZED } { unlock(); return Err(-19); }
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
    if !valid_name(name) { return Err(-22); }
    lock();
    let result = if !unsafe { INITIALIZED } { Err(-19) } else { match find(name) {
        None => Err(-2),
        Some(i) => unsafe {
            if NODES_TABLE[i].kind == Kind::Directory { Err(-21) }
            else {
                let old = NODES_TABLE[i];
                NODES_TABLE[i] = Node::EMPTY;
                match persist_node(i) {
                    Ok(()) => Ok(()),
                    Err(error) => { NODES_TABLE[i] = old; Err(error) }
                }
            }
        }
    }};
    unlock(); result
}

/// Checks a file written by the shell on the previous boot.
pub fn reboot_marker_present() -> bool {
    let mut data = [0u8; DATA];
    match read(b"reboot.txt", &mut data) {
        Ok(count) => &data[..count] == b"Persistent-ParagonOS",
        Err(_) => false,
    }
}

pub fn self_test() -> bool {
    let name = b"vfs-test";
    let payload = b"ParagonFS";
    if create(name, false).is_err() { return false; }
    if write(name, payload).ok() != Some(payload.len()) { return false; }
    let mut out = [0u8; 16];
    let read_ok = read(name, &mut out).ok() == Some(payload.len()) && &out[..payload.len()] == payload;
    let removed = remove(name).is_ok();
    read_ok && removed
}
